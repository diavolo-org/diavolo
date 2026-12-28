use super::de::strict::NotNull;
use super::line::{Line, LineId};
use super::params::{ParamName, Params};

use indexmap::IndexSet;
use serde::de::{self, Deserializer, MapAccess, SeqAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Deref, DerefMut};

/// A node, a value of `nodes` in a dialogue file: the params it takes, the dialogue's params it
/// may change, and its lines, run in order from index 0. It dereferences to a slice of its lines.
///
/// Written in a dialogue file as a list of lines when it takes no params and changes none of the
/// dialogue's, and otherwise as a map of `params` (as the dialogue's own, but never `mut`),
/// `mutates` and `lines`:
///
/// ```yaml
/// greet:
///   params:
///     name: string
///   mutates: [greeted]
///   lines:
///   - message: 'Hello, ${params.name}'
///   - set: { greeted: true }
/// ```
///
/// A `call` of the node gives a value for each param (its `args`), which the node reads as
/// `params.<name>`.
///
/// `mutates` names the dialogue's `mut` params that the node may change, itself or through the
/// nodes it calls. A node that does not name one cannot change it, except `main`, which may
/// change them all.
///
/// Line ids must be unique within a node. `Node` does not check it, so one made or changed by
/// hand may break it: [`Dialogue::from_parts`](crate::Dialogue::from_parts) checks it, as parsing
/// a dialogue does.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Node {
    params: Params,
    mutates: IndexSet<ParamName>,
    lines: Vec<Line>,
}

/// A `mut` param of a node: only the dialogue's own params can be `mut`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "node param '{0}' cannot be `mut`: only the dialogue's own params can; \
     a node's params are read-only"
)]
pub struct MutableNodeParamError(pub ParamName);

impl Node {
    /// A node taking `params`, which may change the dialogue's params named in `mutates`, with
    /// `lines`. Fails if one of `params` is `mut`.
    pub fn new(
        params: Params,
        mutates: IndexSet<ParamName>,
        lines: Vec<Line>,
    ) -> Result<Self, MutableNodeParamError> {
        if let Some((name, _)) = params.iter().find(|(_, var)| var.is_mutable()) {
            return Err(MutableNodeParamError(name.clone()));
        }
        Ok(Node {
            params,
            mutates,
            lines,
        })
    }

    /// The params a `call` of the node gives values for, in the order they are written.
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The dialogue's `mut` params the node may change, itself or through the nodes it calls, in
    /// the order they are written. Always empty for `main`, which may change them all.
    pub fn mutates(&self) -> &IndexSet<ParamName> {
        &self.mutates
    }

    /// The params, the names in `mutates` and the lines, e.g. to change them and make a node
    /// again with [`Node::new`].
    pub fn into_parts(self) -> (Params, IndexSet<ParamName>, Vec<Line>) {
        (self.params, self.mutates, self.lines)
    }

    /// The index of the first line whose `id` is `id`, or `None` if no line has it.
    pub fn index_of(&self, id: &LineId) -> Option<usize> {
        self.iter().position(|line| line.id.as_ref() == Some(id))
    }
}

impl Deref for Node {
    type Target = [Line];

    fn deref(&self) -> &Self::Target {
        &self.lines
    }
}

/// Lets a line be changed in place (`node[0] = line`). To add or remove lines, take the
/// `Vec<Line>` out with `Vec::from(node)` and make a node of it again with `Node::from`.
impl DerefMut for Node {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.lines
    }
}

impl<'a> IntoIterator for &'a Node {
    type Item = &'a Line;
    type IntoIter = std::slice::Iter<'a, Line>;

    fn into_iter(self) -> Self::IntoIter {
        self.lines.iter()
    }
}

impl<'a> IntoIterator for &'a mut Node {
    type Item = &'a mut Line;
    type IntoIter = std::slice::IterMut<'a, Line>;

    fn into_iter(self) -> Self::IntoIter {
        self.lines.iter_mut()
    }
}

impl IntoIterator for Node {
    type Item = Line;
    type IntoIter = std::vec::IntoIter<Line>;

    fn into_iter(self) -> Self::IntoIter {
        self.lines.into_iter()
    }
}

/// A node taking no params, which changes none of the dialogue's.
impl From<Vec<Line>> for Node {
    fn from(lines: Vec<Line>) -> Self {
        Node {
            params: Params::default(),
            mutates: IndexSet::new(),
            lines,
        }
    }
}

/// The lines alone; [`Node::into_parts`] keeps the rest too.
impl From<Node> for Vec<Line> {
    fn from(node: Node) -> Self {
        node.lines
    }
}

/// A node taking no params, which changes none of the dialogue's.
impl FromIterator<Line> for Node {
    fn from_iter<I: IntoIterator<Item = Line>>(iter: I) -> Self {
        Node::from(iter.into_iter().collect::<Vec<_>>())
    }
}

/// Written as a list of lines when it has nothing else, so such a node reads back as it was
/// written.
impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (has_params, has_mutates) = (!self.params.is_empty(), !self.mutates.is_empty());
        if !has_params && !has_mutates {
            return self.lines.serialize(serializer);
        }
        let len = 1 + usize::from(has_params) + usize::from(has_mutates);
        let mut map = serializer.serialize_map(Some(len))?;
        if has_params {
            map.serialize_entry("params", &self.params)?;
        }
        if has_mutates {
            map.serialize_entry("mutates", &self.mutates)?;
        }
        map.serialize_entry("lines", &self.lines)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Node;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a list of lines, or a map of `params`, `mutates` and `lines`")
            }

            /// An empty value (`main:`) is no node: a node with no lines is written `main: []`,
            /// as the schema says.
            fn visit_unit<E: de::Error>(self) -> Result<Node, E> {
                Err(E::custom(
                    "a node must have a value: write `[]` for a node with no lines",
                ))
            }

            fn visit_none<E: de::Error>(self) -> Result<Node, E> {
                self.visit_unit()
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Node, A::Error> {
                let lines = Vec::deserialize(de::value::SeqAccessDeserializer::new(seq))?;
                Ok(Node::from(lines))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
                let mut params: Option<Params> = None;
                let mut mutates: Option<IndexSet<ParamName>> = None;
                let mut lines: Option<Vec<Line>> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "params" if params.is_none() => {
                            params = Some(map.next_value_seed(NotNull::new())?);
                        }
                        "mutates" if mutates.is_none() => {
                            let names: Vec<ParamName> = map.next_value_seed(NotNull::new())?;
                            let mut unique = IndexSet::with_capacity(names.len());
                            for name in names {
                                if let (index, false) = unique.insert_full(name) {
                                    return Err(de::Error::custom(format!(
                                        "`mutates` names '{}' twice",
                                        unique[index]
                                    )));
                                }
                            }
                            mutates = Some(unique);
                        }
                        "lines" if lines.is_none() => {
                            lines = Some(map.next_value_seed(NotNull::new())?);
                        }
                        "params" | "mutates" | "lines" => {
                            return Err(de::Error::custom(format!("duplicate '{key}' key found")));
                        }
                        _ => {
                            return Err(de::Error::custom(format!(
                                "unexpected key: {key}, expected 'params', 'mutates' or 'lines'"
                            )));
                        }
                    }
                }
                let lines = lines.ok_or_else(|| de::Error::missing_field("lines"))?;
                Node::new(
                    params.unwrap_or_default(),
                    mutates.unwrap_or_default(),
                    lines,
                )
                .map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_lines() {
        let lines: Vec<Line> = serde_yaml::from_str("- return: x\n- exit: 0\n").unwrap();
        let node = Node::from(lines.clone());
        assert_eq!(node.len(), 2);
        assert_eq!(&*node, lines.as_slice());
        assert_eq!(lines.into_iter().collect::<Node>(), node);
    }

    #[test]
    fn index_of() {
        let node: Node =
            serde_yaml::from_str("- return: x\n- id: a\n  return: x\n- id: b\n  return: x\n")
                .unwrap();
        assert_eq!(node.index_of(&"a".parse().unwrap()), Some(1));
        assert_eq!(node.index_of(&"b".parse().unwrap()), Some(2));
        assert_eq!(node.index_of(&"c".parse().unwrap()), None);
    }

    #[test]
    fn into_iter_by_ref() {
        let node: Node = serde_yaml::from_str("- return: x\n- exit: 0\n").unwrap();
        let mut count = 0;
        for line in &node {
            assert!(line.id.is_none());
            count += 1;
        }
        assert_eq!(count, 2);
    }

    #[test]
    fn change_lines() {
        let mut node: Node = serde_yaml::from_str("- return: x\n- exit: 0\n").unwrap();
        let exit = node[1].clone();

        node[0] = exit.clone();
        assert_eq!(node[0], exit);
        for line in &mut node {
            line.id = Some("a".parse().unwrap());
        }
        assert!(node.iter().all(|line| line.id.is_some()));

        let mut lines = Vec::from(node);
        lines.pop();
        let node = Node::from(lines);
        assert_eq!(node.len(), 1);
        assert_eq!(node.into_iter().count(), 1);
    }

    #[test]
    fn a_node_with_params_is_a_map() {
        let yaml = "params:\n  name: string\n  times: integer\nlines:\n- return: x\n";
        let node: Node = serde_yaml::from_str(yaml).unwrap();
        let names: Vec<_> = node.params().keys().map(ParamName::as_str).collect();
        assert_eq!(names, ["name", "times"]);
        assert_eq!(node.len(), 1);
        assert_eq!(serde_yaml::to_string(&node).unwrap(), yaml);
    }

    #[test]
    fn a_node_without_params_is_written_as_a_list() {
        for yaml in ["lines:\n- return: x\n", "params: {}\nlines:\n- return: x\n"] {
            let node: Node = serde_yaml::from_str(yaml).unwrap();
            assert!(node.params().is_empty());
            assert_eq!(
                serde_yaml::to_string(&node).unwrap(),
                "- return: x\n",
                "{yaml}"
            );
        }
    }

    #[test]
    fn a_node_that_changes_params_is_a_map() {
        for yaml in [
            "mutates:\n- gold\n- bag\nlines:\n- return: x\n",
            "params:\n  n: integer\nmutates:\n- gold\nlines: []\n",
        ] {
            let node: Node = serde_yaml::from_str(yaml).unwrap();
            assert_eq!(node.mutates()[0].as_str(), "gold");
            assert_eq!(serde_yaml::to_string(&node).unwrap(), yaml);
            let (params, mutates, lines) = node.clone().into_parts();
            assert_eq!(Node::new(params, mutates, lines), Ok(node));
        }
        let none: Node = serde_yaml::from_str("mutates: []\nlines: []\n").unwrap();
        assert_eq!(none, Node::default());
    }

    #[test]
    fn a_node_map_is_checked() {
        for (yaml, expected) in [
            ("params:\n  n: integer\n", "missing field `lines`"),
            ("lines: []\nlines: []\n", "duplicate 'lines' key found"),
            ("lines: []\nother: 1\n", "unexpected key: other"),
            (
                "params:\n  n: mut integer\nlines: []\n",
                "node param 'n' cannot be `mut`",
            ),
            ("mutates: [a, b, a]\nlines: []\n", "names 'a' twice"),
            ("mutates: gold\nlines: []\n", "expected a sequence"),
            ("mutates: [1st]\nlines: []\n", "1st"),
            ("mutates: [a]\n", "missing field `lines`"),
            (
                "params:\n  lines: integer\nlines: []\n",
                "already a global variable",
            ),
        ] {
            let error = serde_yaml::from_str::<Node>(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }

    #[test]
    fn an_empty_value_is_no_node() {
        for yaml in [
            "~",
            "null",
            "",
            "params:\nlines: []\n",
            "mutates:\nlines: []\n",
            "lines:\n",
        ] {
            let error = serde_yaml::from_str::<Node>(yaml).unwrap_err().to_string();
            assert!(error.contains("must have a value"), "{yaml:?}: {error}");
        }
        let node: Node = serde_yaml::from_str("[]").unwrap();
        assert_eq!(node, Node::default());
    }

    #[test]
    fn new_rejects_mut_params() {
        let params: Params = serde_yaml::from_str("n: mut integer\n").unwrap();
        assert_eq!(
            Node::new(params, IndexSet::new(), Vec::new()),
            Err(MutableNodeParamError("n".parse().unwrap()))
        );
    }
}

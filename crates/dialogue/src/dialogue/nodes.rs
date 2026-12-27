use super::node::Node;
use super::node_key::NodeKey;

use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::de::{self, Deserializer, MapAccess};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Deref;

/// The nodes of a dialogue (`nodes` in a dialogue file): node names and their lines, in the
/// order written.
///
/// Always holds a node named [`NodeKey::MAIN`], where a dialogue starts, and each name once:
/// every way to make one checks it, and no change can break it. Making one also checks that
/// `main` takes no params and has no `mutates`, but a `main` replaced afterwards (through [`Nodes::main_mut`],
/// [`Nodes::get_mut`], [`Nodes::iter_mut`] or [`Nodes::insert`]) is not checked again; the
/// runner refuses to start one that does. It dereferences to the map, so
/// `get`, `contains_key`, `iter` and the like read it; [`Nodes::get_mut`],
/// [`Nodes::iter_mut`] and [`Nodes::insert`] change it. To remove a node, take the map out with
/// `IndexMap::from(nodes)` and make nodes of it again with `Nodes::try_from`.
#[derive(Debug, PartialEq, Clone, Serialize)]
#[serde(transparent)]
pub struct Nodes(IndexMap<NodeKey, Node>);

/// Why nodes cannot be made of the ones given.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NodesError {
    #[error("node '{0}' is defined twice")]
    DuplicateNode(NodeKey),
    #[error("no '{main}' node, where a dialogue starts", main = NodeKey::MAIN)]
    MissingMain,
    /// The runner starts `main` itself, with no args to give its params.
    #[error("node '{main}' cannot take params: the dialogue starts it with no args; \
             declare the dialogue's own `params` instead", main = NodeKey::MAIN)]
    MainHasParams,
    /// `main` may change every `mut` param, so it has nothing to declare.
    #[error("node '{main}' cannot have `mutates`: it may change every `mut` param", main = NodeKey::MAIN)]
    MainHasMutates,
}

impl Nodes {
    /// Nodes in the order given. Fails if a name is given twice, none is `main`, or `main`
    /// takes params or has `mutates`.
    pub fn new(nodes: impl IntoIterator<Item = (NodeKey, Node)>) -> Result<Self, NodesError> {
        let mut map = IndexMap::new();
        for (key, node) in nodes {
            match map.entry(key) {
                Entry::Occupied(entry) => {
                    return Err(NodesError::DuplicateNode(entry.key().clone()));
                }
                Entry::Vacant(entry) => {
                    entry.insert(node);
                }
            }
        }
        Self::try_from(map)
    }

    /// The node a dialogue starts from.
    pub fn main(&self) -> &Node {
        self.0.get(NodeKey::MAIN).expect("nodes always hold `main`")
    }

    /// The node a dialogue starts from, to change.
    pub fn main_mut(&mut self) -> &mut Node {
        self.0
            .get_mut(NodeKey::MAIN)
            .expect("nodes always hold `main`")
    }

    /// The node named `key`, to change.
    pub fn get_mut(&mut self, key: &NodeKey) -> Option<&mut Node> {
        self.0.get_mut(key)
    }

    /// Names and nodes in order, the nodes to change.
    pub fn iter_mut(&mut self) -> indexmap::map::IterMut<'_, NodeKey, Node> {
        self.0.iter_mut()
    }

    /// Sets the node named `key`, and returns the one it replaces. A new name goes last; one
    /// already there keeps its place.
    pub fn insert(&mut self, key: NodeKey, node: Node) -> Option<Node> {
        self.0.insert(key, node)
    }
}

impl Deref for Nodes {
    type Target = IndexMap<NodeKey, Node>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Only a `main` node, with no lines.
impl Default for Nodes {
    fn default() -> Self {
        Nodes(IndexMap::from([(NodeKey::main(), Node::default())]))
    }
}

/// Fails with [`NodesError::MissingMain`] if no node is `main`, and with
/// [`NodesError::MainHasParams`] or [`NodesError::MainHasMutates`] if it has `params` or
/// `mutates`.
impl TryFrom<IndexMap<NodeKey, Node>> for Nodes {
    type Error = NodesError;

    fn try_from(map: IndexMap<NodeKey, Node>) -> Result<Self, Self::Error> {
        match map.get(NodeKey::MAIN) {
            None => Err(NodesError::MissingMain),
            Some(main) if !main.params().is_empty() => Err(NodesError::MainHasParams),
            Some(main) if !main.mutates().is_empty() => Err(NodesError::MainHasMutates),
            Some(_) => Ok(Nodes(map)),
        }
    }
}

impl From<Nodes> for IndexMap<NodeKey, Node> {
    fn from(nodes: Nodes) -> Self {
        nodes.0
    }
}

impl<'a> IntoIterator for &'a Nodes {
    type Item = (&'a NodeKey, &'a Node);
    type IntoIter = indexmap::map::Iter<'a, NodeKey, Node>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut Nodes {
    type Item = (&'a NodeKey, &'a mut Node);
    type IntoIter = indexmap::map::IterMut<'a, NodeKey, Node>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl IntoIterator for Nodes {
    type Item = (NodeKey, Node);
    type IntoIter = indexmap::map::IntoIter<NodeKey, Node>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// Written by hand so that a name written twice is an error, not the later node silently
/// replacing the earlier: neither `serde_yaml` nor `IndexMap` reports it.
impl<'de> Deserialize<'de> for Nodes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Nodes;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of node names to lists of lines")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut nodes = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(key) = map.next_key::<NodeKey>()? {
                    match nodes.entry(key) {
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(NodesError::DuplicateNode(
                                entry.key().clone(),
                            )));
                        }
                        Entry::Vacant(entry) => {
                            entry.insert(map.next_value::<Node>()?);
                        }
                    }
                }
                Nodes::try_from(nodes).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Line;

    fn key(s: &str) -> NodeKey {
        s.parse().unwrap()
    }

    #[track_caller]
    fn node(yaml: &str) -> Node {
        serde_yaml::from_str(yaml).unwrap_or_else(|error| panic!("{yaml:?}: {error}"))
    }

    #[track_caller]
    fn line(yaml: &str) -> Line {
        serde_yaml::from_str(yaml).unwrap_or_else(|error| panic!("{yaml:?}: {error}"))
    }

    /// The node names, in order.
    fn names(nodes: &Nodes) -> Vec<&str> {
        nodes.keys().map(|key| key.as_str()).collect()
    }

    /// Nodes named `names`, in that order, each with no line.
    #[track_caller]
    fn empty_nodes(names: &[&str]) -> Nodes {
        Nodes::new(names.iter().map(|name| (key(name), Node::default()))).unwrap()
    }

    #[test]
    fn round_trip_keeps_the_order() {
        let yaml = "main:\n- return: a\nfoo:\n- return: b\nbar:\n- return: c\n";
        let nodes: Nodes = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(names(&nodes), ["main", "foo", "bar"]);
        assert_eq!(nodes["foo"], node("- return: b\n"));
        assert_eq!(serde_yaml::to_string(&nodes).unwrap(), yaml);
    }

    #[test]
    fn default_is_an_empty_main() {
        let nodes = Nodes::default();
        assert_eq!(names(&nodes), ["main"]);
        assert!(nodes.main().is_empty());
        assert_eq!(serde_yaml::to_string(&nodes).unwrap(), "main: []\n");
    }

    #[test]
    fn deserializing_checks_main_and_duplicates() {
        let missing_main = "no 'main' node, where a dialogue starts";
        let defined_twice = "node 'foo' is defined twice";
        for (source, expected) in [
            ("foo: []\n", missing_main),
            ("main: []\nfoo: []\nfoo: []\n", defined_twice),
        ] {
            let Err(error) = serde_yaml::from_str::<Nodes>(source) else {
                panic!("{source:?} was read, but should fail with {expected:?}");
            };
            let error = error.to_string();
            assert!(error.contains(expected), "{source:?}: {error}");
        }
    }

    #[test]
    fn new_checks_main_and_duplicates() {
        assert_eq!(names(&empty_nodes(&["foo", "main"])), ["foo", "main"]);
        assert_eq!(
            Nodes::new([(key("foo"), Node::default())]),
            Err(NodesError::MissingMain)
        );
        assert_eq!(
            Nodes::new([
                (key("main"), Node::default()),
                (key("main"), Node::default()),
            ]),
            Err(NodesError::DuplicateNode(key("main")))
        );
    }

    #[test]
    fn try_from_and_into_a_map() {
        let mut map = IndexMap::from(Nodes::default());
        map.insert(key("foo"), Node::default());
        let nodes = Nodes::try_from(map).unwrap();
        assert_eq!(names(&nodes), ["main", "foo"]);

        let mut map = IndexMap::from(nodes);
        map.shift_remove(NodeKey::MAIN);
        assert_eq!(Nodes::try_from(map), Err(NodesError::MissingMain));
    }

    #[test]
    fn insert_appends_a_new_name_and_replaces_in_place() {
        let mut nodes = empty_nodes(&["main", "foo"]);
        assert_eq!(nodes.insert(key("bar"), node("- return: x\n")), None);
        assert_eq!(
            nodes.insert(key("main"), node("- exit: 0\n")),
            Some(Node::default())
        );
        assert_eq!(names(&nodes), ["main", "foo", "bar"]);
        assert_eq!(nodes.main(), &node("- exit: 0\n"));
        assert_eq!(nodes["bar"], node("- return: x\n"));
    }

    #[test]
    fn main_mut_and_get_mut_change_a_node() {
        let mut nodes: Nodes =
            serde_yaml::from_str("main:\n- return: a\nfoo:\n- return: b\n").unwrap();
        nodes.main_mut()[0] = line("return: y\n");
        nodes.get_mut(&key("foo")).unwrap()[0] = line("return: z\n");
        assert_eq!(nodes.main(), &node("- return: y\n"));
        assert_eq!(nodes["foo"], node("- return: z\n"));
        assert!(nodes.get_mut(&key("bar")).is_none());
    }

    #[test]
    fn iter_mut_reaches_every_node_in_order() {
        let mut nodes: Nodes =
            serde_yaml::from_str("main:\n- return: a\nfoo:\n- return: b\n").unwrap();
        for (name, node) in &mut nodes {
            node[0].id = Some(name.as_str().parse().unwrap());
        }
        for (name, node) in nodes.iter_mut() {
            node[0].r#if = Some(name.as_str().parse().unwrap());
        }
        assert_eq!(nodes.main(), &node("- id: main\n  if: main\n  return: a\n"));
        assert_eq!(nodes["foo"], node("- id: foo\n  if: foo\n  return: b\n"));
    }

    #[test]
    fn into_iter_goes_in_order() {
        let nodes = empty_nodes(&["main", "foo"]);
        let borrowed: Vec<&str> = (&nodes).into_iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(borrowed, ["main", "foo"]);
        let owned: Vec<NodeKey> = nodes.into_iter().map(|(key, _)| key).collect();
        assert_eq!(owned, [key("main"), key("foo")]);
    }

    #[test]
    fn main_cannot_take_params() {
        let yaml = "main:\n  params:\n    n: integer\n  lines: []\n";
        let error = serde_yaml::from_str::<Nodes>(yaml).unwrap_err().to_string();
        assert!(error.contains("node 'main' cannot take params"), "{error}");

        let other = "main: []\nfoo:\n  params:\n    n: integer\n  lines: []\n";
        let nodes: Nodes = serde_yaml::from_str(other).unwrap();
        assert_eq!(nodes["foo"].params().len(), 1);
    }

    #[test]
    fn main_cannot_have_mutates() {
        let yaml = "main:\n  mutates: [gold]\n  lines: []\n";
        let error = serde_yaml::from_str::<Nodes>(yaml).unwrap_err().to_string();
        assert!(
            error.contains("node 'main' cannot have `mutates`"),
            "{error}"
        );
    }
}

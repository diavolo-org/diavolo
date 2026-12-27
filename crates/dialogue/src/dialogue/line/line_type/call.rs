use super::Return;
use crate::dialogue::line::JsExpression;
use crate::dialogue::node_key::NodeKey;
use crate::dialogue::params::ParamName;
use crate::dialogue::qualified::Qualified;
use crate::dialogue::texts::{TemplateText, Text};

use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};

/// A `call` line: the node it calls (the value of the `call` key) and the values it gives the
/// node's params (`args`). [`Line`](crate::Line) reads and writes the keys.
#[derive(Debug, PartialEq, Clone)]
pub struct Call {
    pub target: CallTarget,
    pub args: CallArgs,
}

/// The `args` of a `call` line: for each param of the called node, the expression whose value
/// it gets, in the order written. Those of an `emit` or an `await` line are for the params of
/// the event it sends. Each name is given once.
///
/// An expression is written as the value of `return` is: a string to evaluate, or a number, a
/// boolean or `null` (`undefined`).
#[derive(Debug, PartialEq, Clone, Default)]
pub struct CallArgs(IndexMap<ParamName, JsExpression>);

/// Two values for the same param in one line's `args`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("arg '{0}' is given twice")]
pub struct DuplicateCallArgError(pub ParamName);

impl CallArgs {
    /// Args in the order given. Fails if a name is given twice.
    pub fn new(
        args: impl IntoIterator<Item = (ParamName, JsExpression)>,
    ) -> Result<Self, DuplicateCallArgError> {
        let mut map = IndexMap::new();
        for (name, expression) in args {
            match map.entry(name) {
                Entry::Occupied(entry) => {
                    return Err(DuplicateCallArgError(entry.key().clone()));
                }
                Entry::Vacant(entry) => {
                    entry.insert(expression);
                }
            }
        }
        Ok(CallArgs(map))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The expression given for the param named `name`.
    pub fn get(&self, name: &str) -> Option<&JsExpression> {
        self.0.get(name)
    }

    /// Names and expressions, in the order written.
    pub fn iter(&self) -> indexmap::map::Iter<'_, ParamName, JsExpression> {
        self.0.iter()
    }

    /// Names, in the order written.
    pub fn keys(&self) -> indexmap::map::Keys<'_, ParamName, JsExpression> {
        self.0.keys()
    }
}

impl<'a> IntoIterator for &'a CallArgs {
    type Item = (&'a ParamName, &'a JsExpression);
    type IntoIter = indexmap::map::Iter<'a, ParamName, JsExpression>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

// Each expression is read and written as the value of `return` is.
impl Serialize for CallArgs {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (name, expression) in self {
            let value = Return {
                expression: expression.clone(),
            };
            map.serialize_entry(name, &value)?;
        }
        map.end()
    }
}

/// Written by hand so that a name given twice is an error, not the later value silently
/// replacing the earlier: neither `serde_yaml` nor `IndexMap` reports it.
impl<'de> Deserialize<'de> for CallArgs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = CallArgs;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of param names to the expressions they get")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut args = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(name) = map.next_key::<ParamName>()? {
                    match args.entry(name) {
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(DuplicateCallArgError(
                                entry.key().clone(),
                            )));
                        }
                        Entry::Vacant(entry) => {
                            entry.insert(map.next_value::<Return>()?.expression);
                        }
                    }
                }
                Ok(CallArgs(args))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

/// The node a `call` line calls, as written in the dialogue file.
#[derive(Debug, PartialEq, Clone)]
pub enum CallTarget {
    /// A node name, of the file itself or of an import (`shop.buy`), given by a text with no
    /// `${...}` and checked at parse time against the rule for names. The text's escapes are resolved first: `a\x62` names `ab`.
    Node(Qualified<NodeKey>),
    /// A template, evaluated when the line is run; the result is the node name.
    Template(TemplateText),
}

impl Display for CallTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallTarget::Node(node_key) => write!(f, "{node_key}"),
            CallTarget::Template(text) => write!(f, "{text}"),
        }
    }
}

impl Serialize for CallTarget {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CallTarget {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error;

        match Text::deserialize(deserializer)? {
            Text::Template(template) => Ok(CallTarget::Template(template)),
            Text::Literal(literal) if literal.value().is_empty() => {
                Err(D::Error::custom("call target must not be empty"))
            }
            Text::Literal(literal) => literal
                .value()
                .parse()
                .map(CallTarget::Node)
                .map_err(D::Error::custom),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(yaml: &str) -> Result<CallTarget, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    #[test]
    fn deserialize() {
        use CallTarget::*;
        let cases = [
            ("foo", Node("foo".parse().unwrap())),
            ("_a1", Node("_a1".parse().unwrap())),
            ("${x}", Template("${x}".parse().unwrap())),
            ("'a${x}'", Template("a${x}".parse().unwrap())),
            (r"'a\x62'", Node("ab".parse().unwrap())),
        ];
        for (yaml, expected) in cases {
            assert_eq!(target(yaml).unwrap(), expected, "{yaml}");
        }
    }

    #[test]
    fn deserialize_rejects_invalid_templates() {
        for (yaml, expected) in [
            ("'a`b'", "must be written as"),
            ("'${x'", "is not a valid template literal"),
        ] {
            let error = target(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }

    #[test]
    fn deserialize_rejects_empty() {
        let error = target("''").unwrap_err();
        assert!(error.to_string().contains("must not be empty"), "{error}");
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names that are refused")]
    fn deserialize_rejects_invalid_node_names() {
        for yaml in ["'a b'", "$x", "a-b", "序章"] {
            let error = target(yaml).unwrap_err();
            assert!(
                error.to_string().contains("is not an identifier"),
                "{yaml}: {error}"
            );
        }
    }

    fn args(yaml: &str) -> Result<CallArgs, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    #[test]
    fn args_keep_order_and_round_trip() {
        let yaml = "name: player\ntimes: 2.0\nloud: true\n";
        let read = args(yaml).unwrap();
        let names: Vec<_> = read.keys().map(ParamName::as_str).collect();
        assert_eq!(names, ["name", "times", "loud"]);
        assert_eq!(read.get("name").unwrap().as_str(), "player");
        assert_eq!(read.get("times").unwrap().as_str(), "2");
        assert_eq!(
            serde_yaml::to_string(&read).unwrap(),
            "name: player\ntimes: 2.0\nloud: true\n"
        );
    }

    #[test]
    fn args_are_checked() {
        for (yaml, expected) in [
            ("n: 1\nn: 2\n", "arg 'n' is given twice"),
            ("n: ''\n", "must not be empty"),
            ("n: [1]\n", "expected a string to evaluate"),
            ("1st: 1\n", "is not an identifier"),
        ] {
            let error = args(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
        let name: ParamName = "n".parse().unwrap();
        let one = JsExpression::try_from("1".to_owned()).unwrap();
        assert_eq!(
            CallArgs::new([(name.clone(), one.clone()), (name.clone(), one)]),
            Err(DuplicateCallArgError(name))
        );
    }

    #[test]
    fn serialize_keeps_value() {
        for yaml in ["foo\n", "${x}\n"] {
            let serialized = serde_yaml::to_string(&target(yaml).unwrap()).unwrap();
            assert_eq!(serialized, yaml);
        }
    }
}

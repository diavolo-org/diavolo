use crate::dialogue::node_key::NodeKey;
use crate::dialogue::texts::{TemplateText, Text};

use serde::{Deserialize, Serialize};
use std::fmt::Display;

/// A `call` line. It reads and writes the value of the `call` key; [`Line`](crate::Line)
/// reads and writes the key.
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Call {
    pub target: CallTarget,
}

/// The node a `call` line calls, as written in the dialogue file.
#[derive(Debug, PartialEq, Clone)]
pub enum CallTarget {
    /// A node name, given by a text with no `${...}` and checked at parse time against the
    /// rule for node names. The text's escapes are resolved first: `a\x62` names `ab`.
    Node(NodeKey),
    /// A template, evaluated when the line is run; the result is the node name.
    Template(TemplateText),
}

impl Display for CallTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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
                .into_value()
                .try_into()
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
    fn deserialize_rejects_invalid_node_names() {
        for yaml in ["'a b'", "$x", "a-b", "序章"] {
            let error = target(yaml).unwrap_err();
            assert!(
                error.to_string().contains("is not an identifier"),
                "{yaml}: {error}"
            );
        }
    }

    #[test]
    fn serialize_keeps_value() {
        for yaml in ["foo\n", "${x}\n"] {
            let serialized = serde_yaml::to_string(&target(yaml).unwrap()).unwrap();
            assert_eq!(serialized, yaml);
        }
    }
}

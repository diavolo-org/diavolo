use super::super::LineId;
use crate::dialogue::node::Node;
use crate::dialogue::texts::{TemplateText, Text};

use serde::{Deserialize, Serialize};
use std::fmt::Display;
use std::str::FromStr;

/// A `goto` line. It reads and writes the value of the `goto` key; [`Line`](crate::Line)
/// reads and writes the key.
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Goto {
    pub value: GotoValue,
}

/// Where a `goto` jumps to, within the current node.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum GotoTarget {
    /// A line index, counted from 0.
    Index(usize),
    /// A line's `id`.
    Id(LineId),
}

impl GotoTarget {
    /// The index of the line this target names in `node`, or `None` if there is no such line.
    pub fn resolve(&self, node: &Node) -> Option<usize> {
        match self {
            GotoTarget::Index(idx) => (*idx < node.len()).then_some(*idx),
            GotoTarget::Id(id) => node.index_of(id),
        }
    }
}

/// Why a string cannot be a [`GotoTarget`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("goto target '{0}' is neither a line index nor a line id")]
pub struct ParseGotoTargetError(pub String);

/// A canonical decimal string (`0`, or digits not starting with `0`) is an index; otherwise it
/// must be a line id. This is the rule JavaScript uses for array indexes, so a string reads as
/// the same line here as in `lines[...]`: `'007'`, `'+1'` and `' 1'` are rejected, though
/// `usize::from_str` would take some of them.
impl FromStr for GotoTarget {
    type Err = ParseGotoTargetError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let is_canonical_index = s.bytes().all(|b| b.is_ascii_digit())
            && (s == "0" || s.bytes().next().is_some_and(|b| b != b'0'));
        if is_canonical_index {
            s.parse()
                .map(GotoTarget::Index)
                .map_err(|_| ParseGotoTargetError(s.to_owned()))
        } else {
            s.parse()
                .map(GotoTarget::Id)
                .map_err(|_| ParseGotoTargetError(s.to_owned()))
        }
    }
}

impl Display for GotoTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GotoTarget::Index(idx) => write!(f, "{idx}"),
            GotoTarget::Id(id) => write!(f, "{id}"),
        }
    }
}

/// The value of a `goto` line as written in the dialogue file.
#[derive(Debug, PartialEq, Clone)]
pub enum GotoValue {
    /// A fixed target, checked when the dialogue is loaded.
    Target(GotoTarget),
    /// A template (a text with `${...}`), evaluated when the line is run; the result is read
    /// as a [`GotoTarget`].
    Template(TemplateText),
}

impl Serialize for GotoValue {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            GotoValue::Target(GotoTarget::Index(idx)) => serializer.serialize_u64(*idx as u64),
            GotoValue::Target(GotoTarget::Id(id)) => serializer.serialize_str(id),
            GotoValue::Template(template) => template.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for GotoValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de;

        // A visitor rather than `#[serde(untagged)]`, which would report only that no
        // variant matched, not that `-1` is negative.
        struct Visitor;

        impl Visitor {
            fn not_an_index<E: de::Error>(value: impl Display) -> E {
                E::custom(format!(
                    "a goto line index must be an integer from 0, but it is {value}"
                ))
            }
        }

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = GotoValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a line index, a line id or a template")
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                usize::try_from(v)
                    .map(|n| GotoValue::Target(GotoTarget::Index(n)))
                    .map_err(|_| Self::not_an_index(v))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                usize::try_from(v)
                    .map(|n| GotoValue::Target(GotoTarget::Index(n)))
                    .map_err(|_| Self::not_an_index(v))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Err(Self::not_an_index(v))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                self.visit_string(v.to_owned())
            }

            fn visit_string<E: de::Error>(self, s: String) -> Result<Self::Value, E> {
                match Text::parse(s).map_err(E::custom)? {
                    Text::Template(template) => Ok(GotoValue::Template(template)),
                    Text::Literal(literal) => match literal.value().parse() {
                        Ok(target) => Ok(GotoValue::Target(target)),
                        Err(e) => Err(E::custom(format!(
                            "{e}, and is not a template (no '${{...}}')"
                        ))),
                    },
                }
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(yaml: &str) -> Result<GotoValue, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    fn id(s: &str) -> GotoTarget {
        GotoTarget::Id(s.parse().unwrap())
    }

    #[test]
    fn values_are_classified() {
        use GotoValue::*;
        let cases = [
            ("0", Target(GotoTarget::Index(0))),
            ("3000000000", Target(GotoTarget::Index(3000000000))),
            ("'1'", Target(GotoTarget::Index(1))),
            ("choice_a", Target(id("choice_a"))),
            ("_x1", Target(id("_x1"))),
            ("${x}", Template("${x}".parse().unwrap())),
            ("'a${x}'", Template("a${x}".parse().unwrap())),
            (r"'\x31'", Target(GotoTarget::Index(1))),
        ];
        for (yaml, expected) in cases {
            assert_eq!(value(yaml).unwrap(), expected, "{yaml}");
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names that are refused")]
    fn invalid_strings_are_rejected() {
        for yaml in [
            "''",
            "'007'",
            "'00'",
            "007",
            "'+1'",
            "' 1'",
            "'-1'",
            "foo-bar",
            "'1a'",
            "$x",
            "購入確認",
            "'99999999999999999999999'",
        ] {
            assert!(value(yaml).is_err(), "{yaml}");
        }
    }

    #[test]
    fn non_index_values_say_why() {
        for (yaml, expected) in [
            ("-1", "from 0, but it is -1"),
            ("1.5", "from 0, but it is 1.5"),
            ("true", "expected a line index, a line id or a template"),
            ("foo-bar", "and is not a template"),
            ("'a`${x}'", "must be written as"),
        ] {
            let error = value(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }

    #[test]
    fn targets_parse_like_values() {
        assert_eq!("12".parse(), Ok(GotoTarget::Index(12)));
        assert_eq!("q1".parse(), Ok(id("q1")));
        assert!("+1".parse::<GotoTarget>().is_err());
        assert_eq!("0".parse(), Ok(GotoTarget::Index(0)));
        assert!("01".parse::<GotoTarget>().is_err());
        assert!("${x}".parse::<GotoTarget>().is_err());
    }
}

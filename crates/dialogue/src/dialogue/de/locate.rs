//! Finds where a line or a declaration of a dialogue is in its source text.
//!
//! serde_yaml does not hand out positions of values, but it puts the position of the value
//! being read on an error that a `Deserialize` impl raises. So the source is read again
//! with a seed that walks to `nodes.<node>[<index>]` (or `nodes.<node>.lines[<index>]` for a
//! node written as a map), `params`, `nodes.<node>.params`, `nodes.<node>.mutates`,
//! `types.<name>`, `events.<name>` or `imports.<name>`, and fails there with a marker error, whose position is the value's.

use crate::dialogue::line_location::DialogueLocation;
use crate::dialogue::validate_impl::SourcePosition;

use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::fmt;

/// The message of the error raised at the value, told apart from any other error by it.
const FOUND: &str = "diavolo-dialogue: value located";

/// Where `location` is in a YAML source, `None` if it cannot be found.
pub(crate) fn in_yaml(source: &str, location: &DialogueLocation) -> Option<SourcePosition> {
    let steps = match location {
        DialogueLocation::Line(line) => vec![
            Step::Key("nodes"),
            Step::Key(line.node_key().as_str()),
            Step::Line(line.index()),
        ],
        DialogueLocation::Params => vec![Step::Key("params")],
        DialogueLocation::NodeParams(node) => {
            vec![
                Step::Key("nodes"),
                Step::Key(node.as_str()),
                Step::Key("params"),
            ]
        }
        DialogueLocation::NodeMutates(node) => {
            vec![
                Step::Key("nodes"),
                Step::Key(node.as_str()),
                Step::Key("mutates"),
            ]
        }
        DialogueLocation::Type(name) => vec![Step::Key("types"), Step::Key(name.as_str())],
        DialogueLocation::Event(name) => vec![Step::Key("events"), Step::Key(name.as_str())],
        DialogueLocation::Import(name) => vec![Step::Key("imports"), Step::Key(name.as_str())],
    };
    let error = Walk(&steps)
        .deserialize(serde_yaml::Deserializer::from_str(source))
        .err()?;
    let position = error.location()?;
    error
        .to_string()
        .contains(FOUND)
        .then(|| SourcePosition::new(position.line(), position.column()))
}

/// One step of the way to a value.
#[derive(Debug, Clone, Copy)]
enum Step<'a> {
    /// The value of the key in a map.
    Key(&'a str),
    /// The line at the index of a node, through `lines` if the node is a map.
    Line(usize),
}

/// Walks the steps, then fails at the value it has reached.
#[derive(Debug, Clone, Copy)]
struct Walk<'a>(&'a [Step<'a>]);

impl<'de> DeserializeSeed<'de> for Walk<'_> {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl Walk<'_> {
    /// The value is reached when no step is left: fail there, so that the error has its
    /// position. A value of the wrong form on the way is not found.
    fn found<E: de::Error>(self) -> Result<(), E> {
        if self.0.is_empty() {
            Err(E::custom(FOUND))
        } else {
            Ok(())
        }
    }
}

impl<'de> Visitor<'de> for Walk<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a dialogue")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let key = match self.0.first() {
            None => return self.found(),
            Some(Step::Key(key)) => *key,
            Some(Step::Line(_)) => "lines",
        };
        while let Some(found) = map.next_key::<String>()? {
            if found == key {
                let rest = match self.0 {
                    [Step::Key(_), rest @ ..] => rest,
                    // `lines` of a node written as a map: the line is still to be reached.
                    steps => steps,
                };
                return map.next_value_seed(Walk(rest));
            }
            map.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let (index, rest) = match self.0 {
            [] => return self.found(),
            [Step::Line(index), rest @ ..] => (*index, rest),
            [Step::Key(_), ..] => return Ok(()),
        };
        for _ in 0..index {
            if seq.next_element::<IgnoredAny>()?.is_none() {
                return Ok(());
            }
        }
        seq.next_element_seed(Walk(rest))?;
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        self.found()
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        self.found()
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        self.found()
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        self.found()
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        self.found()
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        self.found()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeKey;
    use crate::dialogue::line_location::LineLocation;

    fn at(node: &str, index: usize) -> DialogueLocation {
        LineLocation::new(node.parse::<NodeKey>().unwrap(), index).into()
    }

    #[test]
    fn finds_a_line_in_yaml() {
        let source =
            "name: x\nnodes:\n  main:\n  - return: a\n  other:\n  - return: b\n  -   return: c\n";
        assert_eq!(
            in_yaml(source, &at("main", 0)),
            Some(SourcePosition::new(4, 5))
        );
        assert_eq!(
            in_yaml(source, &at("other", 1)),
            Some(SourcePosition::new(7, 7))
        );
        assert_eq!(in_yaml(source, &at("other", 2)), None);
        assert_eq!(in_yaml(source, &at("nowhere", 0)), None);
    }

    #[test]
    fn finds_a_line_of_a_node_with_params() {
        let source = "nodes:\n  main: []\n  foo:\n    params:\n      n: integer\n    lines:\n    - return: a\n";
        assert_eq!(
            in_yaml(source, &at("foo", 0)),
            Some(SourcePosition::new(7, 7))
        );
    }

    #[test]
    fn finds_declarations() {
        let source = "params:\n  a: Quest\ntypes:\n  Other: {}\n  Quest:\n    id: string\nnodes:\n  main: []\n  foo:\n    params:\n      n: integer\n    lines: []\n";
        assert_eq!(
            in_yaml(source, &DialogueLocation::Params),
            Some(SourcePosition::new(2, 3))
        );
        assert_eq!(
            in_yaml(source, &DialogueLocation::Type("Quest".parse().unwrap())),
            Some(SourcePosition::new(6, 5))
        );
        assert_eq!(
            in_yaml(
                source,
                &DialogueLocation::NodeParams("foo".parse().unwrap())
            ),
            Some(SourcePosition::new(11, 7))
        );
        assert_eq!(
            in_yaml(
                source,
                &DialogueLocation::NodeParams("main".parse().unwrap())
            ),
            None
        );
    }

    #[test]
    fn other_errors_are_not_positions() {
        assert_eq!(in_yaml("nodes: [", &at("main", 0)), None);
    }
}

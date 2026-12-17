//! Finds where a line of a dialogue starts in its source text.
//!
//! serde_yaml does not hand out positions of values, but it puts the position of the value
//! being read on an error that a `Deserialize` impl raises. So the source is read again
//! with seeds that walk to `nodes.<node>[<index>]` (or `nodes.<node>.lines[<index>]` for a
//! node written as a map) and fail there with a marker error, whose position is the line's.

use crate::dialogue::line_location::LineLocation;
use crate::dialogue::validate_impl::SourcePosition;

use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::fmt;

/// The message of the error raised at the line, told apart from any other error by it.
const FOUND: &str = "diavolo-dialogue: line located";

/// Where `location`'s line starts in a YAML source, `None` if it cannot be found.
pub(crate) fn in_yaml(source: &str, location: &LineLocation) -> Option<SourcePosition> {
    let error = Root(location)
        .deserialize(serde_yaml::Deserializer::from_str(source))
        .err()?;
    let position = error.location()?;
    error
        .to_string()
        .contains(FOUND)
        .then(|| SourcePosition::new(position.line(), position.column()))
}

/// The whole dialogue: walks into `nodes`.
struct Root<'a>(&'a LineLocation);

impl<'de> DeserializeSeed<'de> for Root<'_> {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Root<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a dialogue")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == "nodes" {
                return map.next_value_seed(Nodes(self.0));
            }
            map.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }
}

/// `nodes`: walks into the node of the location.
struct Nodes<'a>(&'a LineLocation);

impl<'de> DeserializeSeed<'de> for Nodes<'_> {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Nodes<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the nodes")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == self.0.node_key().as_str() {
                return map.next_value_seed(Node(self.0.index()));
            }
            map.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }
}

/// A node: walks to the line at the index, through `lines` if the node is a map.
struct Node(usize);

impl<'de> DeserializeSeed<'de> for Node {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Node {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the lines of a node")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == "lines" {
                return map.next_value_seed(self);
            }
            map.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        for _ in 0..self.0 {
            if seq.next_element::<IgnoredAny>()?.is_none() {
                return Ok(());
            }
        }
        seq.next_element_seed(Line)?;
        Ok(())
    }
}

/// The line: fails as soon as it is reached, inside the deserializer, which then puts the line's
/// position on the error.
struct Line;

impl<'de> DeserializeSeed<'de> for Line {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Line {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a line")
    }

    fn visit_map<A: MapAccess<'de>>(self, _map: A) -> Result<(), A::Error> {
        Err(de::Error::custom(FOUND))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeKey;

    fn at(node: &str, index: usize) -> LineLocation {
        LineLocation::new(node.parse::<NodeKey>().unwrap(), index)
    }

    #[test]
    fn finds_a_line_in_yaml() {
        let source =
            "name: x\nnodes:\n  main:\n  - eval: a\n  other:\n  - eval: b\n  -   eval: c\n";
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
        let source = "nodes:\n  main: []\n  foo:\n    params:\n      n: integer\n    lines:\n    - eval: a\n";
        assert_eq!(
            in_yaml(source, &at("foo", 0)),
            Some(SourcePosition::new(7, 7))
        );
    }

    #[test]
    fn other_errors_are_not_positions() {
        assert_eq!(in_yaml("nodes: [", &at("main", 0)), None);
    }
}

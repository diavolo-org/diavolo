use super::super::JsExpression;
use super::r#return::{deserialize_value, serialize_value};
use crate::dialogue::params::ParamPath;

use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A `set` line: gives `mut` params, or values in them, new values, then goes on to the next
/// line. It is the one line that changes params.
///
/// Every expression is evaluated before anything is changed, and either all the changes are
/// made or none, so the order they are written in does not matter: there is at least one, and
/// no target is, or is in, another.
///
/// An expression is written as the value of `return` is, but for `null`, which no param can be.
///
/// It reads and writes the value of the `set` key; [`Line`](crate::Line) reads and writes the
/// key.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Set(Vec<(ParamPath, JsExpression)>);

/// Why targets and expressions cannot be a [`Set`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SetError {
    #[error("set must not be empty")]
    Empty,
    #[error("'{0}' is set twice")]
    Twice(ParamPath),
    #[error("'{outer}' and '{inner}' cannot be set together, as one is in the other")]
    Overlap { outer: ParamPath, inner: ParamPath },
}

impl Set {
    /// The changes, in the order given.
    pub fn new(
        changes: impl IntoIterator<Item = (ParamPath, JsExpression)>,
    ) -> Result<Self, SetError> {
        let changes: Vec<_> = changes.into_iter().collect();
        if changes.is_empty() {
            return Err(SetError::Empty);
        }
        for (index, (target, _)) in changes.iter().enumerate() {
            for (earlier, _) in &changes[..index] {
                let (outer, inner) = if earlier == target {
                    return Err(SetError::Twice(target.clone()));
                } else if earlier.contains(target) {
                    (earlier, target)
                } else if target.contains(earlier) {
                    (target, earlier)
                } else {
                    continue;
                };
                return Err(SetError::Overlap {
                    outer: outer.clone(),
                    inner: inner.clone(),
                });
            }
        }
        Ok(Self(changes))
    }

    /// What is set, and the expression whose value it gets, in the order written.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&ParamPath, &JsExpression)> {
        self.0
            .iter()
            .map(|(target, expression)| (target, expression))
    }
}

impl Serialize for Set {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        struct Value<'a>(&'a JsExpression);

        impl Serialize for Value<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serialize_value(self.0, serializer)
            }
        }

        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (target, expression) in self.iter() {
            map.serialize_entry(target, &Value(expression))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Set {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Value(#[serde(deserialize_with = "deserialize_value")] JsExpression);

        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Set;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of params to the expressions whose values they get")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut changes = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(target) = map.next_key::<ParamPath>()? {
                    changes.push((target, map.next_value::<Value>()?.0));
                }
                Set::new(changes).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_keep_order_and_round_trip() {
        let yaml = "gold: gold - 30\nbag.potion: 1.0\nmet: true\nplayer.name: '\"Ann\"'\n";
        let set: Set = serde_yaml::from_str(yaml).unwrap();
        let read: Vec<_> = set
            .iter()
            .map(|(target, expression)| (target.to_string(), expression.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                ("gold".to_owned(), "gold - 30"),
                ("bag.potion".to_owned(), "1"),
                ("met".to_owned(), "true"),
                ("player.name".to_owned(), "\"Ann\""),
            ]
        );
        assert_eq!(serde_yaml::to_string(&set).unwrap(), yaml);
    }

    #[test]
    fn changes_are_checked() {
        for (yaml, expected) in [
            ("{}", "set must not be empty"),
            ("gold: 1\ngold: 2\n", "'gold' is set twice"),
            (
                "p.bag.n: 1\np: x\n",
                "'p' and 'p.bag.n' cannot be set together",
            ),
            (
                "p.bag: x\np.bag.n: 1\n",
                "'p.bag' and 'p.bag.n' cannot be set together",
            ),
            ("gold: ~\n", "must have a value"),
            ("gold: ''\n", "must not be empty"),
            ("gold: [1]\n", "expected a string to evaluate"),
            ("gold: x = 1\n", "cannot assign"),
            ("lines.a: 1\n", "already a global variable"),
            ("gold.: 1\n", "name must not be empty"),
            ("quests[0]: 1\n", "is not an identifier"),
            ("gold = 1\n", "expected a map of params"),
        ] {
            let error = serde_yaml::from_str::<Set>(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml:?}: {error}");
        }
        // Names that only start alike do not overlap.
        assert!(serde_yaml::from_str::<Set>("p.a: 1\np.ab: 1\npa: 1\n").is_ok());
    }
}

//! The events a dialogue declares (`events` in a dialogue file), which its `emit` and `await`
//! lines send to the host.

use super::de::strict;
use super::ident::{IDENT_RULE, ident_newtype};
use super::params::{ParamName, ParamType, Params};

use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;

ident_newtype! {
    /// The name of an event, a key of `events` in a dialogue file, by which an `emit` or an
    /// `await` line names it. It follows the rule for every name.
    pub struct EventName(Ident);
    error = ParseEventNameError;
}

/// Why a string cannot be an [`EventName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseEventNameError {
    #[error("event name must not be empty")]
    Empty,
    #[error("event name '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

/// The declaration of an event: the params a line that sends it gives values for (its
/// `args`), and the type of the result the host completes it with, if it has one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    params: Params,
    result: Option<ParamType>,
}

/// A `mut` param of an event: only the dialogue's own params can be `mut`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "event param '{0}' cannot be `mut`: only the dialogue's own params can; \
     the host gives a value back as the event's result"
)]
pub struct MutableEventParamError(pub ParamName);

impl Event {
    /// An event taking `params`, and completed with a `result` of the type, if any. Fails if a
    /// param is `mut`.
    pub fn new(params: Params, result: Option<ParamType>) -> Result<Self, MutableEventParamError> {
        if let Some((name, _)) = params.iter().find(|(_, var)| var.is_mutable()) {
            return Err(MutableEventParamError(name.clone()));
        }
        Ok(Self { params, result })
    }

    /// The params a line that sends the event gives values for, in the order they are written.
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The type of the result the host gives when it completes the event, `None` if it gives
    /// none.
    pub fn result(&self) -> Option<&ParamType> {
        self.result.as_ref()
    }
}

/// An [`Event`] as written, before its params are checked not to be `mut`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEvent {
    #[serde(default, deserialize_with = "strict::not_null")]
    params: Params,
    #[serde(default, deserialize_with = "strict::some")]
    result: Option<ParamType>,
}

impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let RawEvent { params, result } = RawEvent::deserialize(deserializer)?;
        Event::new(params, result).map_err(de::Error::custom)
    }
}

impl Serialize for Event {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if !self.params.is_empty() {
            map.serialize_entry("params", &self.params)?;
        }
        if let Some(result) = &self.result {
            map.serialize_entry("result", result)?;
        }
        map.end()
    }
}

/// The events a dialogue declares (`events` in a dialogue file), in the order they are
/// written. Each name is declared once.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Events(IndexMap<EventName, Event>);

/// Two events of the same name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("event '{0}' is declared twice")]
pub struct DuplicateEventError(pub EventName);

impl Events {
    /// Events declared in the order given. Fails if a name is declared twice.
    pub fn new(
        events: impl IntoIterator<Item = (EventName, Event)>,
    ) -> Result<Self, DuplicateEventError> {
        let mut map = IndexMap::new();
        for (name, event) in events {
            match map.entry(name) {
                Entry::Occupied(entry) => return Err(DuplicateEventError(entry.key().clone())),
                Entry::Vacant(entry) => {
                    entry.insert(event);
                }
            }
        }
        Ok(Self(map))
    }

    /// The declaration of the event named `name`.
    pub fn get(&self, name: &str) -> Option<&Event> {
        self.0.get(name)
    }

    /// Names and declarations, in the order they are written.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&EventName, &Event)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for Events {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

/// Written by hand so that a name declared twice is an error, not the later one silently
/// replacing the earlier: neither `serde_yaml` nor `IndexMap` reports it.
impl<'de> Deserialize<'de> for Events {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Events;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of event names to their declarations")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut events = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(name) = map.next_key::<EventName>()? {
                    events.push((name, map.next_value_seed(strict::NotNull::new())?));
                }
                Events::new(events).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn assert_error(yaml: &str, expected: &str) {
        let error = serde_yaml::from_str::<Events>(yaml)
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{yaml:?}: {error}");
    }

    #[test]
    fn round_trip_in_order() {
        let yaml = "\
start_battle:
  params:
    enemy: string
  result: string
fade_out: {}
ask_quest:
  result: list<Quest>
";
        let events: Events = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(serde_yaml::to_string(&events).unwrap(), yaml);
        assert_eq!(events.len(), 3);
        assert_eq!(
            events.get("start_battle").unwrap().result(),
            Some(&ParamType::String)
        );
        let fade_out = events.get("fade_out").unwrap();
        assert!(fade_out.params().is_empty() && fade_out.result().is_none());
    }

    #[test]
    fn wrong_declarations_are_rejected() {
        assert_error("a: {}\na: {}\n", "event 'a' is declared twice");
        assert_error("a-b: {}\n", "event name 'a-b' is not an identifier");
        assert_error("a:\n", "must have a value");
        assert_error("a:\n  params:\n", "must have a value");
        assert_error("a:\n  result:\n", "must have a value");
        assert_error("a:\n  returns: string\n", "unknown field `returns`");
        assert_error("a:\n  result: mut string\n", "unknown");
        assert_error(
            "a:\n  params:\n    n: mut integer\n",
            "event param 'n' cannot be `mut`",
        );
    }
}

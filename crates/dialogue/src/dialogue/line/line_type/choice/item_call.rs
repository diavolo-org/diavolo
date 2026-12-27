use super::{Call, CallTarget};

use serde::de::value::{StrDeserializer, StringDeserializer};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;

/// What selecting an item of a choice does, as written for that item.
#[derive(Debug, PartialEq, Clone)]
pub enum ItemCall {
    /// Calls a node, over which the choice stays.
    Call(Call),
    /// Goes on to the next line, though the choice's other items call a node: `call: false`.
    GoOn,
}

/// The value of an item's `call` key.
#[derive(Clone)]
pub(super) enum WrittenItemCall {
    Target(CallTarget),
    GoOn,
}

impl Serialize for WrittenItemCall {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Target(target) => target.serialize(serializer),
            Self::GoOn => serializer.serialize_bool(false),
        }
    }
}

impl<'de> Deserialize<'de> for WrittenItemCall {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl de::Visitor<'_> for Visitor {
            type Value = WrittenItemCall;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("the name of a node, or false to call none")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                if value {
                    return Err(E::invalid_value(de::Unexpected::Bool(value), &self));
                }
                Ok(WrittenItemCall::GoOn)
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                CallTarget::deserialize(StrDeserializer::new(value)).map(WrittenItemCall::Target)
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                CallTarget::deserialize(StringDeserializer::new(value)).map(WrittenItemCall::Target)
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

use super::ChoiceTexts;
use crate::dialogue::line::JsExpression;

use serde::de::{self, MapAccess, SeqAccess};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The items of a choice or a selection, under its `choice` or `selection` key.
#[derive(Debug, PartialEq, Clone, Serialize)]
#[serde(untagged)]
pub enum ChoiceItems {
    /// Written in the file, as a list or a map: never empty, in the order they are shown.
    /// Options that name items (a choice's `default`, a selection's `initial` and
    /// `quantity.items`) are checked against them when the dialogue is read.
    Fixed(ChoiceTexts),
    /// A string: a JavaScript expression, evaluated each time the line is reached, that gives
    /// an array of items, each an object with these properties and no others:
    ///
    /// - `key`: a string, a valid [`ChoiceKey`](super::ChoiceKey), unique in the array.
    /// - `text`: a string, or an object of language tag to string.
    ///
    /// and, for a selection only:
    ///
    /// - `min`, `max` (optional, with `options.quantity` only): the item's range, in place of
    ///   `options.quantity.min` and `max`.
    /// - `initial` (optional): the quantity it starts with, or `true` for 1.
    ///
    /// The items are checked then. A choice needs at least one, and its `default` must be one
    /// of them; a selection's `initial` and `quantity.items` cannot be written, as each item
    /// gives its own.
    Expression(JsExpression),
}

impl ChoiceItems {
    /// The items, if written in the file.
    pub fn fixed(&self) -> Option<&ChoiceTexts> {
        match self {
            Self::Fixed(texts) => Some(texts),
            Self::Expression(_) => None,
        }
    }
}

impl From<ChoiceTexts> for ChoiceItems {
    fn from(texts: ChoiceTexts) -> Self {
        Self::Fixed(texts)
    }
}

impl<'de> Deserialize<'de> for ChoiceItems {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ItemsVisitor;

        impl<'de> de::Visitor<'de> for ItemsVisitor {
            type Value = ChoiceItems;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list or a map of items, or a string of JavaScript that gives them")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let expression = JsExpression::try_from(v.to_owned()).map_err(E::custom)?;
                Ok(ChoiceItems::Expression(expression))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                let texts = ChoiceTexts::deserialize(de::value::SeqAccessDeserializer::new(seq))?;
                Ok(ChoiceItems::Fixed(texts))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let texts = ChoiceTexts::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(ChoiceItems::Fixed(texts))
            }
        }

        deserializer.deserialize_any(ItemsVisitor)
    }
}

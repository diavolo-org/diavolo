mod choice_texts;
mod duration_as_f64;

use super::super::JsExpression;
use super::{ItemKey, Items, Message};
use crate::dialogue::de::strict;
pub use choice_texts::{ChoiceTexts, EmptyChoiceTextsError};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// A choice line: the player picks one of its items, and the picked key becomes the line's
/// `selected` in the dialogue's JavaScript context (`prev.selected`, `lines.<id>.selected`).
///
/// ```yaml
/// - choice:
///     buy: { en: Buy }
///     sell: { en: Sell }
///   options:
///     message: { texts: { en: What do you want? } }
///     items:
///       sell: { if: bag.length > 0 }
///     default: buy
///     timeout: 3.5
/// ```
///
/// Its items may also be a JavaScript expression that gives them when the line is reached
/// (see [`Items`]).
///
/// It is read and written by [`Line`](crate::Line), which picks the line type by its
/// `choice` key: its parts are the values of two keys of the line, so it is neither read nor
/// written on its own.
#[derive(Debug, PartialEq, Clone)]
pub struct Choice {
    /// The choices, written under `choice`.
    pub items: Items,
    /// The `options` of the line, `None` when it was not written.
    pub options: Option<ChoiceOptions>,
}

impl Choice {
    /// The message shown with the choices, from `options.message`.
    pub fn message(&self) -> Option<&Message> {
        self.options.as_ref().and_then(|opts| opts.message.as_ref())
    }

    /// The conditions of the item `key` written under `options.items`, if any.
    pub fn conditions(&self, key: &ItemKey) -> Option<&ItemConditions> {
        self.options.as_ref()?.items.as_ref()?.get(key)
    }
}

/// The `options` of a choice line. Unknown keys are rejected, as the schema does.
#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceOptions {
    /// A message shown before the choices, which become available once it has been shown in
    /// full. Its text is written under `texts`, not `message`.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub message: Option<Message>,
    /// When some items are shown and can be selected, by key. Each key must be one of the item
    /// keys, checked by validation. It cannot be written for items from an expression, which
    /// leaves out the items not to show and gives the others their own `enabled`.
    #[serde(
        default,
        deserialize_with = "some_item_conditions",
        skip_serializing_if = "Option::is_none"
    )]
    pub items: Option<IndexMap<ItemKey, ItemConditions>>,
    /// The key picked when `timeout` expires; without it, the first choice that can be selected
    /// is picked. It has no effect without a `timeout`. It must be one of the item keys, and one
    /// that can always be selected, so without conditions in `items`: checked by validation, or
    /// when the line is reached for items from an expression.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub default: Option<ItemKey>,
    /// How long the player has to pick. It counts from when `message` has been shown in full,
    /// or from when the line is reached if there is no message. Without it the choice waits.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub timeout: Option<Timeout>,
}

/// `options.items`, as [`strict::some`], each item's conditions included.
fn some_item_conditions<'de, D>(
    deserializer: D,
) -> Result<Option<IndexMap<ItemKey, ItemConditions>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    strict::some_map(
        deserializer,
        "items",
        "write `{}` for an item with no condition",
    )
}

/// The conditions of one item in `options.items` of a choice. Each is evaluated when the line is
/// reached, and must give `true` or `false`, as a line's `if`.
#[derive(Debug, Default, PartialEq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemConditions {
    /// Whether the item is shown: always, if not written. The other condition and the text of an
    /// item that is not shown are not evaluated.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub r#if: Option<JsExpression>,
    /// Whether the item, if shown, can be selected: always, if not written.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<JsExpression>,
}

impl ItemConditions {
    /// Whether neither condition is written, so that the item can always be selected.
    pub fn is_empty(&self) -> bool {
        self.r#if.is_none() && self.enabled.is_none()
    }
}

/// How long a choice waits before its default is picked, written as seconds. Zero is allowed
/// and times out at once.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Timeout(#[serde(with = "duration_as_f64")] pub Duration);

impl Timeout {
    pub const fn as_duration(self) -> Duration {
        self.0
    }
}

impl From<Timeout> for Duration {
    fn from(timeout: Timeout) -> Self {
        timeout.0
    }
}

impl From<Duration> for Timeout {
    fn from(duration: Duration) -> Self {
        Timeout(duration)
    }
}

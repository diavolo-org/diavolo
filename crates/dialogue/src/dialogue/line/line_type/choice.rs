mod choice_items;
mod choice_key;
mod choice_texts;
mod duration_as_f64;

use super::Message;
use crate::dialogue::de::strict;
pub use choice_items::ChoiceItems;
pub use choice_key::{ChoiceKey, ParseChoiceKeyError};
pub use choice_texts::{ChoiceTexts, EmptyChoiceTextsError};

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
///     default: buy
///     timeout: 3.5
/// ```
///
/// Its items may also be a JavaScript expression that gives them when the line is reached
/// (see [`ChoiceItems`]).
///
/// It is read and written by [`Line`](crate::Line), which picks the line type by its
/// `choice` key: its parts are the values of two keys of the line, so it is neither read nor
/// written on its own.
#[derive(Debug, PartialEq, Clone)]
pub struct Choice {
    /// The choices, written under `choice`.
    pub items: ChoiceItems,
    /// The `options` of the line, `None` when it was not written.
    pub options: Option<ChoiceOptions>,
}

impl Choice {
    /// The message shown with the choices, from `options.message`.
    pub fn message(&self) -> Option<&Message> {
        self.options.as_ref().and_then(|opts| opts.message.as_ref())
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
    /// The key picked when `timeout` expires; without it, the first choice is picked. It has no
    /// effect without a `timeout`. It must be one of the choice keys: checked by validation, or
    /// when the line is reached for items from an expression.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub default: Option<ChoiceKey>,
    /// How long the player has to pick. It counts from when `message` has been shown in full,
    /// or from when the line is reached if there is no message. Without it the choice waits.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub timeout: Option<Timeout>,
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

mod choice_texts;
mod duration_as_f64;
mod item_call;

use super::super::JsExpression;
use super::{Call, CallArgs, CallTarget, ItemKey, Items, Message};
use crate::dialogue::de::strict;
pub use choice_texts::{ChoiceTexts, EmptyChoiceTextsError};
pub use item_call::ItemCall;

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
/// An item may call a node (see [`Choice::call`]), over which the choice stays: it can be picked
/// from again once the node ends.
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

    /// What is written for the item `key` under `options.items`, if anything.
    pub fn item_options(&self, key: &ItemKey) -> Option<&ItemOptions> {
        self.options.as_ref()?.items.as_ref()?.get(key)
    }

    /// The call the item `key` makes when it is selected: its own, or else that of `options`.
    /// `None` if it makes none, and the dialogue goes on to the next line.
    ///
    /// An item from an expression may still say that it makes none, once it is evaluated.
    pub fn call(&self, key: &ItemKey) -> Option<&Call> {
        match self.item_options(key).and_then(|item| item.call.as_ref()) {
            Some(ItemCall::Call(call)) => Some(call),
            Some(ItemCall::GoOn) => None,
            None => self.options.as_ref()?.call.as_ref(),
        }
    }

    /// Every call written: that of `options`, then those of its items.
    pub fn calls(&self) -> impl Iterator<Item = &Call> {
        let options = self.options.as_ref();
        let items = options.and_then(|o| o.items.as_ref());
        let own = items.into_iter().flat_map(|items| items.values());
        let own = own.filter_map(|item| match &item.call {
            Some(ItemCall::Call(call)) => Some(call),
            Some(ItemCall::GoOn) | None => None,
        });
        options.and_then(|o| o.call.as_ref()).into_iter().chain(own)
    }
}

/// The `options` of a choice line. Unknown keys are rejected, as the schema does.
#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(try_from = "WrittenChoiceOptions", into = "WrittenChoiceOptions")]
pub struct ChoiceOptions {
    /// A message shown before the choices, which become available once it has been shown in
    /// full. Its text is written under `texts`, not `message`.
    pub message: Option<Message>,
    /// When some items are shown and can be selected, and what they call, by key. Each key must
    /// be one of the item keys, checked by validation. It cannot be written for items from an
    /// expression, which leaves out the items not to show and gives the others their own
    /// `enabled` and `call`.
    pub items: Option<IndexMap<ItemKey, ItemOptions>>,
    /// The node every item calls when it is selected, but for those that say otherwise. Written
    /// as `call` and `args`, as on a `call` line. The args are evaluated once the item is
    /// selected, so that `self.selected` is its key.
    pub call: Option<Call>,
    /// The key picked when `timeout` expires; without it, the first choice that can be selected
    /// is picked. It has no effect without a `timeout`. It must be one of the item keys, and one
    /// that can always be selected, so without conditions in `items`: checked by validation, or
    /// when the line is reached for items from an expression.
    pub default: Option<ItemKey>,
    /// How long the player has to pick. It counts from when `message` has been shown in full,
    /// or from when the line is reached if there is no message. Without it the choice waits. A
    /// choice with calls cannot have it, checked by validation: it would start again each time
    /// the player comes back.
    pub timeout: Option<Timeout>,
}

/// [`ChoiceOptions`] as written: a call is two keys.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WrittenChoiceOptions {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    message: Option<Message>,
    #[serde(
        default,
        deserialize_with = "some_item_options",
        skip_serializing_if = "Option::is_none"
    )]
    items: Option<IndexMap<ItemKey, ItemOptions>>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    call: Option<CallTarget>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    args: Option<CallArgs>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    default: Option<ItemKey>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    timeout: Option<Timeout>,
}

impl TryFrom<WrittenChoiceOptions> for ChoiceOptions {
    type Error = ArgsWithoutCallError;

    fn try_from(written: WrittenChoiceOptions) -> Result<Self, Self::Error> {
        let call = match (written.call, written.args) {
            (Some(target), args) => Some(Call {
                target,
                args: args.unwrap_or_default(),
            }),
            (None, Some(_)) => return Err(ArgsWithoutCallError),
            (None, None) => None,
        };
        Ok(Self {
            message: written.message,
            items: written.items,
            call,
            default: written.default,
            timeout: written.timeout,
        })
    }
}

impl From<ChoiceOptions> for WrittenChoiceOptions {
    fn from(options: ChoiceOptions) -> Self {
        let (call, args) = options.call.map(written_call).unzip();
        Self {
            message: options.message,
            items: options.items,
            call,
            args: args.flatten(),
            default: options.default,
            timeout: options.timeout,
        }
    }
}

/// The values of the keys `call` and `args`, the latter not written if there are none.
fn written_call(call: Call) -> (CallTarget, Option<CallArgs>) {
    (call.target, Some(call.args).filter(|args| !args.is_empty()))
}

/// `args` in the options of a choice or of one of its items, with no node to give them to.
#[derive(Debug, thiserror::Error)]
#[error("'args' can only be used with a 'call' beside it, of the node they are for")]
struct ArgsWithoutCallError;

/// `options.items`, as [`strict::some`], each item's options included.
fn some_item_options<'de, D>(
    deserializer: D,
) -> Result<Option<IndexMap<ItemKey, ItemOptions>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    strict::some_map(
        deserializer,
        "items",
        "write `{}` for an item with no condition",
    )
}

/// The options of one item in `options.items` of a choice. Each condition is evaluated when the
/// line is reached, and must give `true` or `false`, as a line's `if`.
#[derive(Debug, Default, PartialEq, Clone, Serialize, Deserialize)]
#[serde(try_from = "WrittenItemOptions", into = "WrittenItemOptions")]
pub struct ItemOptions {
    /// Whether the item is shown: always, if not written. The other condition and the text of an
    /// item that is not shown are not evaluated.
    pub r#if: Option<JsExpression>,
    /// Whether the item, if shown, can be selected: always, if not written.
    pub enabled: Option<JsExpression>,
    /// What selecting the item does, if not what the choice's own `call` says.
    pub call: Option<ItemCall>,
}

impl ItemOptions {
    /// Whether a condition is written, so that the item may not be there to be selected.
    pub fn has_conditions(&self) -> bool {
        self.r#if.is_some() || self.enabled.is_some()
    }
}

/// [`ItemOptions`] as written: a call is two keys.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenItemOptions {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    r#if: Option<JsExpression>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    enabled: Option<JsExpression>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    call: Option<item_call::WrittenItemCall>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    args: Option<CallArgs>,
}

impl TryFrom<WrittenItemOptions> for ItemOptions {
    type Error = ArgsWithoutCallError;

    fn try_from(written: WrittenItemOptions) -> Result<Self, Self::Error> {
        use item_call::WrittenItemCall;
        let call = match (written.call, written.args) {
            (Some(WrittenItemCall::Target(target)), args) => Some(ItemCall::Call(Call {
                target,
                args: args.unwrap_or_default(),
            })),
            (_, Some(_)) => return Err(ArgsWithoutCallError),
            (Some(WrittenItemCall::GoOn), None) => Some(ItemCall::GoOn),
            (None, None) => None,
        };
        Ok(Self {
            r#if: written.r#if,
            enabled: written.enabled,
            call,
        })
    }
}

impl From<ItemOptions> for WrittenItemOptions {
    fn from(options: ItemOptions) -> Self {
        use item_call::WrittenItemCall;
        let (call, args) = match options.call {
            Some(ItemCall::Call(call)) => {
                let (target, args) = written_call(call);
                (Some(WrittenItemCall::Target(target)), args)
            }
            Some(ItemCall::GoOn) => (Some(WrittenItemCall::GoOn), None),
            None => (None, None),
        };
        Self {
            r#if: options.r#if,
            enabled: options.enabled,
            call,
            args,
        }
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

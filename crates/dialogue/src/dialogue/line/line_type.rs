mod call;
mod choice;
mod compute;
mod confirm;
mod event_call;
mod exit;
mod goto;
mod input;
mod item_key;
mod items;
mod message;
mod r#return;
mod selection;
mod set;
mod wait;

pub use call::{Call, CallArgs, CallTarget, DuplicateCallArgError};
pub use choice::{
    Choice, ChoiceOptions, ChoiceTexts, EmptyChoiceTextsError, ItemCall, ItemOptions, Timeout,
};
pub use compute::Compute;
pub(in crate::dialogue::line) use confirm::ConfirmLineOptions;
pub use confirm::{Confirm, ConfirmOptions, ConfirmResponse};
pub use event_call::EventCall;
pub use exit::{Exit, ExitValue};
pub use goto::{Goto, GotoTarget, GotoValue, ParseGotoTargetError};
pub(in crate::dialogue::line) use input::InputLineOptions;
pub use input::{
    Input, InputOptions, InputOptionsError, Keyboard, Normalization, ParsePatternError, Pattern,
};
pub use item_key::{ItemKey, ParseItemKeyError};
pub use items::Items;
pub use message::{
    FontProperties, Listeners, Message, MessageData, MessageKind, MessageOptions, Owner,
    TypingSpeedFactor,
};
pub use r#return::Return;
pub use selection::{
    ItemQuantity, MAX_QUANTITY, QuantityBound, QuantityBounds, QuantityOptions, QuantityRange,
    Selection, SelectionInitial, SelectionOptions, SelectionOptionsError, TotalQuantity,
};
pub use set::{Set, SetError};

pub use wait::{Wait, WaitTooShortError};

use std::fmt;

/// What a line does. It is read and written by [`Line`](super::Line), which picks the variant
/// by its key (see [`LineKind::key`]) and writes that key itself: a variant's struct reads and
/// writes only the value of the key, if it can be read or written on its own at all.
#[derive(Debug, PartialEq, Clone)]
pub enum LineType {
    Message(Message),
    Confirm(Confirm),
    Choice(Box<Choice>),
    /// Boxed, as a selection's options are much larger than any other line's.
    Selection(Box<Selection>),
    /// Boxed, as a selection is.
    Input(Box<Input>),
    /// Changes params.
    Set(Set),
    /// Keeps the value of an expression, as the line's `value`.
    Compute(Compute),
    Goto(Goto),
    Call(Call),
    /// Sends an event to the host and goes on.
    Emit(EventCall),
    /// Sends an event to the host and waits until it completes it.
    Await(EventCall),
    /// Goes on by itself after some time.
    Wait(Wait),
    Return(Return),
    Exit(Exit),
}

impl LineType {
    pub const fn kind(&self) -> LineKind {
        match self {
            LineType::Message(_) => LineKind::Message,
            LineType::Confirm(_) => LineKind::Confirm,
            LineType::Choice(_) => LineKind::Choice,
            LineType::Selection(_) => LineKind::Selection,
            LineType::Input(_) => LineKind::Input,
            LineType::Set(_) => LineKind::Set,
            LineType::Compute(_) => LineKind::Compute,
            LineType::Goto(_) => LineKind::Goto,
            LineType::Call(_) => LineKind::Call,
            LineType::Emit(_) => LineKind::Emit,
            LineType::Await(_) => LineKind::Await,
            LineType::Wait(_) => LineKind::Wait,
            LineType::Return(_) => LineKind::Return,
            LineType::Exit(_) => LineKind::Exit,
        }
    }

    /// The message the line shows: a `message`'s, a `confirm`'s, an `input`'s, or a `choice`'s or a
    /// `selection`'s `options.message`. `None` for a choice or a selection without one and for
    /// the other kinds.
    pub fn message(&self) -> Option<&Message> {
        match self {
            LineType::Message(message) => Some(message),
            LineType::Confirm(confirm) => Some(&confirm.message),
            LineType::Choice(choice) => choice.message(),
            LineType::Selection(selection) => selection.message(),
            LineType::Input(input) => Some(&input.message),
            _ => None,
        }
    }
}

/// The kind of a [`LineType`], without its value: the one place that says which key a kind is
/// written with and which other keys it may have beside it.
///
/// A new line type needs a variant here, in [`LineKind::ALL`] and in [`LineType`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineKind {
    Message,
    Confirm,
    Choice,
    Selection,
    Input,
    Set,
    Compute,
    Goto,
    Call,
    Emit,
    Await,
    Wait,
    Return,
    Exit,
}

impl LineKind {
    /// Every kind, in the order error messages list them.
    pub const ALL: [LineKind; 14] = [
        LineKind::Message,
        LineKind::Confirm,
        LineKind::Choice,
        LineKind::Selection,
        LineKind::Input,
        LineKind::Set,
        LineKind::Compute,
        LineKind::Goto,
        LineKind::Call,
        LineKind::Emit,
        LineKind::Await,
        LineKind::Wait,
        LineKind::Return,
        LineKind::Exit,
    ];

    /// The key a line of this kind is written with, such as `message`.
    pub const fn key(self) -> &'static str {
        match self {
            LineKind::Message => "message",
            LineKind::Confirm => "confirm",
            LineKind::Choice => "choice",
            LineKind::Selection => "selection",
            LineKind::Input => "input",
            LineKind::Set => "set",
            LineKind::Compute => "compute",
            LineKind::Goto => "goto",
            LineKind::Call => "call",
            LineKind::Emit => "emit",
            LineKind::Await => "await",
            LineKind::Wait => "wait",
            LineKind::Return => "return",
            LineKind::Exit => "exit",
        }
    }

    /// The kind written with `key`, or `None` if `key` names no kind.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// Whether a line of this kind may have an `owner` key.
    pub const fn allows_owner(self) -> bool {
        matches!(
            self,
            LineKind::Message | LineKind::Confirm | LineKind::Input
        )
    }

    /// Whether a line of this kind may have an `args` key.
    pub const fn allows_args(self) -> bool {
        matches!(self, LineKind::Call | LineKind::Emit | LineKind::Await)
    }

    /// Whether a line of this kind may have an `options` key.
    pub const fn allows_options(self) -> bool {
        matches!(
            self,
            LineKind::Message
                | LineKind::Confirm
                | LineKind::Choice
                | LineKind::Selection
                | LineKind::Input
        )
    }
}

impl fmt::Display for LineKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn keys_are_distinct_and_read_back() {
        let keys: HashSet<_> = LineKind::ALL.iter().map(|kind| kind.key()).collect();
        assert_eq!(keys.len(), LineKind::ALL.len());
        for kind in LineKind::ALL {
            assert_eq!(LineKind::from_key(kind.key()), Some(kind));
        }
        assert_eq!(LineKind::from_key("owner"), None);
    }
}

use super::message::MessageView;
use crate::input_rules::{InputRefusal, InputRules};

use dialogue::Keyboard;

/// An input line as shown: its message, and what a host needs for the field in which the
/// player types the answer. The host keeps the text typed, and submits the whole
/// ([`Action::Submit`](crate::Action::Submit)). Texts are in the dialogue's language.
#[derive(Debug, PartialEq, Clone)]
pub struct InputView {
    pub(super) initial: String,
    pub(super) hint: Option<String>,
    pub(super) suggestions: Vec<String>,
    pub(super) keyboard: Keyboard,
    pub(super) rules: InputRules,
    pub(super) refusal: Option<InputRefusal>,
    pub(super) message_view: MessageView,
}

impl InputView {
    /// What the field starts with. Empty when the line does not say.
    pub fn initial(&self) -> &str {
        &self.initial
    }

    /// What is expected, to show by the field: always, or once an answer is refused.
    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }

    /// Answers the host may offer. One picked is submitted as if typed.
    pub fn suggestions(&self) -> &[String] {
        &self.suggestions
    }

    /// The on-screen keyboard to offer.
    pub fn keyboard(&self) -> Keyboard {
        self.keyboard
    }

    /// The least number of characters taken, as the player sees them (grapheme clusters). 0
    /// when the question may be left unanswered.
    pub fn min_length(&self) -> usize {
        self.rules.min_length
    }

    /// The most characters taken, counted as for [`InputView::min_length`]. A limit of the
    /// host's own field often counts in another unit, so use [`InputView::check`] rather than
    /// hand this on.
    pub fn max_length(&self) -> Option<usize> {
        self.rules.max_length
    }

    /// Why the answer last submitted was refused. `None` before the first.
    pub fn refusal(&self) -> Option<InputRefusal> {
        self.refusal
    }

    /// Checks `text` as submitting it would, but for the line's `valid`, e.g. to disable a
    /// button while the player types. Returns the answer it would give. Runs no script and
    /// changes nothing.
    ///
    /// Do not stop the player from typing what fails: the unfinished text of an input method
    /// often does.
    pub fn check(&self, text: &str) -> Result<String, InputRefusal> {
        self.rules.check(text)
    }

    pub fn message_view(&self) -> &MessageView {
        &self.message_view
    }

    /// Whether the field can be shown, and an answer submitted: the message has completed.
    pub fn is_available(&self) -> bool {
        self.message_view.is_completed()
    }
}

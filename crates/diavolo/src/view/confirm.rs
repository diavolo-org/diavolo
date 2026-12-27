use super::message::MessageView;
use crate::marked_text::MarkedText;

/// A confirm line as shown: its message, the texts of its two responses, and the answer.
#[derive(Debug, PartialEq, Clone)]
pub struct ConfirmView {
    /// The answer: `true` for yes, `false` for no. `None` until the confirm is answered.
    response: Option<bool>,
    responses: Option<ConfirmResponses>,
    message_view: MessageView,
}

/// The texts of a confirm's two responses (`responses`), in the dialogue's language.
#[derive(Debug, PartialEq, Clone)]
pub struct ConfirmResponses {
    yes: MarkedText,
    no: MarkedText,
}

impl ConfirmResponses {
    pub(crate) fn new(yes: MarkedText, no: MarkedText) -> Self {
        Self { yes, no }
    }

    /// The text of the response that approves.
    pub fn yes(&self) -> &str {
        self.yes.text()
    }

    /// [`ConfirmResponses::yes`] with what its tags say about its parts.
    pub fn yes_marked_text(&self) -> &MarkedText {
        &self.yes
    }

    /// The text of the response that declines.
    pub fn no(&self) -> &str {
        self.no.text()
    }

    /// [`ConfirmResponses::no`] with what its tags say about its parts.
    pub fn no_marked_text(&self) -> &MarkedText {
        &self.no
    }
}

impl ConfirmView {
    pub(crate) fn new(
        response: Option<bool>,
        responses: Option<ConfirmResponses>,
        message_view: MessageView,
    ) -> Self {
        Self {
            response,
            responses,
            message_view,
        }
    }

    /// The texts of the responses, or `None` when the confirm does not write them: the host
    /// then shows its own, such as "Yes" and "No".
    pub fn responses(&self) -> Option<&ConfirmResponses> {
        self.responses.as_ref()
    }

    pub fn message_view(&self) -> &MessageView {
        &self.message_view
    }

    /// Whether the responses can be shown: the message has completed.
    pub fn is_available(&self) -> bool {
        self.message_view.is_completed()
    }

    /// Whether the confirm can be answered now: the message has completed and it has not
    /// been answered yet.
    pub fn can_answer(&self) -> bool {
        self.is_available() && !self.is_answered()
    }

    /// Whether the confirm has been answered, yes or no.
    pub fn is_answered(&self) -> bool {
        self.response.is_some()
    }

    /// The answer: `true` for yes, `false` for no. `None` until the confirm is answered.
    pub fn response(&self) -> Option<bool> {
        self.response
    }
}

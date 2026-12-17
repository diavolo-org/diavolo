use super::message::MessageView;

use std::borrow::Cow;

/// A confirm line as shown: its message, the texts of its two responses, and the answer.
#[derive(Debug, PartialEq, Clone)]
pub struct ConfirmView<'a> {
    /// The answer: `true` for yes, `false` for no. `None` until the confirm is answered.
    response: Option<bool>,
    responses: Option<ConfirmResponses<'a>>,
    message_view: MessageView<'a>,
}

/// The texts of a confirm's two responses (`responses`), in the dialogue's language.
#[derive(Debug, PartialEq, Clone)]
pub struct ConfirmResponses<'a> {
    yes: Cow<'a, str>,
    no: Cow<'a, str>,
}

impl<'a> ConfirmResponses<'a> {
    pub(crate) fn new(yes: Cow<'a, str>, no: Cow<'a, str>) -> Self {
        Self { yes, no }
    }

    /// The text of the response that approves.
    pub fn yes(&self) -> &str {
        &self.yes
    }

    /// The text of the response that declines.
    pub fn no(&self) -> &str {
        &self.no
    }

    fn into_owned(self) -> ConfirmResponses<'static> {
        ConfirmResponses {
            yes: Cow::Owned(self.yes.into_owned()),
            no: Cow::Owned(self.no.into_owned()),
        }
    }
}

impl<'a> ConfirmView<'a> {
    pub(crate) fn new(
        response: Option<bool>,
        responses: Option<ConfirmResponses<'a>>,
        message_view: MessageView<'a>,
    ) -> Self {
        Self {
            response,
            responses,
            message_view,
        }
    }

    pub fn into_owned(self) -> ConfirmView<'static> {
        ConfirmView {
            response: self.response,
            responses: self.responses.map(ConfirmResponses::into_owned),
            message_view: self.message_view.into_owned(),
        }
    }
}

impl ConfirmView<'_> {
    /// The texts of the responses, or `None` when the confirm does not write them: the host
    /// then shows its own, such as "Yes" and "No".
    pub fn responses(&self) -> Option<&ConfirmResponses<'_>> {
        self.responses.as_ref()
    }

    pub fn message_view(&self) -> &MessageView<'_> {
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

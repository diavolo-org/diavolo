use crate::boa_ctx::EvaluatedTexts;
use crate::dialogue_ctx::ViewActor;

use crate::clock::Timestamp;
use dialogue::MessageKind;
use std::borrow::Cow;

#[derive(Debug, PartialEq, Clone)]
pub struct MessageView<'a> {
    /// The speaker, `None` when no actor speaks the message (narration or a system message).
    actor: Option<ViewActor>,
    kind: MessageKind,
    text: Cow<'a, str>,
    texts: Cow<'a, EvaluatedTexts>,
    lifecycle: MessageLifecycle,
}

impl<'a> MessageView<'a> {
    pub(crate) fn new(
        actor: Option<ViewActor>,
        kind: MessageKind,
        text: &'a str,
        texts: &'a EvaluatedTexts,
        lifecycle: MessageLifecycle,
    ) -> Self {
        Self {
            actor,
            kind,
            text: Cow::Borrowed(text),
            texts: Cow::Borrowed(texts),
            lifecycle,
        }
    }

    pub fn into_owned(self) -> MessageView<'static> {
        MessageView {
            actor: self.actor,
            kind: self.kind,
            text: Cow::Owned(self.text.into_owned()),
            texts: Cow::Owned(self.texts.into_owned()),
            lifecycle: self.lifecycle,
        }
    }

    /// The speaker: its actor ID and its name in the engine's language. `None` when no actor
    /// speaks the message (narration or a system message).
    pub fn actor(&self) -> Option<&ViewActor> {
        self.actor.as_ref()
    }

    /// What kind of message it is (`options.kind`).
    pub fn kind(&self) -> MessageKind {
        self.kind
    }

    pub fn visible_str(&self) -> &str {
        match self.lifecycle {
            MessageLifecycle::Typing(visible_chars_count) => {
                let text = &self.text;
                text.char_indices()
                    .nth(visible_chars_count)
                    .map(|(idx, _)| &text[..idx])
                    .expect(
                        "visible chars count should be less than or equal to the total chars count",
                    )
            }
            MessageLifecycle::Completed(_) => &self.text,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn lifecycle(&self) -> &MessageLifecycle {
        &self.lifecycle
    }

    pub fn is_completed(&self) -> bool {
        matches!(self.lifecycle, MessageLifecycle::Completed(_))
    }

    pub fn completed_at(&self) -> Option<Timestamp> {
        match self.lifecycle {
            MessageLifecycle::Completed(completed_at) => Some(completed_at),
            _ => None,
        }
    }
}

/// How far a message has gone.
#[derive(Debug, PartialEq, Clone)]
pub enum MessageLifecycle {
    /// Typing its text, of which this many characters are shown so far.
    Typing(usize),
    /// Shown in full since this time: typed out then, or skipped.
    Completed(Timestamp),
}

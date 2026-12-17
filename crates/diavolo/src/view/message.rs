use crate::clock::Timestamp;
use crate::dialogue_ctx::ViewActor;
use dialogue::MessageKind;

/// A message as shown: who speaks it, its text in the dialogue's language, and how far it has
/// typed. A message line's, a confirm's, or a choice's or a selection's `options.message`.
#[derive(Debug, PartialEq, Clone)]
pub struct MessageView {
    /// The speaker, `None` when no actor speaks the message (narration or a system message).
    actor: Option<ViewActor>,
    kind: MessageKind,
    text: String,
    lifecycle: MessageLifecycle,
}

/// How far a message has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageLifecycle {
    /// Typing its text, of which this many characters (`char`s) are shown so far: fewer than
    /// the whole text has.
    Typing { visible_chars: usize },
    /// Shown in full since this time: when it typed out or was skipped, however long after
    /// that the view was updated.
    Completed(Timestamp),
}

impl MessageView {
    pub(crate) fn new(
        actor: Option<ViewActor>,
        kind: MessageKind,
        text: String,
        lifecycle: MessageLifecycle,
    ) -> Self {
        Self {
            actor,
            kind,
            text,
            lifecycle,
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

    /// The part of the text shown so far: the whole of it once the message has completed.
    pub fn visible_str(&self) -> &str {
        match self.lifecycle {
            MessageLifecycle::Typing { visible_chars } => self
                .text
                .char_indices()
                .nth(visible_chars)
                .map_or(&self.text, |(index, _)| &self.text[..index]),
            MessageLifecycle::Completed(_) => &self.text,
        }
    }

    /// How many characters (`char`s) of the text are shown so far.
    pub fn visible_chars(&self) -> usize {
        match self.lifecycle {
            MessageLifecycle::Typing { visible_chars } => visible_chars,
            MessageLifecycle::Completed(_) => self.text.chars().count(),
        }
    }

    /// The whole text, however much of it is shown so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn lifecycle(&self) -> MessageLifecycle {
        self.lifecycle
    }

    /// Whether the whole text is shown: it typed out or was skipped.
    pub fn is_completed(&self) -> bool {
        matches!(self.lifecycle, MessageLifecycle::Completed(_))
    }

    /// When the whole text was first shown, in the dialogue's time: when it typed out or was
    /// skipped, not when the view was updated. `None` while it is typing.
    pub fn completed_at(&self) -> Option<Timestamp> {
        match self.lifecycle {
            MessageLifecycle::Completed(completed_at) => Some(completed_at),
            MessageLifecycle::Typing { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(text: &str, lifecycle: MessageLifecycle) -> MessageView {
        MessageView::new(None, MessageKind::default(), text.to_owned(), lifecycle)
    }

    #[test]
    fn visible_str_counts_chars_not_bytes() {
        let message = view("あいう", MessageLifecycle::Typing { visible_chars: 2 });
        assert_eq!(message.visible_str(), "あい");
        assert_eq!(message.visible_chars(), 2);
    }

    #[test]
    fn visible_str_is_the_whole_text_past_its_end() {
        let message = view("abc", MessageLifecycle::Typing { visible_chars: 3 });
        assert_eq!(message.visible_str(), "abc");
        let message = view("abc", MessageLifecycle::Completed(Timestamp::default()));
        assert_eq!(message.visible_str(), "abc");
        assert_eq!(message.visible_chars(), 3);
    }
}

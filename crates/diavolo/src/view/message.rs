use crate::clock::Timestamp;
use crate::dialogue_ctx::ViewActor;
use crate::engine::config::TypingConfig;
use crate::marked_text::{MarkedText, Pause};
use crate::visit::ShownMessage;
use dialogue::{FaceTag, MessageData, MessageKind, TypingSpeedFactor};
use language_tags::LanguageTag;

use std::time::Duration;

/// A message as shown: who speaks it, its text in the dialogue's language, and how far it has
/// typed. A message line's, a confirm's, or a choice's or a selection's `options.message`.
#[derive(Debug, PartialEq, Clone)]
pub struct MessageView {
    /// The speaker, `None` when no actor speaks the message (narration or a system message).
    actor: Option<ViewActor>,
    kind: MessageKind,
    face_tag: Option<FaceTag>,
    text: MarkedText,
    data: Option<MessageData>,
    lifecycle: MessageLifecycle,
}

/// How far a message has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageLifecycle {
    /// Typing its text, of which this many characters (`char`s) are shown so far: fewer than
    /// the whole text has, unless it ends with a pause.
    Typing { visible_chars: usize },
    /// Shown in full since this time: when it typed out or was skipped, however long after
    /// that the view was updated.
    Completed(Timestamp),
}

impl MessageLifecycle {
    /// How far the message of `shown`, shown in `language` on a line whose `speed`
    /// option is `line_speed`, has gone at `now`, with fast forward held since `fast_forward`
    /// if it is: the characters typed so far, or when it completed, by a skip or by typing its
    /// whole text out.
    ///
    /// When it typed out is worked out from the typing speed, not stamped when it is first
    /// seen, so it does not depend on how often the host updates the view.
    pub(crate) fn at(
        shown: &ShownMessage,
        typing: &TypingConfig,
        language: &LanguageTag,
        line_speed: TypingSpeedFactor,
        now: Timestamp,
        fast_forward: Option<Timestamp>,
    ) -> Self {
        if let Some(completed_at) = shown.completed_at() {
            return Self::Completed(completed_at);
        }

        let (text, metrics) = shown.text(language);
        let shown_at = shown.shown_at();
        let factor = typing.fast_forward_factor();
        let start_delay = if shown.initial_fast_forward {
            Duration::ZERO
        } else {
            typing.start_delay()
        };
        let chars_per_second = typing.chars_per_second(metrics, language, *line_speed);

        let mut total_fast_forward = shown.total_fast_forward;
        if let Some(start) = fast_forward {
            total_fast_forward += now.since(start);
        }

        // Fast-forwarded time counts `fast_forward_factor` times: once as elapsed time, and
        // `fast_forward_factor - 1` more times here.
        let effective_elapsed = (now.since(shown_at) + total_fast_forward.mul_f32(factor - 1.0))
            .saturating_sub(start_delay);
        let typed = typed_chars(effective_elapsed, chars_per_second, text.pauses());

        if let Typed::Pausing(visible_chars) = typed {
            return Self::Typing { visible_chars };
        }
        if let Typed::Going(visible_chars) = typed
            && visible_chars < metrics.chars
        {
            return Self::Typing { visible_chars };
        }
        if metrics.chars == 0 && text.pauses().is_empty() {
            return Self::Completed(shown_at);
        }

        // The typing time the whole text takes, counted like `effective_elapsed` before the
        // start delay is taken off.
        let paused: f64 = (text.pauses().iter())
            .map(|pause| pause.duration.as_secs_f64())
            .sum();
        let needed =
            start_delay.as_secs_f64() + metrics.chars as f64 / chars_per_second as f64 + paused;
        let factor = factor as f64;
        // Fast forward committed to the message has been taken into account by now: it is only
        // committed after the message has been completed if it typed out (see
        // `Runner::settle_message`), so the message typed out after it was.
        let committed = shown.total_fast_forward.as_secs_f64() * (factor - 1.0);
        let typed_at = |since_visit: f64| {
            Duration::try_from_secs_f64(since_visit.max(0.0))
                .map_or(now, |since_shown| shown_at.after(since_shown))
        };
        let completed_at = match fast_forward.map(|start| start.since(shown_at).as_secs_f64()) {
            // Typed out in fast forward: from its start, the typing goes `factor` times as fast.
            Some(start) if start + committed < needed => {
                typed_at(start + (needed - start - committed) / factor)
            }
            _ => typed_at(needed - committed),
        };

        Self::Completed(completed_at.clamp(shown_at, now))
    }
}

/// How many characters are typed, and whether the typing goes on or is in a pause.
#[derive(Debug, PartialEq)]
enum Typed {
    /// This many, or all of the text if it has fewer.
    Going(usize),
    Pausing(usize),
}

/// What is typed after `elapsed` of typing at `chars_per_second`, with `pauses` in between.
fn typed_chars(elapsed: Duration, chars_per_second: f32, pauses: &[Pause]) -> Typed {
    let chars_in = |time: Duration| time.mul_f32(chars_per_second).as_secs() as usize;
    // The time typed, without the pauses passed, and the characters before the last of them.
    let mut typing = elapsed;
    let mut passed = 0;
    for pause in pauses {
        let chars = chars_in(typing).max(passed);
        if chars < pause.after_chars {
            return Typed::Going(chars);
        }
        let reached = pause.after_chars as f64 / f64::from(chars_per_second);
        if typing.as_secs_f64() - reached < pause.duration.as_secs_f64() {
            return Typed::Pausing(pause.after_chars);
        }
        // Not below 0 even if the comparison was rounded.
        typing = typing.saturating_sub(pause.duration);
        passed = pause.after_chars;
    }
    Typed::Going(chars_in(typing).max(passed))
}

impl MessageView {
    pub(crate) fn new(
        actor: Option<ViewActor>,
        kind: MessageKind,
        face_tag: Option<FaceTag>,
        text: MarkedText,
        data: Option<MessageData>,
        lifecycle: MessageLifecycle,
    ) -> Self {
        Self {
            actor,
            kind,
            face_tag,
            text,
            data,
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

    /// The speaker's facial expression (`options.face_tag`), `None` when not written.
    pub fn face_tag(&self) -> Option<FaceTag> {
        self.face_tag
    }

    /// The part of the text shown so far: the whole of it once the message has completed.
    pub fn visible_str(&self) -> &str {
        match self.lifecycle {
            MessageLifecycle::Typing { visible_chars } => self
                .text()
                .char_indices()
                .nth(visible_chars)
                .map_or(self.text(), |(index, _)| &self.text()[..index]),
            MessageLifecycle::Completed(_) => self.text(),
        }
    }

    /// How many characters (`char`s) of the text are shown so far.
    pub fn visible_chars(&self) -> usize {
        match self.lifecycle {
            MessageLifecycle::Typing { visible_chars } => visible_chars,
            MessageLifecycle::Completed(_) => self.text().chars().count(),
        }
    }

    /// The whole text, however much of it is shown so far.
    pub fn text(&self) -> &str {
        self.text.text()
    }

    /// The whole text with what its tags say about its parts, such as those to emphasize. A part
    /// is shown so far up to the end of [`MessageView::visible_str`].
    pub fn marked_text(&self) -> &MarkedText {
        &self.text
    }

    /// The host's own data about the message (`options.data`), as written in the dialogue, e.g.
    /// the voice to play. `None` when it is not written.
    pub fn data(&self) -> Option<&MessageData> {
        self.data.as_ref()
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
        MessageView::new(
            None,
            MessageKind::default(),
            None,
            text.into(),
            None,
            lifecycle,
        )
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "wide characters")]
    fn visible_str_counts_chars_not_bytes() {
        let message = view("あいう", MessageLifecycle::Typing { visible_chars: 2 });
        assert_eq!(message.visible_str(), "あい");
        assert_eq!(message.visible_chars(), 2);
    }

    #[test]
    fn typing_stops_at_each_pause() {
        let pause = |after_chars, millis| Pause {
            after_chars,
            duration: Duration::from_millis(millis),
        };
        // "ab<1s><0.5s>c<1s>", at 10 characters a second.
        let pauses = [pause(2, 1000), pause(2, 500), pause(3, 1000)];
        for (millis, expected) in [
            (0, Typed::Going(0)),
            (150, Typed::Going(1)),
            (250, Typed::Pausing(2)),
            (1150, Typed::Pausing(2)),
            (1650, Typed::Pausing(2)),
            (1750, Typed::Going(2)),
            (1850, Typed::Pausing(3)),
            (2750, Typed::Pausing(3)),
            (2850, Typed::Going(3)),
        ] {
            let typed = typed_chars(Duration::from_millis(millis), 10.0, &pauses);
            assert_eq!(typed, expected, "{millis}");
        }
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

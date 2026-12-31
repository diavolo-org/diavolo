use super::impl_visit;

use crate::boa_ctx::EvaluatedTexts;
use crate::clock::Timestamp;
use crate::engine::config::TextMetrics;
use crate::marked_text::MarkedText;
use crate::saved::{Broken, SavedMessage, SavedProgress, SavedText, SavedTexts, Times};
use dialogue::LangMap;
use language_tags::LanguageTag;

use std::{ops::AddAssign, time::Duration};

// A message line is visited when its message is shown, so the message keeps the visit time.
impl_visit!(MessageVisit, Message, visited_at = |s| s.message.shown_at());

/// A visit to a `message` line: the message it shows.
#[derive(Debug)]
pub(crate) struct MessageVisit {
    message: ShownMessage,
}

impl MessageVisit {
    pub(crate) fn new(initial_fast_forward: bool, texts: EvaluatedTexts, now: Timestamp) -> Self {
        Self {
            message: ShownMessage::new(initial_fast_forward, texts, now),
        }
    }

    pub(crate) fn message(&self) -> &ShownMessage {
        &self.message
    }

    pub(crate) fn message_mut(&mut self) -> &mut ShownMessage {
        &mut self.message
    }

    pub(crate) fn save(&self) -> SavedMessage {
        self.message.save()
    }

    pub(crate) fn restore(saved: &SavedMessage, times: Times) -> Result<Self, Broken> {
        let message = ShownMessage::restore(saved, times)?;
        Ok(Self { message })
    }
}

/// How far a message has gone: still typing, or completed by itself or by a skip.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Progress {
    #[default]
    Typing,
    /// Completed at this time, by typing out or by the host.
    Completed(Timestamp),
    /// Skipped at this time, which completes it at once.
    Skipped(Timestamp),
}

/// A message on screen, whichever line shows it (a message, a confirm, or a choice's or a
/// selection's `options.message`): its texts, how far it has typed and its fast forward.
#[derive(Debug)]
pub(crate) struct ShownMessage {
    shown_at: Timestamp,
    texts: EvaluatedTexts,
    /// The metrics of each language's text in `texts`, worked out when the message was shown.
    metrics: TextsMetrics,
    progress: Progress,
    pub total_fast_forward: Duration,
    pub initial_fast_forward: bool,
}

impl ShownMessage {
    pub(crate) fn new(initial_fast_forward: bool, texts: EvaluatedTexts, now: Timestamp) -> Self {
        Self {
            shown_at: now,
            metrics: TextsMetrics::of(&texts),
            texts,
            progress: Progress::Typing,
            total_fast_forward: Duration::default(),
            initial_fast_forward,
        }
    }

    /// When the message was shown: when its line was visited.
    pub(crate) fn shown_at(&self) -> Timestamp {
        self.shown_at
    }

    /// The text to show for `lang`, found as [`EvaluatedTexts::get`] finds it, with its
    /// metrics.
    pub(crate) fn text(&self, lang: &LanguageTag) -> (&MarkedText, TextMetrics) {
        (self.texts.get(lang), self.metrics.get(lang))
    }

    pub(crate) fn commit_fast_forward(&mut self, duration: Duration) {
        self.total_fast_forward.add_assign(duration);
    }

    /// Whether the message completed, by itself or by a skip.
    pub(crate) fn is_completed(&self) -> bool {
        self.completed_at().is_some()
    }

    /// When the message completed, by itself or by a skip.
    pub(crate) fn completed_at(&self) -> Option<Timestamp> {
        match self.progress {
            Progress::Typing => None,
            Progress::Completed(at) | Progress::Skipped(at) => Some(at),
        }
    }

    pub(crate) fn complete(&mut self, now: Timestamp) {
        if self.is_completed() {
            tracing::warn!("Already in complete state");
            return;
        }
        self.progress = Progress::Completed(now);
    }

    /// Shows the whole text at once, completing the message at `now`. Returns `false`,
    /// changing nothing, if it has already completed.
    pub(crate) fn skip(&mut self, now: Timestamp) -> bool {
        if self.is_completed() {
            return false;
        }
        self.progress = Progress::Skipped(now);
        true
    }

    pub(crate) fn save(&self) -> SavedMessage {
        SavedMessage {
            shown_at: self.shown_at.since_start(),
            texts: SavedTexts::<SavedText>::save(&self.texts),
            progress: match self.progress {
                Progress::Typing => SavedProgress::Typing,
                Progress::Completed(at) => SavedProgress::Completed(at.since_start()),
                Progress::Skipped(at) => SavedProgress::Skipped(at.since_start()),
            },
            total_fast_forward: self.total_fast_forward,
            initial_fast_forward: self.initial_fast_forward,
        }
    }

    pub(crate) fn restore(saved: &SavedMessage, times: Times) -> Result<Self, Broken> {
        let texts = saved.texts.restore()?;
        let shown_at = times.timestamp(saved.shown_at)?;
        Ok(Self {
            progress: match saved.progress {
                SavedProgress::Typing => Progress::Typing,
                SavedProgress::Completed(at) => Progress::Completed(times.timestamp(at)?),
                SavedProgress::Skipped(at) => Progress::Skipped(times.timestamp(at)?),
            },
            total_fast_forward: times.duration(saved.total_fast_forward)?,
            ..Self::new(saved.initial_fast_forward, texts, shown_at)
        })
    }
}

/// The [`TextMetrics`] of each language's text of [`EvaluatedTexts`], looked up the same way.
#[derive(Debug)]
enum TextsMetrics {
    Universal(TextMetrics),
    Multilingual(LangMap<TextMetrics>),
}

impl TextsMetrics {
    fn of(texts: &EvaluatedTexts) -> Self {
        match texts {
            EvaluatedTexts::Universal(text) => Self::Universal(TextMetrics::of(text.text())),
            EvaluatedTexts::Multilingual(texts) => Self::Multilingual(
                LangMap::new(
                    texts
                        .iter()
                        .map(|(lang, text)| (lang.clone(), TextMetrics::of(text.text()))),
                )
                .expect("the languages of a LangMap make a LangMap again"),
            ),
        }
    }

    /// The metrics of the text [`EvaluatedTexts::get`] gives for `lang`: the languages are the
    /// same, so the fallback picks the same one.
    fn get(&self, lang: &LanguageTag) -> TextMetrics {
        match self {
            Self::Universal(metrics) => *metrics,
            Self::Multilingual(metrics) => *metrics.get_or_fallback(lang),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use crate::visit::Visit;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    fn message(now: Timestamp) -> ShownMessage {
        ShownMessage::new(false, EvaluatedTexts::Universal(MarkedText::default()), now)
    }

    #[test]
    fn a_message_visit_is_visited_when_its_message_is_shown() {
        let texts = EvaluatedTexts::Universal(MarkedText::default());
        let mut visit = MessageVisit::new(true, texts, timestamp_at(1));
        assert_eq!(visit.visited_at(), timestamp_at(1));
        assert_eq!(visit.message().shown_at(), timestamp_at(1));
        assert!(visit.message().initial_fast_forward);

        assert!(visit.message_mut().skip(timestamp_at(2)));
        assert_eq!(visit.message().completed_at(), Some(timestamp_at(2)));
    }

    #[test]
    fn starts_typing() {
        let state = message(timestamp_at(1));
        assert_eq!(state.shown_at(), timestamp_at(1));
        assert!(!state.is_completed());
        assert_eq!(state.progress, Progress::Typing);
    }

    #[test]
    fn complete_keeps_the_first_time() {
        let mut state = message(timestamp_at(1));
        state.complete(timestamp_at(2));
        state.complete(timestamp_at(3));
        assert_eq!(state.progress, Progress::Completed(timestamp_at(2)));
    }

    #[test]
    fn skip_completes_at_once() {
        let mut state = message(timestamp_at(1));
        assert!(state.skip(timestamp_at(2)));
        assert_eq!(state.progress, Progress::Skipped(timestamp_at(2)));
        assert_eq!(state.completed_at(), Some(timestamp_at(2)));

        state.complete(timestamp_at(3));
        assert_eq!(state.progress, Progress::Skipped(timestamp_at(2)));
    }

    #[test]
    fn skip_after_complete_has_no_effect() {
        let mut state = message(timestamp_at(1));
        state.complete(timestamp_at(2));
        assert!(!state.skip(timestamp_at(3)));
        assert_eq!(state.progress, Progress::Completed(timestamp_at(2)));
        assert!(
            !state.skip(timestamp_at(4)),
            "a message is skipped only once"
        );
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn each_language_has_the_metrics_of_its_own_text() {
        let tag = |s: &str| s.parse::<LanguageTag>().unwrap();
        let texts = LangMap::new([
            (tag("en"), MarkedText::from("Hello")),
            (tag("ja"), MarkedText::from("こんにちは世界")),
        ])
        .unwrap();
        let state = ShownMessage::new(false, EvaluatedTexts::Multilingual(texts), timestamp_at(1));
        for (lang, text) in [("en", "Hello"), ("ja", "こんにちは世界"), ("fr", "Hello")] {
            let (shown, metrics) = state.text(&tag(lang));
            assert_eq!(shown.text(), text, "{lang}");
            assert_eq!(metrics, TextMetrics::of(text), "{lang}");
        }
    }
}

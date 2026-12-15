use super::impl_line_state;

use crate::boa_ctx::EvaluatedTexts;
use crate::clock::Timestamp;

use std::{ops::AddAssign, time::Duration};

impl_line_state!(MessageState, Message);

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

#[derive(Debug)]
pub(crate) struct MessageState {
    visited_at: Timestamp,
    pub texts: EvaluatedTexts,
    progress: Progress,
    pub total_fast_forward: Duration,
    pub initial_fast_forward: bool,
}

impl MessageState {
    pub(crate) fn new(initial_fast_forward: bool, texts: EvaluatedTexts, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            texts,
            progress: Progress::Typing,
            total_fast_forward: Duration::default(),
            initial_fast_forward,
        }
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

    pub(crate) fn skip(&mut self, now: Timestamp) {
        match self.progress {
            Progress::Skipped(_) => tracing::warn!("Already in skip state"),
            Progress::Completed(_) => {
                tracing::warn!("Already in complete state, skipping has no effect")
            }
            Progress::Typing => self.progress = Progress::Skipped(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use crate::line_state::LineState;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    fn message(now: Timestamp) -> MessageState {
        MessageState::new(false, EvaluatedTexts::Universal(String::new()), now)
    }

    #[test]
    fn starts_typing() {
        let state = message(timestamp_at(1));
        assert_eq!(state.visited_at(), timestamp_at(1));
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
        state.skip(timestamp_at(2));
        assert_eq!(state.progress, Progress::Skipped(timestamp_at(2)));
        assert_eq!(state.completed_at(), Some(timestamp_at(2)));

        state.complete(timestamp_at(3));
        assert_eq!(state.progress, Progress::Skipped(timestamp_at(2)));
    }

    #[test]
    fn skip_after_complete_has_no_effect() {
        let mut state = message(timestamp_at(1));
        state.complete(timestamp_at(2));
        state.skip(timestamp_at(3));
        assert_eq!(state.progress, Progress::Completed(timestamp_at(2)));
    }
}

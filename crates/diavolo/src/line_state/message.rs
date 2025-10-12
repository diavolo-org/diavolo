use super::LineState;

use crate::boa_ctx::EvaluatedTexts;
use crate::clock::Timestamp;

use std::{ops::AddAssign, time::Duration};

impl LineState for MessageState {
    fn visited_at(&self) -> Timestamp {
        self.visited_at
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Debug)]
pub(crate) struct MessageState {
    pub visited_at: Timestamp,
    pub texts: EvaluatedTexts,
    pub completed_at: Option<Timestamp>,
    pub skipped_at: Option<Timestamp>,
    pub total_fast_forward: Duration,
    pub initial_fast_forward: bool,
}

impl MessageState {
    /// A message visited at `visited_at`.
    pub(crate) fn new(
        visited_at: Timestamp,
        initial_fast_forward: bool,
        texts: EvaluatedTexts,
    ) -> Self {
        Self {
            visited_at,
            texts,
            completed_at: None,
            skipped_at: None,
            total_fast_forward: Duration::default(),
            initial_fast_forward,
        }
    }

    pub(crate) fn commit_fast_forward(&mut self, duration: Duration) {
        self.total_fast_forward.add_assign(duration);
    }

    pub(crate) fn is_completed(&self) -> bool {
        self.completed_at.is_some()
    }

    pub(crate) fn complete(&mut self, now: Timestamp) {
        if self.completed_at.is_some() {
            tracing::warn!("Already in complete state");
            return;
        }
        self.completed_at.replace(now);
    }

    pub(crate) fn is_skipped(&self) -> bool {
        self.skipped_at.is_some()
    }

    pub(crate) fn skip(&mut self, now: Timestamp) {
        if self.skipped_at.is_some() {
            tracing::warn!("Already in skip state");
            return;
        } else if self.completed_at.is_some() {
            tracing::warn!("Already in complete state, skipping has no effect");
            return;
        }
        self.skipped_at.replace(now);
        self.completed_at.replace(now);
    }
}

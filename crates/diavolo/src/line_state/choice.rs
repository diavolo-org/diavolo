use super::impl_line_state;
use super::message::MessageState;
use crate::boa_ctx::{EvaluatedChoiceTexts, EvaluatedTexts};
use dialogue::ChoiceKey;

use crate::clock::Timestamp;

impl_line_state!(ChoiceState, Choice);

#[derive(Debug)]
pub(crate) struct ChoiceState {
    visited_at: Timestamp,
    pub texts: EvaluatedChoiceTexts,
    pub selected: Option<Selected>,
    pub message_state: Option<MessageState>,
}

impl ChoiceState {
    pub(crate) fn new(texts: EvaluatedChoiceTexts, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            texts,
            selected: None,
            message_state: None,
        }
    }

    pub(crate) fn new_with_message(
        texts: EvaluatedChoiceTexts,
        fast_forward: bool,
        messages: EvaluatedTexts,
        now: Timestamp,
    ) -> Self {
        Self {
            visited_at: now,
            texts,
            selected: None,
            message_state: Some(MessageState::new(fast_forward, messages, now)),
        }
    }

    /// Records `choice_key` as selected, unless a choice already was.
    pub(crate) fn select(&mut self, choice_key: &ChoiceKey, now: Timestamp) {
        if self.selected.is_some() {
            tracing::warn!("Choice already selected");
            return;
        }
        self.selected = Some(Selected {
            selected_at: now,
            choice_key: choice_key.clone(),
        });
    }

    pub(crate) fn try_commit_fast_forward(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), ChoiceMessageError> {
        self.message_state
            .as_mut()
            .map(|message_state| message_state.commit_fast_forward(duration))
            .ok_or(ChoiceMessageError::NoMessage)
    }

    pub(crate) fn complete_message_or_panic(&mut self, now: Timestamp) {
        self.message_state
            .as_mut()
            .expect("No message visiting state to complete")
            .complete(now);
    }

    pub(crate) fn try_skip_message(&mut self, now: Timestamp) -> Result<(), ChoiceMessageError> {
        let message_state = self
            .message_state
            .as_mut()
            .ok_or(ChoiceMessageError::NoMessage)?;
        if message_state.is_completed() {
            return Err(ChoiceMessageError::AlreadyCompleted);
        }
        message_state.skip(now);
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Selected {
    pub selected_at: Timestamp,
    pub choice_key: ChoiceKey,
}

/// Why an action on a choice's message failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChoiceMessageError {
    /// The choice has no message.
    NoMessage,
    /// The message has already completed, so it cannot be skipped.
    AlreadyCompleted,
}

impl std::fmt::Display for ChoiceMessageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoMessage => f.write_str("The choice has no message"),
            Self::AlreadyCompleted => f.write_str("Message already completed, cannot skip"),
        }
    }
}

impl std::error::Error for ChoiceMessageError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use crate::line_state::LineState;
    use std::time::Duration;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    fn texts() -> EvaluatedChoiceTexts {
        EvaluatedChoiceTexts::new(Vec::new())
    }

    fn key(name: &str) -> ChoiceKey {
        name.parse().unwrap()
    }

    #[test]
    fn select_keeps_the_first_choice() {
        let mut state = ChoiceState::new(texts(), timestamp_at(1));
        assert_eq!(state.visited_at(), timestamp_at(1));
        state.select(&key("a"), timestamp_at(2));
        state.select(&key("b"), timestamp_at(3));

        let selected = state.selected.as_ref().unwrap();
        assert_eq!(selected.choice_key, key("a"));
        assert_eq!(selected.selected_at, timestamp_at(2));
    }

    #[test]
    fn message_actions_fail_without_a_message() {
        let mut state = ChoiceState::new(texts(), timestamp_at(1));
        assert_eq!(
            state.try_skip_message(timestamp_at(2)),
            Err(ChoiceMessageError::NoMessage)
        );
        assert_eq!(
            state.try_commit_fast_forward(Duration::from_secs(1)),
            Err(ChoiceMessageError::NoMessage)
        );
    }

    #[test]
    fn skip_fails_once_the_message_completed() {
        let message = EvaluatedTexts::Universal(String::new());
        let mut state = ChoiceState::new_with_message(texts(), false, message, timestamp_at(1));
        assert_eq!(state.try_skip_message(timestamp_at(2)), Ok(()));
        assert_eq!(
            state.try_skip_message(timestamp_at(3)),
            Err(ChoiceMessageError::AlreadyCompleted)
        );
    }
}

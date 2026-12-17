use super::impl_line_state;
use super::optional_message::OptionalMessage;
use crate::boa_ctx::{EvaluatedChoiceTexts, EvaluatedTexts};
use dialogue::ChoiceKey;

use crate::clock::Timestamp;

impl_line_state!(ChoiceState, Choice);

#[derive(Debug)]
pub(crate) struct ChoiceState {
    visited_at: Timestamp,
    texts: EvaluatedChoiceTexts,
    selected: Option<Selected>,
    message: OptionalMessage,
}

impl ChoiceState {
    /// A visit at `now`, with the choice's message if it has one. `initial_fast_forward` only
    /// matters for the message.
    pub(crate) fn new(
        initial_fast_forward: bool,
        texts: EvaluatedChoiceTexts,
        message: Option<EvaluatedTexts>,
        now: Timestamp,
    ) -> Self {
        Self {
            visited_at: now,
            texts,
            selected: None,
            message: OptionalMessage::new(initial_fast_forward, message, now),
        }
    }

    /// The choices' texts, evaluated when the line was visited.
    pub(crate) fn texts(&self) -> &EvaluatedChoiceTexts {
        &self.texts
    }

    /// The choice selected, if one has been. Change it only through [`Self::select`].
    pub(crate) fn selected(&self) -> Option<&Selected> {
        self.selected.as_ref()
    }

    /// The choice's message, which it may not have.
    pub(crate) fn message(&self) -> &OptionalMessage {
        &self.message
    }

    /// The choice's message, to complete, skip or fast forward it.
    pub(crate) fn message_mut(&mut self) -> &mut OptionalMessage {
        &mut self.message
    }

    /// Records `choice_key` as selected. Fails, keeping the first, if a choice already was.
    pub(crate) fn select(
        &mut self,
        choice_key: &ChoiceKey,
        now: Timestamp,
    ) -> Result<(), ChoiceError> {
        if self.selected.is_some() {
            return Err(ChoiceError::AlreadySelected);
        }
        self.selected = Some(Selected {
            selected_at: now,
            choice_key: choice_key.clone(),
        });
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Selected {
    pub selected_at: Timestamp,
    pub choice_key: ChoiceKey,
}

/// Why selecting a choice failed. A failed action on its message is a
/// [`MessageError`](super::optional_message::MessageError).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChoiceError {
    /// A choice has already been selected, so another cannot be.
    AlreadySelected,
}

impl std::fmt::Display for ChoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadySelected => f.write_str("Choice already selected"),
        }
    }
}

impl std::error::Error for ChoiceError {}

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
    fn select_fails_and_keeps_the_first_choice() {
        let mut state = ChoiceState::new(false, texts(), None, timestamp_at(1));
        assert_eq!(state.visited_at(), timestamp_at(1));
        assert_eq!(state.select(&key("a"), timestamp_at(2)), Ok(()));
        assert_eq!(
            state.select(&key("b"), timestamp_at(3)),
            Err(ChoiceError::AlreadySelected)
        );

        let selected = state.selected().unwrap();
        assert_eq!(selected.choice_key, key("a"));
        assert_eq!(selected.selected_at, timestamp_at(2));
    }

    #[test]
    fn the_message_is_kept_if_given() {
        let state = ChoiceState::new(false, texts(), None, timestamp_at(1));
        assert!(state.message().state().is_none());

        let message = EvaluatedTexts::Universal(String::new());
        let state = ChoiceState::new(true, texts(), Some(message), timestamp_at(1));
        let message_state = state.message().state().unwrap();
        assert!(message_state.initial_fast_forward);
        assert_eq!(message_state.visited_at(), timestamp_at(1));
    }
}

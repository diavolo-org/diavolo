use super::message::MessageState;
use crate::boa_ctx::EvaluatedTexts;
use crate::clock::Timestamp;

use std::time::Duration;

/// The message a line may show with what it waits for (`options.message` of a choice or a
/// selection): the same actions on it, whichever line has it.
#[derive(Debug)]
pub(crate) struct OptionalMessage(Option<MessageState>);

impl OptionalMessage {
    /// The message of a line visited at `now`, if it has one. `initial_fast_forward` only
    /// matters for the message.
    pub(crate) fn new(
        initial_fast_forward: bool,
        message: Option<EvaluatedTexts>,
        now: Timestamp,
    ) -> Self {
        Self(message.map(|message| MessageState::new(initial_fast_forward, message, now)))
    }

    /// The message's state, if the line has one.
    pub(crate) fn state(&self) -> Option<&MessageState> {
        self.0.as_ref()
    }

    /// When the message completed, or `None` if there is none or it has not.
    pub(crate) fn completed_at(&self) -> Option<Timestamp> {
        self.state().and_then(MessageState::completed_at)
    }

    /// Adds `duration` to the message's fast forward. Without a message there is nothing to add
    /// it to, which is not an error: fast forward may be released on any such line.
    pub(crate) fn commit_fast_forward(&mut self, duration: Duration) {
        if let Some(message_state) = self.0.as_mut() {
            message_state.commit_fast_forward(duration);
        }
    }

    /// Completes the message. Completing it again only warns, as [`MessageState::complete`] does.
    pub(crate) fn try_complete(&mut self, now: Timestamp) -> Result<(), MessageError> {
        self.0
            .as_mut()
            .map(|message_state| message_state.complete(now))
            .ok_or(MessageError::NoMessage)
    }

    /// Skips the message to its end.
    pub(crate) fn try_skip(&mut self, now: Timestamp) -> Result<(), MessageError> {
        let message_state = self.0.as_mut().ok_or(MessageError::NoMessage)?;
        if message_state.is_completed() {
            return Err(MessageError::AlreadyCompleted);
        }
        message_state.skip(now);
        Ok(())
    }
}

/// Why an action on a line's [`OptionalMessage`] failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MessageError {
    /// The line has no message.
    NoMessage,
    /// The message has already completed, so it cannot be skipped.
    AlreadyCompleted,
}

impl std::fmt::Display for MessageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoMessage => f.write_str("The line has no message"),
            Self::AlreadyCompleted => f.write_str("Message already completed, cannot skip"),
        }
    }
}

impl std::error::Error for MessageError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    fn some_message() -> OptionalMessage {
        let texts = EvaluatedTexts::Universal(String::new());
        OptionalMessage::new(false, Some(texts), timestamp_at(1))
    }

    #[test]
    fn actions_fail_without_a_message() {
        let mut message = OptionalMessage::new(false, None, timestamp_at(1));
        assert_eq!(
            message.try_skip(timestamp_at(2)),
            Err(MessageError::NoMessage)
        );
        assert_eq!(
            message.try_complete(timestamp_at(2)),
            Err(MessageError::NoMessage)
        );
        assert_eq!(message.completed_at(), None);
    }

    #[test]
    fn commit_fast_forward_adds_to_the_message_only_if_there_is_one() {
        let mut message = OptionalMessage::new(false, None, timestamp_at(1));
        message.commit_fast_forward(Duration::from_secs(1));
        assert!(message.state().is_none());

        let mut message = some_message();
        message.commit_fast_forward(Duration::from_secs(1));
        message.commit_fast_forward(Duration::from_secs(2));
        let state = message.state().unwrap();
        assert_eq!(state.total_fast_forward, Duration::from_secs(3));
    }

    #[test]
    fn skip_fails_once_the_message_completed() {
        let mut message = some_message();
        assert_eq!(message.try_skip(timestamp_at(2)), Ok(()));
        assert_eq!(message.completed_at(), Some(timestamp_at(2)));
        assert_eq!(
            message.try_skip(timestamp_at(3)),
            Err(MessageError::AlreadyCompleted)
        );
    }
}

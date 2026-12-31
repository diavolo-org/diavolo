use super::message::ShownMessage;
use crate::boa_ctx::EvaluatedTexts;
use crate::clock::Timestamp;
use crate::saved::{Broken, SavedMessage, Times};

use std::time::Duration;

/// The message a line may show with what it waits for (`options.message` of a choice or a
/// selection): the same actions on it, whichever line has it.
#[derive(Debug)]
pub(crate) struct OptionalMessage(Option<ShownMessage>);

impl OptionalMessage {
    /// The message of a line visited at `now`, if it has one. `initial_fast_forward` only
    /// matters for the message.
    pub(crate) fn new(
        initial_fast_forward: bool,
        message: Option<EvaluatedTexts>,
        now: Timestamp,
    ) -> Self {
        Self(message.map(|message| ShownMessage::new(initial_fast_forward, message, now)))
    }

    /// The message, if the line has one.
    pub(crate) fn shown(&self) -> Option<&ShownMessage> {
        self.0.as_ref()
    }

    /// The message, to change, if the line has one.
    pub(crate) fn shown_mut(&mut self) -> Option<&mut ShownMessage> {
        self.0.as_mut()
    }

    /// Adds `duration` to the message's fast forward. Without a message there is nothing to add
    /// it to, which is not an error: fast forward may be released on any such line.
    pub(crate) fn commit_fast_forward(&mut self, duration: Duration) {
        if let Some(message) = self.0.as_mut() {
            message.commit_fast_forward(duration);
        }
    }

    pub(crate) fn save(&self) -> Option<SavedMessage> {
        self.0.as_ref().map(ShownMessage::save)
    }

    pub(crate) fn restore(saved: Option<&SavedMessage>, times: Times) -> Result<Self, Broken> {
        saved
            .map(|saved| ShownMessage::restore(saved, times))
            .transpose()
            .map(Self)
    }
}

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
        let texts = EvaluatedTexts::Universal(String::new().into());
        OptionalMessage::new(false, Some(texts), timestamp_at(1))
    }

    #[test]
    fn commit_fast_forward_adds_to_the_message_only_if_there_is_one() {
        let mut message = OptionalMessage::new(false, None, timestamp_at(1));
        message.commit_fast_forward(Duration::from_secs(1));
        assert!(message.shown().is_none());

        let mut message = some_message();
        message.commit_fast_forward(Duration::from_secs(1));
        message.commit_fast_forward(Duration::from_secs(2));
        let state = message.shown().unwrap();
        assert_eq!(state.total_fast_forward, Duration::from_secs(3));
    }
}

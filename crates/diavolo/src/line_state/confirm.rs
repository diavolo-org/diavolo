use super::impl_line_state;
use super::message::MessageState;
use crate::boa_ctx::{EvaluatedResponse, EvaluatedTexts};

use crate::clock::Timestamp;

// A confirm is visited when its message is, so the message keeps the visit time.
impl_line_state!(ConfirmState, Confirm, visited_at = |s| s.message_state.visited_at());

#[derive(Debug)]
pub(crate) struct ConfirmState {
    pub response_texts: Option<EvaluatedResponse>,
    pub confirmed: Option<bool>,
    pub message_state: MessageState,
}

impl ConfirmState {
    pub(crate) fn new(
        initial_fast_forward: bool,
        texts: EvaluatedTexts,
        response_texts: Option<EvaluatedResponse>,
        now: Timestamp,
    ) -> Self {
        Self {
            response_texts,
            confirmed: None,
            message_state: MessageState::new(initial_fast_forward, texts, now),
        }
    }
}

use super::impl_line_state;

use crate::clock::Timestamp;
use boa_engine::JsValue;

impl_line_state!(ReturnState, Return);

#[derive(Debug)]
pub(crate) struct ReturnState {
    visited_at: Timestamp,
    pub value: JsValue,
}

impl ReturnState {
    pub(crate) fn new(value: JsValue, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            value,
        }
    }
}

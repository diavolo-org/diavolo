use super::impl_line_state;

use crate::clock::Timestamp;

impl_line_state!(ReturnState, Return);

/// A visit to a `return` line. The value it returned is kept on the caller's
/// [`CallState`](super::CallState).
#[derive(Debug)]
pub(crate) struct ReturnState {
    visited_at: Timestamp,
}

impl ReturnState {
    pub(crate) fn new(now: Timestamp) -> Self {
        Self { visited_at: now }
    }
}

use super::impl_line_state;
use crate::clock::Timestamp;
use dialogue::GotoTarget;

#[derive(Debug)]
pub(crate) struct GotoState {
    visited_at: Timestamp,
    /// The target after evaluation (a template's result, or the fixed target).
    pub target: GotoTarget,
}

impl GotoState {
    pub(crate) fn new(target: GotoTarget, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            target,
        }
    }
}

impl_line_state!(GotoState, Goto);

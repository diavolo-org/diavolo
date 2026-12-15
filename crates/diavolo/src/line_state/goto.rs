use super::impl_line_state;
use crate::clock::Timestamp;
use dialogue::GotoTarget;

#[derive(Debug)]
pub(crate) struct GotoState {
    visited_at: Timestamp,
    /// The target after evaluation (a template's result, or the fixed target).
    pub target: GotoTarget,
    /// The index `target` resolved to in the current node.
    pub line_index: usize,
}

impl GotoState {
    pub(crate) fn new(target: GotoTarget, line_index: usize, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            target,
            line_index,
        }
    }
}

impl_line_state!(GotoState, Goto);

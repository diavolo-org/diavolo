use super::LineState;
use crate::clock::Timestamp;
use dialogue::GotoTarget;

#[derive(Debug)]
pub(crate) struct GotoState {
    visited_at: Timestamp,
    /// The target after evaluation (a template's result, or the fixed target).
    #[allow(dead_code)]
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

impl LineState for GotoState {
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

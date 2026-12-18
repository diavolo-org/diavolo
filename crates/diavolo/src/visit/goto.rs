use super::impl_visit;
use crate::clock::Timestamp;
use dialogue::GotoTarget;

#[derive(Debug)]
pub(crate) struct GotoVisit {
    visited_at: Timestamp,
    /// The target after evaluation (a template's result, or the fixed target).
    pub target: GotoTarget,
}

impl GotoVisit {
    pub(crate) fn new(target: GotoTarget, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            target,
        }
    }
}

impl_visit!(GotoVisit, Goto);

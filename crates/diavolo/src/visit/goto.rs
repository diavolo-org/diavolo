use super::impl_visit;
use crate::clock::Timestamp;
use crate::saved::{Broken, SavedGoto, Times};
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

    pub(crate) fn save(&self) -> SavedGoto {
        SavedGoto {
            visited_at: self.visited_at.since_start(),
            target: self.target.clone(),
        }
    }

    pub(crate) fn restore(saved: &SavedGoto, times: Times) -> Result<Self, Broken> {
        let visited_at = times.timestamp(saved.visited_at)?;
        Ok(Self::new(saved.target.clone(), visited_at))
    }
}

impl_visit!(GotoVisit, Goto);

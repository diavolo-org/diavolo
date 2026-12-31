use super::impl_visit;

use crate::clock::Timestamp;
use crate::saved::{Broken, SavedPassed, Times};

impl_visit!(ReturnVisit, Return);

/// A visit to a `return` line. The value it returned is kept on the caller's
/// [`CallVisit`](super::CallVisit).
#[derive(Debug)]
pub(crate) struct ReturnVisit {
    visited_at: Timestamp,
}

impl ReturnVisit {
    pub(crate) fn new(now: Timestamp) -> Self {
        Self { visited_at: now }
    }

    pub(crate) fn save(&self) -> SavedPassed {
        SavedPassed {
            visited_at: self.visited_at.since_start(),
        }
    }

    pub(crate) fn restore(saved: &SavedPassed, times: Times) -> Result<Self, Broken> {
        Ok(Self::new(times.timestamp(saved.visited_at)?))
    }
}

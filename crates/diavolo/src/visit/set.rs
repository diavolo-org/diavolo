use super::impl_visit;

use crate::clock::Timestamp;
use crate::saved::{Broken, SavedPassed, Times};

impl_visit!(SetVisit, Set);

/// A visit to a `set` line. What it set is in the args.
#[derive(Debug)]
pub(crate) struct SetVisit {
    visited_at: Timestamp,
}

impl SetVisit {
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

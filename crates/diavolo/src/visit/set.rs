use super::impl_visit;

use crate::clock::Timestamp;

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
}

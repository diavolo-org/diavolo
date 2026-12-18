use super::impl_visit;

use crate::clock::Timestamp;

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
}

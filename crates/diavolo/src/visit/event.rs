use super::impl_visit;
use crate::arg_value::ArgValue;
use crate::call_stack::CallParams;
use crate::clock::Timestamp;
use dialogue::EventName;

impl_visit!(EventVisit, Event);

/// A visit to an `emit` or an `await` line: the event it sent.
#[derive(Debug)]
pub(crate) struct EventVisit {
    visited_at: Timestamp,
    event: EventName,
    /// The value each param of the event got, in the order it declares them.
    args: CallParams,
    /// Set once the host has completed the event.
    completed: Option<Completed>,
}

/// When the host completed an event, and with what result (`None` for an event without one).
#[derive(Debug, Clone)]
pub(crate) struct Completed {
    pub completed_at: Timestamp,
    pub result: Option<ArgValue>,
}

impl EventVisit {
    pub(crate) fn new(event: EventName, args: CallParams, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            event,
            args,
            completed: None,
        }
    }

    pub(crate) fn event(&self) -> &EventName {
        &self.event
    }

    pub(crate) fn args(&self) -> &CallParams {
        &self.args
    }

    pub(crate) fn completed(&self) -> Option<&Completed> {
        self.completed.as_ref()
    }

    pub(crate) fn complete(&mut self, result: Option<ArgValue>, now: Timestamp) {
        debug_assert!(self.completed.is_none(), "Event already completed");
        self.completed = Some(Completed {
            completed_at: now,
            result,
        });
    }
}

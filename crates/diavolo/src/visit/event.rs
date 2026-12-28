use super::impl_visit;
use crate::arg_value::ArgValue;
use crate::call_stack::CallParams;
use crate::clock::Timestamp;
use crate::saved::{Broken, SavedCompleted, SavedEventVisit, Times, restore_params, save_params};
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

    pub(crate) fn save(&self) -> SavedEventVisit {
        SavedEventVisit {
            visited_at: self.visited_at.since_start(),
            event: self.event.clone(),
            args: save_params(&self.args),
            completed: self.completed.as_ref().map(|completed| SavedCompleted {
                at: completed.completed_at.since_start(),
                result: completed.result.as_ref().map(Into::into),
            }),
        }
    }

    pub(crate) fn restore(saved: &SavedEventVisit, times: Times) -> Result<Self, Broken> {
        let completed = saved.completed.as_ref().map(|completed| {
            Ok(Completed {
                completed_at: times.timestamp(completed.at)?,
                result: completed
                    .result
                    .as_ref()
                    .map(TryInto::try_into)
                    .transpose()?,
            })
        });
        Ok(Self {
            visited_at: times.timestamp(saved.visited_at)?,
            event: saved.event.clone(),
            args: restore_params(&saved.args)?,
            completed: completed.transpose()?,
        })
    }
}

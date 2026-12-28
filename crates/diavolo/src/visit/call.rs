use super::impl_visit;

use crate::call_stack::CallParams;
use crate::clock::Timestamp;
use crate::kept_value::KeptValue;
use crate::saved::{Broken, SavedCallVisit, SavedResult, Times, restore_params, save_params};
use dialogue::{NodeKey, Qualified};

impl_visit!(CallVisit, Call);

#[derive(Debug)]
pub(crate) struct CallVisit {
    visited_at: Timestamp,
    /// The node called, after evaluating a template, as the calling file names it.
    target: Qualified<NodeKey>,
    /// The value each param of `target` got, in the order it declares them.
    args: CallParams,
    /// What the called node returned, once it has.
    returned: Option<Returned>,
}

/// What a called node returned, and when.
#[derive(Debug, Clone)]
pub(crate) struct Returned {
    pub returned_at: Timestamp,
    pub value: KeptValue,
}

impl CallVisit {
    pub(crate) fn new(target: Qualified<NodeKey>, args: CallParams, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            target,
            args,
            returned: None,
        }
    }

    pub(crate) fn target(&self) -> &Qualified<NodeKey> {
        &self.target
    }

    pub(crate) fn args(&self) -> &CallParams {
        &self.args
    }

    pub(crate) fn returned(&self) -> Option<&Returned> {
        self.returned.as_ref()
    }

    pub(crate) fn ret(&mut self, value: KeptValue, now: Timestamp) {
        if self.returned.is_some() {
            debug_assert!(false, "Call already returned");
            tracing::warn!("Call already returned");
            return;
        }
        self.returned = Some(Returned {
            returned_at: now,
            value,
        });
    }

    pub(crate) fn save(&self) -> SavedCallVisit {
        SavedCallVisit {
            visited_at: self.visited_at.since_start(),
            target: self.target.clone(),
            args: save_params(&self.args),
            returned: self.returned.as_ref().map(|returned| SavedResult {
                at: returned.returned_at.since_start(),
                value: (&returned.value).into(),
            }),
        }
    }

    pub(crate) fn restore(saved: &SavedCallVisit, times: Times) -> Result<Self, Broken> {
        let returned = saved.returned.as_ref().map(|returned| {
            Ok(Returned {
                returned_at: times.timestamp(returned.at)?,
                value: (&returned.value).try_into()?,
            })
        });
        Ok(Self {
            visited_at: times.timestamp(saved.visited_at)?,
            target: saved.target.clone(),
            args: restore_params(&saved.args)?,
            returned: returned.transpose()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arg_value::ArgValue;
    use crate::clock::Clock;
    use crate::visit::Visit;
    use std::time::Duration;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    #[test]
    fn ret_records_value_and_time() {
        let args = vec![("n".parse().unwrap(), ArgValue::from(3))];
        let mut state = CallVisit::new(NodeKey::main().into(), args.clone(), timestamp_at(1));
        assert_eq!(state.visited_at(), timestamp_at(1));
        assert_eq!(state.target(), &NodeKey::main().into());
        assert_eq!(state.args(), &args);
        assert!(state.returned().is_none());

        state.ret(KeptValue::from(1), timestamp_at(2));

        let returned = state.returned().unwrap();
        assert_eq!(returned.value, KeptValue::from(1));
        assert_eq!(returned.returned_at, timestamp_at(2));
    }

    /// Returning twice to one call is a bug in the runner, so it fails loudly in debug builds.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "Call already returned")]
    fn second_ret_panics_in_debug() {
        let mut state = CallVisit::new(NodeKey::main().into(), Vec::new(), timestamp_at(1));
        state.ret(KeptValue::from(1), timestamp_at(2));
        state.ret(KeptValue::from(2), timestamp_at(3));
    }
}

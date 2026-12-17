use super::impl_line_state;

use crate::clock::Timestamp;
use crate::state_machine::call_stack::CallParams;
use boa_engine::JsValue;
use dialogue::NodeKey;

impl_line_state!(CallState, Call);

#[derive(Debug)]
pub(crate) struct CallState {
    visited_at: Timestamp,
    /// The node called, after evaluating a template.
    target: NodeKey,
    /// The value each param of `target` got, in the order it declares them.
    args: CallParams,
    /// What the called node returned, once it has.
    returned: Option<Returned>,
}

/// What a called node returned, and when.
#[derive(Debug, Clone)]
pub(crate) struct Returned {
    pub returned_at: Timestamp,
    pub value: JsValue,
}

impl CallState {
    pub(crate) fn new(target: NodeKey, args: CallParams, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            target,
            args,
            returned: None,
        }
    }

    pub(crate) fn target(&self) -> &NodeKey {
        &self.target
    }

    pub(crate) fn args(&self) -> &CallParams {
        &self.args
    }

    pub(crate) fn returned(&self) -> Option<&Returned> {
        self.returned.as_ref()
    }

    pub(crate) fn ret(&mut self, value: JsValue, now: Timestamp) {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arg_value::ArgValue;
    use crate::clock::Clock;
    use crate::line_state::LineState;
    use std::time::Duration;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    #[test]
    fn ret_records_value_and_time() {
        let args = vec![("n".parse().unwrap(), ArgValue::from(3))];
        let mut state = CallState::new(NodeKey::main(), args.clone(), timestamp_at(1));
        assert_eq!(state.visited_at(), timestamp_at(1));
        assert_eq!(state.target(), &NodeKey::main());
        assert_eq!(state.args(), &args);
        assert!(state.returned().is_none());

        state.ret(JsValue::from(1), timestamp_at(2));

        let returned = state.returned().unwrap();
        assert_eq!(returned.value, JsValue::from(1));
        assert_eq!(returned.returned_at, timestamp_at(2));
    }

    /// Returning twice to one call is a bug in the runner, so it fails loudly in debug builds.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "Call already returned")]
    fn second_ret_panics_in_debug() {
        let mut state = CallState::new(NodeKey::main(), Vec::new(), timestamp_at(1));
        state.ret(JsValue::from(1), timestamp_at(2));
        state.ret(JsValue::from(2), timestamp_at(3));
    }
}

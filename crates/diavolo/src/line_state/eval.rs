use super::impl_line_state;
use crate::clock::Timestamp;
use boa_engine::JsValue;

/// A visit to an `eval` line: the value of its script, which JavaScript reads as the
/// line's `value`.
#[derive(Debug)]
pub(crate) struct EvalState {
    visited_at: Timestamp,
    value: JsValue,
}

impl EvalState {
    pub(crate) fn new(value: JsValue, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            value,
        }
    }

    /// The value of the script's last statement.
    pub(crate) fn value(&self) -> &JsValue {
        &self.value
    }
}

impl_line_state!(EvalState, Eval);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_stack::FrameId;
    use crate::clock::Clock;
    use crate::line_state::{LineState, ReturnState};
    use crate::visiting_states::{LineStates, VisitingCounting};
    use std::time::Duration;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    #[test]
    fn new_keeps_value_and_visit_time() {
        let now = timestamp_at(3);
        let state = EvalState::new(JsValue::from(42), now);
        assert_eq!(state.value(), &JsValue::from(42));
        assert_eq!(state.visited_at(), now);
    }

    #[test]
    fn states_mut_takes_only_the_eval_variant() {
        let mut eval_states = LineStates::default();
        eval_states.push(FrameId::MAX, EvalState::new(JsValue::from(1), timestamp_at(1)));
        let mut vc = VisitingCounting::Eval(eval_states);
        let states = EvalState::states_mut(&mut vc).expect("Eval variant holds EvalStates");
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].value(), &JsValue::from(1));

        let mut other = VisitingCounting::Return(LineStates::<ReturnState>::default());
        assert!(EvalState::states_mut(&mut other).is_none());
    }

    #[test]
    fn states_mut_records_visits_in_order() {
        let mut vc = VisitingCounting::Eval(LineStates::default());
        let states = EvalState::states_mut(&mut vc).expect("Eval variant holds EvalStates");
        states.push(FrameId::MAX, EvalState::new(JsValue::from(1), timestamp_at(1)));
        states.push(FrameId::MAX, EvalState::new(JsValue::from(2), timestamp_at(2)));

        assert_eq!(vc.visited_count(), 2);
        let last = EvalState::states_mut(&mut vc)
            .and_then(|s| s.last())
            .unwrap();
        assert_eq!(last.value(), &JsValue::from(2));
        assert_eq!(last.visited_at(), timestamp_at(2));

        let mut exit = VisitingCounting::Exit;
        assert!(EvalState::states_mut(&mut exit).is_none());
    }
}

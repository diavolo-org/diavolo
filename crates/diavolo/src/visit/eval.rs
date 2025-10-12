use super::impl_visit;
use crate::clock::Timestamp;
use boa_engine::JsValue;

/// A visit to an `eval` line: the value of its script, which JavaScript reads as the
/// line's `value`.
#[derive(Debug)]
pub(crate) struct EvalVisit {
    visited_at: Timestamp,
    value: JsValue,
}

impl EvalVisit {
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

impl_visit!(EvalVisit, Eval);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_stack::FrameId;
    use crate::clock::Clock;
    use crate::visit::{ReturnVisit, Visit};
    use crate::visit_log::{LineVisits, VisitsOf};
    use std::time::Duration;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    #[test]
    fn new_keeps_value_and_visit_time() {
        let now = timestamp_at(3);
        let state = EvalVisit::new(JsValue::from(42), now);
        assert_eq!(state.value(), &JsValue::from(42));
        assert_eq!(state.visited_at(), now);
    }

    #[test]
    fn visits_mut_takes_only_the_eval_variant() {
        let mut eval_visits = VisitsOf::default();
        eval_visits.push(
            FrameId::MAX,
            EvalVisit::new(JsValue::from(1), timestamp_at(1)),
        );
        let mut line_visits = LineVisits::Eval(eval_visits);
        let states =
            EvalVisit::visits_mut(&mut line_visits).expect("Eval variant holds EvalVisits");
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].value(), &JsValue::from(1));

        let mut other = LineVisits::Return(VisitsOf::<ReturnVisit>::default());
        assert!(EvalVisit::visits_mut(&mut other).is_none());
    }

    #[test]
    fn visits_mut_records_visits_in_order() {
        let mut line_visits = LineVisits::Eval(VisitsOf::default());
        let states =
            EvalVisit::visits_mut(&mut line_visits).expect("Eval variant holds EvalVisits");
        states.push(
            FrameId::MAX,
            EvalVisit::new(JsValue::from(1), timestamp_at(1)),
        );
        states.push(
            FrameId::MAX,
            EvalVisit::new(JsValue::from(2), timestamp_at(2)),
        );

        assert_eq!(line_visits.visited_count(), 2);
        let last = EvalVisit::visits_mut(&mut line_visits)
            .and_then(|s| s.last())
            .unwrap();
        assert_eq!(last.value(), &JsValue::from(2));
        assert_eq!(last.visited_at(), timestamp_at(2));

        let mut exit = LineVisits::Exit;
        assert!(EvalVisit::visits_mut(&mut exit).is_none());
    }
}

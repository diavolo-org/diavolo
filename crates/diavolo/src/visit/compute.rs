use super::impl_visit;
use crate::clock::Timestamp;
use boa_engine::JsValue;

/// A visit to a `compute` line: the value of its expression, which JavaScript reads as the
/// line's `value`.
#[derive(Debug)]
pub(crate) struct ComputeVisit {
    visited_at: Timestamp,
    value: JsValue,
}

impl ComputeVisit {
    pub(crate) fn new(value: JsValue, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            value,
        }
    }

    /// A copy that nothing can change (see [`snapshot`](crate::snapshot::snapshot)).
    pub(crate) fn value(&self) -> &JsValue {
        &self.value
    }
}

impl_visit!(ComputeVisit, Compute);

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
        let state = ComputeVisit::new(JsValue::from(42), now);
        assert_eq!(state.value(), &JsValue::from(42));
        assert_eq!(state.visited_at(), now);
    }

    #[test]
    fn visits_mut_takes_only_the_compute_variant() {
        let mut compute_visits = VisitsOf::default();
        compute_visits.push(
            FrameId::MAX,
            ComputeVisit::new(JsValue::from(1), timestamp_at(1)),
        );
        let mut line_visits = LineVisits::Compute(compute_visits);
        let states = ComputeVisit::visits_mut(&mut line_visits)
            .expect("Compute variant holds ComputeVisits");
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].value(), &JsValue::from(1));

        let mut other = LineVisits::Return(VisitsOf::<ReturnVisit>::default());
        assert!(ComputeVisit::visits_mut(&mut other).is_none());
    }

    #[test]
    fn visits_mut_records_visits_in_order() {
        let mut line_visits = LineVisits::Compute(VisitsOf::default());
        let states = ComputeVisit::visits_mut(&mut line_visits)
            .expect("Compute variant holds ComputeVisits");
        states.push(
            FrameId::MAX,
            ComputeVisit::new(JsValue::from(1), timestamp_at(1)),
        );
        states.push(
            FrameId::MAX,
            ComputeVisit::new(JsValue::from(2), timestamp_at(2)),
        );

        assert_eq!(line_visits.visited_count(), 2);
        let last = ComputeVisit::visits_mut(&mut line_visits)
            .and_then(|s| s.last())
            .unwrap();
        assert_eq!(last.value(), &JsValue::from(2));
        assert_eq!(last.visited_at(), timestamp_at(2));

        let mut exit = LineVisits::Exit;
        assert!(ComputeVisit::visits_mut(&mut exit).is_none());
    }
}

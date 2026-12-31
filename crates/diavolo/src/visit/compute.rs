use super::impl_visit;
use crate::clock::Timestamp;
use crate::kept_value::KeptValue;
use crate::saved::{Broken, SavedCompute, Times};

/// A visit to a `compute` line: the value of its expression, which JavaScript reads as the
/// line's `value`.
#[derive(Debug)]
pub(crate) struct ComputeVisit {
    visited_at: Timestamp,
    value: KeptValue,
}

impl ComputeVisit {
    pub(crate) fn new(value: KeptValue, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            value,
        }
    }

    pub(crate) fn value(&self) -> &KeptValue {
        &self.value
    }

    pub(crate) fn save(&self) -> SavedCompute {
        SavedCompute {
            visited_at: self.visited_at.since_start(),
            value: (&self.value).into(),
        }
    }

    pub(crate) fn restore(saved: &SavedCompute, times: Times) -> Result<Self, Broken> {
        let value = (&saved.value).try_into()?;
        Ok(Self::new(value, times.timestamp(saved.visited_at)?))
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
        let state = ComputeVisit::new(KeptValue::from(42), now);
        assert_eq!(state.value(), &KeptValue::from(42));
        assert_eq!(state.visited_at(), now);
    }

    #[test]
    fn visits_mut_takes_only_the_compute_variant() {
        let mut compute_visits = VisitsOf::default();
        compute_visits.push(
            FrameId::MAX,
            ComputeVisit::new(KeptValue::from(1), timestamp_at(1)),
        );
        let mut line_visits = LineVisits::Compute(compute_visits);
        let states = ComputeVisit::visits_mut(&mut line_visits)
            .expect("Compute variant holds ComputeVisits");
        assert_eq!(states.count(), 1);
        assert_eq!(
            states.latest(FrameId::MAX).map(ComputeVisit::value),
            Some(&KeptValue::from(1))
        );

        let mut other = LineVisits::Return(VisitsOf::<ReturnVisit>::default());
        assert!(ComputeVisit::visits_mut(&mut other).is_none());
    }

    #[test]
    fn a_visit_takes_the_place_of_the_one_before() {
        let mut line_visits = LineVisits::Compute(VisitsOf::default());
        let states = ComputeVisit::visits_mut(&mut line_visits)
            .expect("Compute variant holds ComputeVisits");
        states.push(
            FrameId::MAX,
            ComputeVisit::new(KeptValue::from(1), timestamp_at(1)),
        );
        states.push(
            FrameId::MAX,
            ComputeVisit::new(KeptValue::from(2), timestamp_at(2)),
        );

        assert_eq!(line_visits.visited_count(), 2);
        let last = ComputeVisit::visits_mut(&mut line_visits)
            .and_then(|s| s.latest(FrameId::MAX))
            .unwrap();
        assert_eq!(last.value(), &KeptValue::from(2));
        assert_eq!(last.visited_at(), timestamp_at(2));

        let mut exit = LineVisits::Exit;
        assert!(ComputeVisit::visits_mut(&mut exit).is_none());
    }
}

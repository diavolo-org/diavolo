use crate::clock::Clock;
use boa_engine::context::time::JsInstant;

/// Boa's clock: what `Date` and `Temporal` read as the current time.
impl boa_engine::context::Clock for Clock {
    /// The dialogue time, which only moves forward.
    fn now(&self) -> JsInstant {
        let elapsed = self.now().since_start();
        JsInstant::new(elapsed.as_secs(), elapsed.subsec_nanos())
    }

    fn system_time_millis(&self) -> i64 {
        self.epoch_millis(self.now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Timestamp;
    use std::time::Duration;

    #[test]
    fn boa_reads_the_time_through_a_clone() {
        let mut clock = Clock::default();
        let shared = clock.clone();
        clock.advance(Duration::from_millis(1500));
        assert_eq!(
            boa_engine::context::Clock::system_time_millis(&shared),
            clock.epoch_millis(Timestamp::default()) + 1500
        );
    }
}

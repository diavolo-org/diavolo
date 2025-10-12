//! The time of a running dialogue.
//!
//! A dialogue does not read the wall clock: its time only advances when the host calls
//! [`Runner::advance_time`](crate::Runner::advance_time), e.g. by each frame's delta. So
//! typing, fast-forward and choice timeouts stop while the host stops advancing it (e.g.
//! while paused), follow the host's time scale, and are deterministic in tests.
//!
//! The dialogue's JavaScript reads the same time: the [`Clock`] is also Boa's clock, so
//! `Date.now()`, `new Date()` and `Temporal.Now` give the dialogue's time as a date, and it
//! does not move while one script runs.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A point in a dialogue's time: how long the dialogue had run (as advanced by the host)
/// when something happened.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(Duration);

impl Timestamp {
    /// The dialogue time since the dialogue started.
    pub fn since_start(self) -> Duration {
        self.0
    }

    /// The time from `earlier` to `self`, or zero if `earlier` is later.
    pub fn since(self, earlier: Timestamp) -> Duration {
        self.0.saturating_sub(earlier.0)
    }

    /// The time `duration` after `self`.
    pub(crate) fn after(self, duration: Duration) -> Timestamp {
        Timestamp(self.0.saturating_add(duration))
    }
}

/// The clock of one dialogue, kept in its [`Data`](crate::Data).
///
/// A clone shares the time: the runner advances it, and Boa reads it through a clone given
/// as the context's clock. Only the time is shared, in a [`Cell`], so reading it never
/// borrows `Data`: JavaScript may read it whatever the runner has borrowed.
#[derive(Debug, Clone)]
pub(crate) struct Clock {
    now: Rc<Cell<Timestamp>>,
    /// The wall-clock time the dialogue started at, to show timestamps as dates to JS.
    started_at: SystemTime,
}

/// A clock started at the Unix epoch, for the tests that only count the dialogue's time.
#[cfg(test)]
impl Default for Clock {
    fn default() -> Self {
        Self::new(UNIX_EPOCH)
    }
}

impl Clock {
    /// A clock at the start of a dialogue started at `started_at`, the real time the host's
    /// [`WallClock`](crate::WallClock) gave.
    pub(crate) fn new(started_at: SystemTime) -> Self {
        Self {
            now: Rc::default(),
            started_at,
        }
    }

    pub(crate) fn now(&self) -> Timestamp {
        self.now.get()
    }

    pub(crate) fn advance(&mut self, delta: Duration) {
        self.now.set(self.now().after(delta));
    }

    /// The wall-clock time of `timestamp`, counting the dialogue time from the start: it
    /// lags behind the real time by however long the dialogue time has been stopped.
    pub(crate) fn to_system_time(&self, timestamp: Timestamp) -> SystemTime {
        self.started_at + timestamp.0
    }

    /// The milliseconds since the Unix epoch of `timestamp`, as JS dates and instants are made
    /// of.
    pub(crate) fn epoch_millis(&self, timestamp: Timestamp) -> i64 {
        epoch_millis(self.to_system_time(timestamp))
    }
}

/// The milliseconds since the Unix epoch of `time`, negative before it: a host's
/// [`WallClock`](crate::WallClock) may give any time.
pub(crate) fn epoch_millis(time: SystemTime) -> i64 {
    let millis = |duration: Duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => millis(after),
        Err(before) => -millis(before.duration()),
    }
}

/// Boa's clock: what `Date` and `Temporal` read as the current time.
impl boa_engine::context::Clock for Clock {
    /// The dialogue time, which only moves forward.
    fn now(&self) -> boa_engine::context::time::JsInstant {
        let elapsed = self.now().0;
        boa_engine::context::time::JsInstant::new(elapsed.as_secs(), elapsed.subsec_nanos())
    }

    fn system_time_millis(&self) -> i64 {
        self.epoch_millis(self.now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_before_the_epoch_is_negative() {
        assert_eq!(
            epoch_millis(UNIX_EPOCH - Duration::from_millis(1500)),
            -1500
        );
        assert_eq!(epoch_millis(UNIX_EPOCH + Duration::from_millis(1500)), 1500);
    }

    #[test]
    fn a_clone_shares_the_time() {
        let mut clock = Clock::default();
        let shared = clock.clone();
        clock.advance(Duration::from_millis(1500));
        assert_eq!(shared.now().since_start(), Duration::from_millis(1500));
        assert_eq!(
            boa_engine::context::Clock::system_time_millis(&shared),
            clock.epoch_millis(Timestamp::default()) + 1500
        );
    }
}

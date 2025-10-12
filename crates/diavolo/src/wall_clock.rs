//! The real time, as the host tells it.

use std::time::SystemTime;

/// Where a dialogue gets the real time from, given by the host in its
/// [`Engine`](crate::Engine).
///
/// A dialogue's time is not the real time: it only moves as the host advances it (see
/// [`Runner::advance_time`](crate::Runner::advance_time)). The real time only places it: a
/// dialogue reads it once, when it starts, as the date its time starts at. JavaScript sees
/// the dialogue's time as dates from there (`Date.now()`, `Temporal.Now`,
/// `lines.<id>.selected_at`).
///
/// [`SystemClock`] is the default. Any `Fn() -> SystemTime` is one too, e.g. a fixed time
/// for tests: `|| SystemTime::UNIX_EPOCH`.
pub trait WallClock: Send + Sync {
    /// The real time now.
    fn now(&self) -> SystemTime;
}

impl<F: Fn() -> SystemTime + Send + Sync> WallClock for F {
    fn now(&self) -> SystemTime {
        self()
    }
}

/// The system's clock. Also reads the time on the web (`wasm32-unknown-unknown`), where
/// `std`'s `SystemTime::now` panics, from JavaScript's `Date`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl WallClock for SystemClock {
    fn now(&self) -> SystemTime {
        let since_epoch = web_time::SystemTime::now()
            .duration_since(web_time::SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        SystemTime::UNIX_EPOCH + since_epoch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_system_clock_reads_the_system_time() {
        let before = SystemTime::now();
        let now = SystemClock.now();
        let after = SystemTime::now();
        // web_time may read with less precision than std.
        assert!(before.checked_sub(Duration::from_millis(1)).unwrap() <= now && now <= after);
    }

    #[test]
    fn a_closure_is_a_wall_clock() {
        let clock = || SystemTime::UNIX_EPOCH;
        assert_eq!(WallClock::now(&clock), SystemTime::UNIX_EPOCH);
    }
}

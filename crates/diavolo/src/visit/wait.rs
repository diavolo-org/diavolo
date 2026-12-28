use super::impl_visit;
use crate::clock::Timestamp;
use crate::playback::Playback;
use crate::saved::{Broken, SavedWait, Times};
use dialogue::Wait;

use std::time::Duration;

/// A visit to a `wait` line, which ends by itself.
#[derive(Debug)]
pub(crate) struct WaitVisit {
    visited_at: Timestamp,
    wait: Wait,
    /// The time fast forward was held during the wait, but for the stretch that is still on.
    total_fast_forward: Duration,
}

impl_visit!(WaitVisit, Wait);

impl WaitVisit {
    pub(crate) fn new(wait: Wait, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            wait,
            total_fast_forward: Duration::ZERO,
        }
    }

    pub(crate) fn commit_fast_forward(&mut self, elapsed: Duration) {
        self.total_fast_forward += elapsed;
    }

    pub(crate) fn save(&self) -> SavedWait {
        SavedWait {
            visited_at: self.visited_at.since_start(),
            wait: self.wait.as_duration(),
            total_fast_forward: self.total_fast_forward,
        }
    }

    pub(crate) fn restore(saved: &SavedWait, times: Times) -> Result<Self, Broken> {
        Ok(Self {
            visited_at: times.timestamp(saved.visited_at)?,
            wait: Wait::new(saved.wait).map_err(|_| Broken("a wait in it is too short"))?,
            total_fast_forward: times.duration(saved.total_fast_forward)?,
        })
    }

    /// When the wait ends, if fast forward stays as `playback` has it. Time in fast forward
    /// counts `factor` times, as it does for typing.
    ///
    /// However large `factor` is, the wait takes [`Wait::MIN`], so that a loop of waits always
    /// takes time.
    pub(crate) fn ends_at(&self, playback: &Playback, factor: f32) -> Timestamp {
        let duration = self.wait.as_duration();
        let since = playback.fast_forward_since();
        if since.is_none() && self.total_fast_forward.is_zero() {
            return self.visited_at.after(duration);
        }

        let factor = f64::from(factor);
        // What is left when the stretch of fast forward still on began, or else in all.
        let normal = since.map_or(Duration::ZERO, |since| since.since(self.visited_at));
        let left = duration.as_secs_f64()
            - normal.as_secs_f64()
            - self.total_fast_forward.as_secs_f64() * (factor - 1.0);
        let left = if since.is_some() { left / factor } else { left };
        let left = Duration::try_from_secs_f64(left.max(0.0)).unwrap_or(duration);
        self.visited_at.after((normal + left).max(Wait::MIN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> Timestamp {
        Timestamp::default().after(Duration::from_millis(millis))
    }

    #[test]
    fn fast_forward_shortens_the_wait() {
        let wait = Wait::new(Duration::from_secs(4)).unwrap();
        let mut visit = WaitVisit::new(wait, at(1000));
        let mut playback = Playback::default();
        assert_eq!(visit.ends_at(&playback, 2.0), at(5000));

        // After 1 second, the 3 that are left take half as long.
        playback.enter_fast_forward(at(2000));
        assert_eq!(visit.ends_at(&playback, 2.0), at(3500));
        // Released after 1 second, which counted twice: 1 is left.
        playback.release_fast_forward();
        visit.commit_fast_forward(Duration::from_secs(1));
        assert_eq!(visit.ends_at(&playback, 2.0), at(4000));
        // Held again, for the second half of it.
        playback.enter_fast_forward(at(3500));
        assert_eq!(visit.ends_at(&playback, 2.0), at(3750));
    }

    #[test]
    fn a_wait_always_takes_time() {
        let wait = Wait::new(Wait::MIN).unwrap();
        let visit = WaitVisit::new(wait, at(1000));
        let mut playback = Playback::default();
        playback.enter_fast_forward(at(1000));
        assert_eq!(visit.ends_at(&playback, f32::MAX), at(1001));
    }
}

use crate::clock::Timestamp;

/// Whether the player holds fast forward, and since when it has counted.
///
/// While it is on, the time it is held speeds the visited message's typing up. That time is
/// committed to the message when fast forward is released or the dialogue moves on, and
/// counting starts again from then.
#[derive(Debug, Default)]
pub(crate) struct FastForward {
    /// When fast forward was entered, or when the time held so far was last committed.
    since: Option<Timestamp>,
}

impl FastForward {
    pub(crate) fn is_on(&self) -> bool {
        self.since.is_some()
    }

    /// Since when fast forward has counted, `None` while it is off.
    pub(crate) fn since(&self) -> Option<Timestamp> {
        self.since
    }

    /// Turns fast forward on at `now`. It changes nothing if it is on already.
    pub(crate) fn enter(&mut self, now: Timestamp) {
        self.since.get_or_insert(now);
    }

    /// Keeps fast forward on but counts it from `now`, returning since when it had counted.
    /// `None`, and nothing changes, while it is off.
    pub(crate) fn restart(&mut self, now: Timestamp) -> Option<Timestamp> {
        self.since
            .as_mut()
            .map(|since| std::mem::replace(since, now))
    }

    /// Turns fast forward off, returning since when it had counted, `None` if it was off.
    pub(crate) fn release(&mut self) -> Option<Timestamp> {
        self.since.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(secs: u64) -> Timestamp {
        Timestamp::default().after(Duration::from_secs(secs))
    }

    #[test]
    fn restarts_and_releases() {
        let mut fast_forward = FastForward::default();
        assert_eq!(fast_forward.restart(at(1)), None);
        assert!(!fast_forward.is_on(), "restarting does not turn it on");

        fast_forward.enter(at(1));
        fast_forward.enter(at(2));
        assert_eq!(
            fast_forward.since(),
            Some(at(1)),
            "entering again changes nothing"
        );

        assert_eq!(fast_forward.restart(at(3)), Some(at(1)));
        assert_eq!(fast_forward.since(), Some(at(3)));

        assert_eq!(fast_forward.release(), Some(at(3)));
        assert!(!fast_forward.is_on());
        assert_eq!(fast_forward.release(), None);
    }
}

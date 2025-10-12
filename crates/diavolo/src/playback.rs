use crate::clock::Timestamp;

/// How the player has the dialogue played: for now, whether they hold fast forward.
///
/// While fast forward is on, the time it is held speeds the visited message's typing up.
/// That time is committed to the message when fast forward is released or the dialogue moves
/// on, and counting starts again from then.
#[derive(Debug, Default)]
pub(crate) struct Playback {
    /// While fast forward is on: when it was entered, or when the time held so far was last
    /// committed.
    fast_forward: Option<Timestamp>,
}

impl Playback {
    pub(crate) fn is_fast_forward(&self) -> bool {
        self.fast_forward.is_some()
    }

    /// Since when fast forward has counted, `None` while it is off.
    pub(crate) fn fast_forward_since(&self) -> Option<Timestamp> {
        self.fast_forward
    }

    /// Turns fast forward on at `now`. It changes nothing if it is on already.
    pub(crate) fn enter_fast_forward(&mut self, now: Timestamp) {
        self.fast_forward.get_or_insert(now);
    }

    /// Keeps fast forward on but counts it from `now`, returning since when it had counted.
    /// `None`, and nothing changes, while it is off.
    pub(crate) fn restart_fast_forward(&mut self, now: Timestamp) -> Option<Timestamp> {
        self.fast_forward
            .as_mut()
            .map(|since| std::mem::replace(since, now))
    }

    /// Turns fast forward off, returning since when it had counted, `None` if it was off.
    pub(crate) fn release_fast_forward(&mut self) -> Option<Timestamp> {
        self.fast_forward.take()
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
    fn fast_forward_restarts_and_releases() {
        let mut playback = Playback::default();
        assert_eq!(playback.restart_fast_forward(at(1)), None);
        assert!(
            !playback.is_fast_forward(),
            "restarting does not turn it on"
        );

        playback.enter_fast_forward(at(1));
        playback.enter_fast_forward(at(2));
        assert_eq!(
            playback.fast_forward_since(),
            Some(at(1)),
            "entering again changes nothing"
        );

        assert_eq!(playback.restart_fast_forward(at(3)), Some(at(1)));
        assert_eq!(playback.fast_forward_since(), Some(at(3)));

        assert_eq!(playback.release_fast_forward(), Some(at(3)));
        assert!(!playback.is_fast_forward());
        assert_eq!(playback.release_fast_forward(), None);
    }
}

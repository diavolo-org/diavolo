pub(super) mod config;

use crate::wall_clock::{SystemClock, WallClock};
use config::Config;
use std::fmt;
use std::sync::Arc;

/// The settings shared by the dialogues it runs, and the clock they read the real time from.
/// Cheap to clone.
///
/// Its [`Config`] and [`WallClock`] are fixed when it is made: build the config first, then
/// make the engine with [`Engine::new`] (or `Engine::from(config)`), or with
/// [`Engine::with_wall_clock`] to give the real time yourself. To change them, make a new
/// engine.
///
/// It holds its config in an [`Arc`], not an `Rc`: a [`Runner`](crate::Runner) is `!Send`,
/// but the engine itself is `Send + Sync`, so a host can keep one engine and share it across
/// threads (as a Bevy resource, say) while each runner stays on its own thread.
#[derive(Debug, Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

struct Shared {
    config: Config,
    wall_clock: Box<dyn WallClock>,
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

// The engine must stay shareable across threads: see the type's docs.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Engine>();
};

impl Engine {
    /// An engine with the settings of `config`, reading the real time from the system's
    /// clock ([`SystemClock`]).
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self::with_wall_clock(config, SystemClock)
    }

    /// An engine with the settings of `config`, reading the real time from `wall_clock`: the
    /// host's own time, or a fixed one for tests (`|| SystemTime::UNIX_EPOCH`).
    #[must_use]
    pub fn with_wall_clock(config: Config, wall_clock: impl WallClock + 'static) -> Self {
        Self {
            shared: Arc::new(Shared {
                config,
                wall_clock: Box::new(wall_clock),
            }),
        }
    }

    /// The settings of this engine.
    pub fn config(&self) -> &Config {
        &self.shared.config
    }

    /// Where the dialogues of this engine read the real time from.
    pub fn wall_clock(&self) -> &dyn WallClock {
        &*self.shared.wall_clock
    }

    /// Whether `self` and `other` are clones of the same engine, so share one config and
    /// one wall clock.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }
}

impl From<Config> for Engine {
    fn from(config: Config) -> Self {
        Self::new(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_one_config() {
        let engine = Engine::default();
        assert!(engine.ptr_eq(&engine.clone()));
        assert!(!engine.ptr_eq(&Engine::default()));
    }

    #[test]
    fn a_given_wall_clock_is_read() {
        let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(42);
        let engine = Engine::with_wall_clock(Config::default(), move || at);
        assert_eq!(engine.wall_clock().now(), at);
    }

    #[test]
    fn from_config_keeps_it() {
        let engine = Engine::from(Config::new("ja".parse().unwrap()));
        assert_eq!(engine.config().language().as_str(), "ja");
    }
}

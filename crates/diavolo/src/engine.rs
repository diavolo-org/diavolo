pub(super) mod config;

use config::Config;
use std::sync::Arc;

/// The settings shared by the dialogues it runs. Cheap to clone.
///
/// Its [`Config`] is fixed when it is made: build the config first, then make the engine
/// with [`Engine::new`] (or `Engine::from(config)`). To change the settings, make a new
/// engine.
///
/// It holds its config in an [`Arc`], not an `Rc`: a [`Runner`](crate::Runner) is `!Send`,
/// but the engine itself is `Send + Sync`, so a host can keep one engine and share it across
/// threads (as a Bevy resource, say) while each runner stays on its own thread.
#[derive(Debug, Default, Clone)]
pub struct Engine {
    config: Arc<Config>,
}

// The engine must stay shareable across threads: see the type's docs.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Engine>();
};

impl Engine {
    /// An engine with the settings of `config`.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config: Arc::new(config),
        }
    }

    /// The settings of this engine.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Whether `self` and `other` are clones of the same engine, so share one config.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.config, &other.config)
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
    fn from_config_keeps_it() {
        let engine = Engine::from(Config::new("ja".parse().unwrap()));
        assert_eq!(engine.config().language().as_str(), "ja");
    }
}

pub(super) mod config;

use config::Config;
use std::sync::Arc;

/// The settings shared by the dialogues it runs. Cheap to clone.
///
/// Its [`Config`] is fixed when it is made: build the config first, then make the engine
/// with [`Engine::with_config`]. To change the settings, make a new engine.
#[derive(Debug, Default, Clone)]
pub struct Engine {
    inner: Arc<EngineInner>,
}

impl Engine {
    pub fn with_config(config: Config) -> Self {
        Self {
            inner: Arc::new(EngineInner { config }),
        }
    }

    pub fn config(&self) -> &Config {
        self.inner.config()
    }
}

#[derive(Debug, Default)]
struct EngineInner {
    config: Config,
}

impl EngineInner {
    pub(crate) fn config(&self) -> &Config {
        &self.config
    }
}

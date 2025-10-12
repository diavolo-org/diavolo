mod typing;

pub(crate) use typing::TextMetrics;
pub use typing::{CharsPerSecond, TypingConfig};

use language_tags::LanguageTag;
use std::fmt;

/// The settings of an [`Engine`](crate::Engine): the language of the texts and how fast
/// messages are typed.
#[derive(Debug, Clone)]
pub struct Config {
    language: LanguageTag,
    typing: TypingConfig,
}

impl Default for Config {
    /// English, with the default [`TypingConfig`].
    fn default() -> Self {
        Self::new(LanguageTag::parse("en").unwrap())
    }
}

impl Config {
    /// A config for `language`, with the default [`TypingConfig`].
    pub fn new(language: LanguageTag) -> Self {
        Self {
            language,
            typing: TypingConfig::default(),
        }
    }

    /// The language whose texts are shown, from texts given in several languages.
    pub fn language(&self) -> &LanguageTag {
        &self.language
    }

    pub fn set_language(&mut self, language: LanguageTag) {
        self.language = language;
    }

    pub fn typing(&self) -> &TypingConfig {
        &self.typing
    }

    pub fn typing_mut(&mut self) -> &mut TypingConfig {
        &mut self.typing
    }
}

/// A value out of the range a setting accepts.
#[derive(Debug, Clone, PartialEq)]
pub struct InvalidConfigValue {
    name: &'static str,
    value: f32,
}

impl InvalidConfigValue {
    /// `value` if it is finite and `in_range`.
    fn check(name: &'static str, value: f32, in_range: bool) -> Result<f32, Self> {
        if value.is_finite() && in_range {
            Ok(value)
        } else {
            Err(Self { name, value })
        }
    }

    /// The name of the setting.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The value that was given.
    pub fn value(&self) -> f32 {
        self.value
    }
}

impl fmt::Display for InvalidConfigValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid value for {}: {}", self.name, self.value)
    }
}

impl std::error::Error for InvalidConfigValue {}

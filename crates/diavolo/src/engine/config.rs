use language_tags::LanguageTag;
use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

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

/// How fast messages are typed.
///
/// A message is typed at the speed of its language ([`TypingConfig::speed_for`]), adjusted to
/// the kind of characters in it when [`TypingConfig::auto_adjust`] is on, times
/// [`TypingConfig::speed_factor`] and the line's own `speed` option.
#[derive(Debug, Clone)]
pub struct TypingConfig {
    default_speed: CharsPerSecond,
    language_speeds: HashMap<LanguageTag, CharsPerSecond>,
    speed_factor: f32,
    fast_forward_factor: f32,
    start_delay: Duration,
    auto_adjust: bool,
}

impl Default for TypingConfig {
    fn default() -> Self {
        let language_speeds = [
            ("en", 30.0),
            ("es", 28.0),
            ("fr", 28.0),
            ("de", 28.0),
            ("it", 28.0),
            ("ja", 20.0),
            ("ko", 18.0),
            ("zh-CN", 15.0),
            ("zh-TW", 15.0),
            ("ru", 25.0),
        ]
        .into_iter()
        .map(|(lang, speed)| {
            (
                LanguageTag::parse(lang).unwrap(),
                CharsPerSecond::new(speed).unwrap(),
            )
        })
        .collect();

        Self {
            default_speed: CharsPerSecond::new(25.0).unwrap(),
            language_speeds,
            speed_factor: 1.0,
            fast_forward_factor: 2.0,
            start_delay: Duration::from_millis(300),
            auto_adjust: true,
        }
    }
}

impl TypingConfig {
    /// The speed of `language`.
    ///
    /// Without a speed set for `language` itself, the speed of the language with its last
    /// subtag removed is used, and so on (`ja-JP` uses the speed of `ja`, `zh-Hant-TW` that of
    /// `zh-Hant` or else `zh`). Without any, [`TypingConfig::default_speed`].
    pub fn speed_for(&self, language: &LanguageTag) -> CharsPerSecond {
        let mut tag = language.as_str();
        loop {
            let speed = LanguageTag::parse(tag)
                .ok()
                .and_then(|tag| self.language_speeds.get(&tag));
            if let Some(speed) = speed {
                return *speed;
            }
            match tag.rfind('-') {
                Some(end) => tag = &tag[..end],
                None => return self.default_speed,
            }
        }
    }

    /// Sets the speed of `language`, and of the languages that fall back to it (see
    /// [`TypingConfig::speed_for`]).
    pub fn set_language_speed(&mut self, language: LanguageTag, speed: CharsPerSecond) {
        self.language_speeds.insert(language, speed);
    }

    /// The speed of languages without a speed of their own. 25 characters per second by
    /// default.
    pub fn default_speed(&self) -> CharsPerSecond {
        self.default_speed
    }

    pub fn set_default_speed(&mut self, speed: CharsPerSecond) {
        self.default_speed = speed;
    }

    /// The factor every speed is multiplied by, e.g. for a text speed setting. `1.0` by
    /// default.
    pub fn speed_factor(&self) -> f32 {
        self.speed_factor
    }

    /// Sets [`TypingConfig::speed_factor`]. It must be finite and greater than 0.
    pub fn set_speed_factor(&mut self, factor: f32) -> Result<(), InvalidConfigValue> {
        self.speed_factor = InvalidConfigValue::check("speed_factor", factor, factor > 0.0)?;
        Ok(())
    }

    /// How many times faster messages are typed while fast-forwarding. `2.0` by default.
    pub fn fast_forward_factor(&self) -> f32 {
        self.fast_forward_factor
    }

    /// Sets [`TypingConfig::fast_forward_factor`]. It must be finite and at least 1.
    pub fn set_fast_forward_factor(&mut self, factor: f32) -> Result<(), InvalidConfigValue> {
        self.fast_forward_factor =
            InvalidConfigValue::check("fast_forward_factor", factor, factor >= 1.0)?;
        Ok(())
    }

    /// How long a message waits before it starts typing. 300 ms by default.
    pub fn start_delay(&self) -> Duration {
        self.start_delay
    }

    pub fn set_start_delay(&mut self, delay: Duration) {
        self.start_delay = delay;
    }

    /// Whether the speed is adjusted to the kind of characters in a message: kana and
    /// especially kanji are typed slower than ASCII letters. On by default.
    pub fn auto_adjust(&self) -> bool {
        self.auto_adjust
    }

    pub fn set_auto_adjust(&mut self, enabled: bool) {
        self.auto_adjust = enabled;
    }

    /// The characters per second to type `text` of `language` at, for a line whose `speed`
    /// option is `line_factor`.
    pub(crate) fn chars_per_second(
        &self,
        text: &str,
        language: &LanguageTag,
        line_factor: f32,
    ) -> f32 {
        let complexity = if self.auto_adjust {
            complexity(text)
        } else {
            1.0
        };
        self.speed_for(language).get() * complexity * self.speed_factor * line_factor
    }
}

/// The factor for the kind of characters in `text`, from 0.6 (all kanji) to 1.0 (all ASCII
/// letters and digits).
fn complexity(text: &str) -> f32 {
    let total = text.chars().count();
    if total == 0 {
        return 1.0;
    }
    let weights: f32 = text
        .chars()
        .map(|ch| match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' => 1.0,
            // Hiragana and katakana.
            '\u{3040}'..='\u{30FF}' => 0.8,
            // CJK unified ideographs.
            '\u{4E00}'..='\u{9FFF}' => 0.6,
            _ => 0.9,
        })
        .sum();
    weights / total as f32
}

/// A typing speed in characters per second: finite and greater than 0.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct CharsPerSecond(f32);

impl CharsPerSecond {
    pub fn new(chars_per_second: f32) -> Result<Self, InvalidConfigValue> {
        let value = InvalidConfigValue::check(
            "chars_per_second",
            chars_per_second,
            chars_per_second > 0.0,
        )?;
        Ok(Self(value))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

impl TryFrom<f32> for CharsPerSecond {
    type Error = InvalidConfigValue;

    fn try_from(chars_per_second: f32) -> Result<Self, Self::Error> {
        Self::new(chars_per_second)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    #[test]
    fn speed_for_falls_back_to_shorter_tags() {
        let typing = TypingConfig::default();
        assert_eq!(typing.speed_for(&tag("ja")).get(), 20.0);
        assert_eq!(typing.speed_for(&tag("ja-JP")).get(), 20.0);
        assert_eq!(typing.speed_for(&tag("zh-TW")).get(), 15.0);
        assert_eq!(typing.speed_for(&tag("en-a-bbb-x-ccc")).get(), 30.0);
    }

    #[test]
    fn speed_for_uses_default_speed_without_a_match() {
        let mut typing = TypingConfig::default();
        assert_eq!(typing.speed_for(&tag("zh")).get(), 25.0);
        assert_eq!(typing.speed_for(&tag("fi")).get(), 25.0);

        typing.set_default_speed(CharsPerSecond::new(10.0).unwrap());
        assert_eq!(typing.speed_for(&tag("fi")).get(), 10.0);
    }

    #[test]
    fn set_language_speed_applies_to_more_specific_tags() {
        let mut typing = TypingConfig::default();
        typing.set_language_speed(tag("zh"), CharsPerSecond::new(12.0).unwrap());
        assert_eq!(typing.speed_for(&tag("zh-Hant-HK")).get(), 12.0);
        // A more specific speed still wins.
        assert_eq!(typing.speed_for(&tag("zh-TW")).get(), 15.0);
    }

    #[test]
    fn chars_per_second_multiplies_every_factor() {
        let mut typing = TypingConfig::default();
        typing.set_auto_adjust(false);
        assert_eq!(typing.chars_per_second("漢字", &tag("en"), 1.0), 30.0);

        typing.set_speed_factor(2.0).unwrap();
        assert_eq!(typing.chars_per_second("abc", &tag("en"), 1.0), 60.0);
        assert_eq!(typing.chars_per_second("abc", &tag("en"), 0.5), 30.0);
    }

    #[test]
    fn chars_per_second_adjusts_to_the_characters() {
        let typing = TypingConfig::default();
        assert_eq!(typing.chars_per_second("abc", &tag("en"), 1.0), 30.0);
        assert_eq!(typing.chars_per_second("漢字", &tag("en"), 1.0), 30.0 * 0.6);
        assert_eq!(typing.chars_per_second("", &tag("en"), 1.0), 30.0);
    }

    #[test]
    fn invalid_values_are_rejected() {
        let mut typing = TypingConfig::default();
        for value in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(typing.set_speed_factor(value).is_err(), "{value}");
            assert!(CharsPerSecond::new(value).is_err(), "{value}");
        }
        assert!(typing.set_fast_forward_factor(0.5).is_err());
        assert!(typing.set_fast_forward_factor(1.0).is_ok());

        let error = typing.set_speed_factor(-1.0).unwrap_err();
        assert_eq!(error.name(), "speed_factor");
        assert_eq!(error.to_string(), "invalid value for speed_factor: -1");
        // Rejected values change nothing.
        assert_eq!(typing.speed_factor(), 1.0);
    }
}

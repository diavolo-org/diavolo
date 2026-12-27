mod pattern;

pub use pattern::{ParsePatternError, Pattern};

use super::message::{Message, MessageOptions};
use crate::dialogue::de::strict;
use crate::dialogue::line::JsExpression;
use crate::dialogue::texts::Texts;

use serde::{Deserialize, Serialize};
use std::fmt;

/// An `input` line: a message followed by a question the player answers with a text.
///
/// ```yaml
/// input: Who are you?   # message.texts
/// owner: 1              # message.owner
/// options:
///   max_length: 12      # options.max_length
///   message:            # message.options
///     speed: 1.0
/// ```
///
/// As a [`Confirm`](super::Confirm)'s, the message's own options are written under
/// `options.message`, but are kept in [`Message::options`].
///
/// `options` is `None` when it was not written, so that the line serializes back the same way.
/// Equality ignores that: no options are the same as empty ones.
#[derive(Debug, Clone)]
pub struct Input {
    pub message: Message,
    pub options: Option<InputOptions>,
}

impl Input {
    /// Sets the line's `options`, as [`Line`](crate::Line) reads them: `options.message` goes
    /// to [`Message::options`], the rest to [`Input::options`].
    pub(in crate::dialogue::line) fn set_options(&mut self, options: InputLineOptions) {
        let InputLineOptions { options, message } = options;
        self.message.options = message;
        self.options = Some(options);
    }

    /// The value of the line's `options` key, as [`Line`](crate::Line) writes it: the reverse
    /// of [`Input::set_options`]. `None` when neither part has anything.
    pub(in crate::dialogue::line) fn options_to_write(&self) -> Option<impl Serialize + '_> {
        #[derive(Serialize)]
        struct Options<'a> {
            #[serde(flatten)]
            options: Option<&'a InputOptions>,
            #[serde(skip_serializing_if = "Option::is_none")]
            message: Option<&'a MessageOptions>,
        }

        (self.options.is_some() || self.message.options.is_some()).then_some(Options {
            options: self.options.as_ref(),
            message: self.message.options.as_ref(),
        })
    }
}

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        let empty = InputOptions::default();
        self.message == other.message
            && self.options.as_ref().unwrap_or(&empty) == other.options.as_ref().unwrap_or(&empty)
    }
}

/// The `options` of an `input` line, but for `options.message`, which goes to
/// [`Message::options`]. Each is as written: the methods give what holds without it.
#[derive(Debug, Default, PartialEq, Clone, Serialize)]
pub struct InputOptions {
    /// What the field starts with. It is not checked until it is submitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial: Option<Texts>,
    /// What is expected, to show by the field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<Texts>,
    /// Answers the host may offer. Any other is taken too. Empty when not written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<Texts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<Keyboard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalize: Option<Normalization>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    /// What the whole answer has to match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Pattern>,
    /// An expression evaluated when the player submits, with the answer as `self.value`:
    /// `false` refuses it, `true` takes it. Any other value is an error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid: Option<JsExpression>,
}

impl InputOptions {
    /// The least length without `min_length`: an empty answer is refused.
    pub const DEFAULT_MIN_LENGTH: usize = 1;

    /// Whether whitespace around the answer is removed: `trim`, or `true` without it.
    pub fn trim(&self) -> bool {
        self.trim.unwrap_or(true)
    }

    /// `min_length`, or [`InputOptions::DEFAULT_MIN_LENGTH`] without it.
    pub fn min_length(&self) -> usize {
        self.min_length.unwrap_or(Self::DEFAULT_MIN_LENGTH)
    }

    fn check(&self) -> Result<(), InputOptionsError> {
        let min = self.min_length();
        match self.max_length {
            Some(0) => Err(InputOptionsError::ZeroMaxLength),
            Some(max) if min > max => Err(InputOptionsError::MinLengthAboveMaxLength { min, max }),
            _ => Ok(()),
        }
    }
}

/// The on-screen keyboard that suits an answer (`options.keyboard`), by the names of HTML's
/// `inputmode`. It is a hint to the host, and checks nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Keyboard {
    /// The usual keyboard of the player's language.
    #[default]
    Text,
    /// Digits, such as a code. Often without a minus sign.
    Numeric,
    /// Numbers with a decimal separator.
    Decimal,
    /// Digits, `*` and `#`.
    Tel,
    /// Text with `@` at hand.
    Email,
    /// Text with `/` and `.` at hand.
    Url,
}

impl Keyboard {
    /// The name it is written with, which is the value of HTML's `inputmode`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Keyboard::Text => "text",
            Keyboard::Numeric => "numeric",
            Keyboard::Decimal => "decimal",
            Keyboard::Tel => "tel",
            Keyboard::Email => "email",
            Keyboard::Url => "url",
        }
    }
}

impl fmt::Display for Keyboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The Unicode form an answer is brought into (`options.normalize`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Normalization {
    /// Characters that look the same are the same, however they were typed.
    #[default]
    Nfc,
    /// Also makes full-width letters and digits half-width, and half-width kana full-width.
    /// It changes other characters too, so it is for codes and numbers, not for names.
    Nfkc,
}

/// Why an input's `options` contradict themselves.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InputOptionsError {
    /// `max_length` is 0, so nothing could be answered.
    #[error("'max_length' must be at least 1")]
    ZeroMaxLength,
    /// `min_length` is above `max_length`, so no answer could be taken.
    #[error("'min_length' ({min}) must not be above 'max_length' ({max})")]
    MinLengthAboveMaxLength { min: usize, max: usize },
    /// `suggestions` is written with nothing in it.
    #[error("'suggestions' must not be empty: leave it out instead")]
    EmptySuggestions,
}

/// The `options` of an `input` line as written, which [`Input::set_options`] splits.
#[derive(Debug)]
pub(in crate::dialogue::line) struct InputLineOptions {
    options: InputOptions,
    message: Option<MessageOptions>,
}

impl<'de> Deserialize<'de> for InputLineOptions {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default, deserialize_with = "strict::some")]
            initial: Option<Texts>,
            #[serde(default, deserialize_with = "strict::some")]
            hint: Option<Texts>,
            #[serde(default, deserialize_with = "strict::some")]
            suggestions: Option<Vec<Texts>>,
            #[serde(default, deserialize_with = "strict::some")]
            keyboard: Option<Keyboard>,
            #[serde(default, deserialize_with = "strict::some")]
            trim: Option<bool>,
            #[serde(default, deserialize_with = "strict::some")]
            normalize: Option<Normalization>,
            #[serde(default, deserialize_with = "strict::some")]
            min_length: Option<usize>,
            #[serde(default, deserialize_with = "strict::some")]
            max_length: Option<usize>,
            #[serde(default, deserialize_with = "strict::some")]
            pattern: Option<Pattern>,
            #[serde(default, deserialize_with = "strict::some")]
            valid: Option<JsExpression>,
            #[serde(default, deserialize_with = "strict::some")]
            message: Option<MessageOptions>,
        }

        let raw = Raw::deserialize(deserializer)?;
        if raw.suggestions.as_ref().is_some_and(Vec::is_empty) {
            return Err(serde::de::Error::custom(
                InputOptionsError::EmptySuggestions,
            ));
        }
        let options = InputOptions {
            initial: raw.initial,
            hint: raw.hint,
            suggestions: raw.suggestions.unwrap_or_default(),
            keyboard: raw.keyboard,
            trim: raw.trim,
            normalize: raw.normalize,
            min_length: raw.min_length,
            max_length: raw.max_length,
            pattern: raw.pattern,
            valid: raw.valid,
        };
        options.check().map_err(serde::de::Error::custom)?;
        Ok(Self {
            options,
            message: raw.message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::line::{Line, LineType};

    fn input(raw_line: &str) -> Input {
        let line: Line = serde_yaml::from_str(raw_line).unwrap();
        let LineType::Input(input) = line.r#type else {
            panic!("not an input: {raw_line}")
        };
        *input
    }

    #[test]
    fn round_trips() {
        for raw_line in [
            "input: Name?\n",
            "input: Name?\noptions: {}\n",
            "input: Name?\noptions:\n  message:\n    speed: 1.0\n",
            r#"
id: code
input:
  en: Code?
owner: 1
options:
  initial: ${last}
  hint:
    en: Four digits
  suggestions:
  - '0000'
  - en: a
  keyboard: numeric
  trim: false
  normalize: nfkc
  min_length: 0
  max_length: 4
  pattern: '[0-9]{4}'
  valid: self.value !== last
  message:
    speed: 1.0
"#
            .trim_start(),
        ] {
            let line: Line = serde_yaml::from_str(raw_line).unwrap();
            assert_eq!(serde_yaml::to_string(&line).unwrap(), raw_line);
        }
    }

    #[test]
    fn equality_ignores_how_absent_options_are_written() {
        assert_eq!(input("input: a"), input("input: a\noptions: {}"));
        assert_ne!(
            input("input: a"),
            input("input: a\noptions:\n  trim: false")
        );
    }

    #[test]
    fn options_that_contradict_themselves_are_rejected() {
        for (options, expected) in [
            ("max_length: 0", "'max_length' must be at least 1"),
            (
                "min_length: 3\n  max_length: 2",
                "'min_length' (3) must not be above 'max_length' (2)",
            ),
            ("suggestions: []", "'suggestions' must not be empty"),
            ("keyboard: phone", "unknown variant `phone`"),
            ("normalize: nfd", "unknown variant `nfd`"),
            ("pattern: '(a'", "pattern"),
            ("hint:", "must have a value"),
            ("maxlength: 1", "unknown field `maxlength`"),
        ] {
            // Before and after the key of the line's kind.
            for raw_line in [
                format!("input: a\noptions:\n  {options}\n"),
                format!("options:\n  {options}\ninput: a\n"),
            ] {
                let error = serde_yaml::from_str::<Line>(&raw_line).unwrap_err();
                let error = error.to_string();
                assert!(error.contains(expected), "{raw_line}: {error}");
            }
        }
    }

    #[test]
    fn keyboards_are_named_as_written() {
        for keyboard in [
            Keyboard::Text,
            Keyboard::Numeric,
            Keyboard::Decimal,
            Keyboard::Tel,
            Keyboard::Email,
            Keyboard::Url,
        ] {
            let read: Keyboard = serde_yaml::from_str(keyboard.as_str()).unwrap();
            assert_eq!(read, keyboard);
        }
    }
}

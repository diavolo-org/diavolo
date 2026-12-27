//! What an answer to an `input` line has to be, checked without running any script.

use dialogue::{InputOptions, Normalization, Pattern, find_hidden_in_name};
use icu_normalizer::ComposingNormalizerBorrowed;
use unicode_segmentation::UnicodeSegmentation;

/// Why an answer to an `input` line was refused. The question stays open, and the host words
/// the reason itself, or shows the line's hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[non_exhaustive]
pub enum InputRefusal {
    /// It holds a line break, another control character, or a character that changes how text
    /// is read without being seen (a bidirectional control, U+FEFF).
    #[error("the answer holds a character it may not")]
    Characters,
    /// It has fewer characters than [`InputView::min_length`](crate::InputView::min_length):
    /// without that option, it is empty.
    #[error("the answer is too short")]
    TooShort,
    /// It has more characters than [`InputView::max_length`](crate::InputView::max_length).
    #[error("the answer is too long")]
    TooLong,
    /// It does not match the line's `pattern`.
    #[error("the answer does not match the pattern")]
    Pattern,
    /// The line's `valid` gave `false`.
    #[error("the answer is not valid")]
    Valid,
}

/// The options of an `input` line that say which answers it takes, but for `valid`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InputRules {
    trim: bool,
    normalize: Normalization,
    pub(crate) min_length: usize,
    pub(crate) max_length: Option<usize>,
    pattern: Option<Pattern>,
}

impl InputRules {
    pub(crate) fn new(options: &InputOptions) -> Self {
        Self {
            trim: options.trim(),
            normalize: options.normalize.unwrap_or_default(),
            min_length: options.min_length(),
            max_length: options.max_length,
            pattern: options.pattern.clone(),
        }
    }

    /// The answer `text` gives, normalized and trimmed, or the first reason it is refused.
    pub(crate) fn check(&self, text: &str) -> Result<String, InputRefusal> {
        // An answer is one line, as a name is; these separate lines too, but are no controls.
        if find_hidden_in_name(text).is_some() || text.contains(['\u{2028}', '\u{2029}']) {
            return Err(InputRefusal::Characters);
        }

        let normalizer = match self.normalize {
            Normalization::Nfc => ComposingNormalizerBorrowed::new_nfc(),
            Normalization::Nfkc => ComposingNormalizerBorrowed::new_nfkc(),
        };
        let normalized = normalizer.normalize(text);
        // Trimmed last, as normalizing can make a space of another character.
        let answer = if self.trim {
            normalized.trim()
        } else {
            &normalized
        };

        // Characters as the player sees them: one may be several code points.
        let length = answer.graphemes(true).count();
        if length < self.min_length {
            return Err(InputRefusal::TooShort);
        }
        if self.max_length.is_some_and(|max| length > max) {
            return Err(InputRefusal::TooLong);
        }
        // An empty answer is only taken when the question may be left unanswered.
        if !answer.is_empty()
            && let Some(pattern) = &self.pattern
            && !pattern.matches(answer)
        {
            return Err(InputRefusal::Pattern);
        }
        Ok(answer.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(options: InputOptions, text: &str) -> Result<String, InputRefusal> {
        InputRules::new(&options).check(text)
    }

    #[test]
    fn an_answer_is_one_line_without_hidden_characters() {
        for text in [
            "a\nb",
            "a\n",
            "a\tb",
            "\0",
            "a\u{202E}b",
            "\u{FEFF}a",
            "a\u{2028}b",
        ] {
            let checked = check(InputOptions::default(), text);
            assert_eq!(checked, Err(InputRefusal::Characters), "{text:?}");
        }
        // The marks are common in right-to-left text, and joiners in emoji.
        for text in ["a\u{200F}", "\u{1F469}\u{200D}\u{1F680}"] {
            let checked = check(InputOptions::default(), text);
            assert_eq!(checked.as_deref(), Ok(text));
        }
    }

    #[test]
    fn an_answer_is_normalized_then_trimmed() {
        // An `e` and a combining accent; ideographic spaces around it.
        let text = "\u{3000}e\u{301} \u{3000}";
        let checked = check(InputOptions::default(), text);
        assert_eq!(checked.as_deref(), Ok("\u{E9}"));
        let untrimmed = InputOptions {
            trim: Some(false),
            ..InputOptions::default()
        };
        let checked = check(untrimmed, text);
        assert_eq!(checked.as_deref(), Ok("\u{3000}\u{E9} \u{3000}"));

        // Full-width digits, as a Japanese input method types them, are kept but by `nfkc`.
        let digits = "\u{FF14}\u{FF12}";
        assert_eq!(check(InputOptions::default(), digits).unwrap(), digits);
        let nfkc = InputOptions {
            normalize: Some(Normalization::Nfkc),
            pattern: Some("[0-9]+".parse().unwrap()),
            ..InputOptions::default()
        };
        assert_eq!(check(nfkc, digits).unwrap(), "42");
    }

    #[test]
    fn length_is_counted_as_seen() {
        let options = |min_length, max_length| InputOptions {
            min_length,
            max_length,
            ..InputOptions::default()
        };
        for text in ["", " ", "\u{3000}"] {
            let checked = check(options(None, None), text);
            assert_eq!(checked, Err(InputRefusal::TooShort), "{text:?}");
        }
        assert_eq!(check(options(Some(0), None), " ").unwrap(), "");

        // One astronaut, of three code points, and a flag of two.
        let two = "\u{1F469}\u{200D}\u{1F680}\u{1F1EF}\u{1F1F5}";
        assert_eq!(check(options(Some(2), Some(2)), two).unwrap(), two);
        assert_eq!(
            check(options(Some(3), None), two),
            Err(InputRefusal::TooShort)
        );
        assert_eq!(
            check(options(None, Some(1)), two),
            Err(InputRefusal::TooLong)
        );
    }

    #[test]
    fn an_empty_answer_skips_the_pattern() {
        let options = InputOptions {
            min_length: Some(0),
            pattern: Some("[0-9]{4}".parse().unwrap()),
            ..InputOptions::default()
        };
        assert_eq!(check(options.clone(), "").unwrap(), "");
        assert_eq!(check(options, "12"), Err(InputRefusal::Pattern));
    }
}

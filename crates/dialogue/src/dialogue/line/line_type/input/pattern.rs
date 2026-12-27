use crate::dialogue::de::strict;
use crate::dialogue::hidden_char::{HiddenChar, find_written, is_bidi_control};

use regress::Regex;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// A regular expression that the whole of an answer has to match, as HTML's `pattern` does:
/// JavaScript's, with the `v` flag. Cheap to clone.
///
/// It is matched by the engine Boa runs JavaScript's own with.
#[derive(Clone)]
pub struct Pattern {
    source: String,
    regex: Arc<Regex>,
}

/// Why a string cannot be a [`Pattern`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParsePatternError {
    #[error("a pattern must not be empty: leave it out instead")]
    Empty,
    /// It holds a bidirectional control as written, which can make it look other than it is.
    #[error(
        "the pattern holds {found} as written, which can make it look other than it is: write it \
         as {}",
        .found.escape()
    )]
    InvisibleChar { found: HiddenChar },
    #[error("the pattern is not a valid regular expression: {0}")]
    Syntax(String),
}

impl Pattern {
    /// The pattern as written.
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Whether the whole of `text` matches.
    pub fn matches(&self, text: &str) -> bool {
        self.regex.find(text).is_some()
    }
}

impl TryFrom<String> for Pattern {
    type Error = ParsePatternError;

    fn try_from(source: String) -> Result<Self, Self::Error> {
        if source.is_empty() {
            return Err(ParsePatternError::Empty);
        }
        if let Some(found) = find_written(&source, is_bidi_control) {
            return Err(ParsePatternError::InvisibleChar { found });
        }
        // The `v` flag's syntax is as strict as the `u` flag's, but regress is only as strict
        // when it is given both: it would take `a{2` as text otherwise.
        let compile = |source: &str| {
            Regex::with_flags(source, "uv")
                .map_err(|error| ParsePatternError::Syntax(error.to_string()))
        };
        // By itself first: `a)|(b` is not one, though it is once it is in parentheses.
        compile(&source)?;
        let regex = Arc::new(compile(&format!("^(?:{source})$"))?);
        Ok(Self { source, regex })
    }
}

impl FromStr for Pattern {
    type Err = ParsePatternError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Eq for Pattern {}

impl fmt::Debug for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pattern").field(&self.source).finish()
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

impl Serialize for Pattern {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.source)
    }
}

impl<'de> Deserialize<'de> for Pattern {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        strict::string(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_text_has_to_match() {
        for (pattern, text, matches) in [
            ("[0-9]{4}", "0123", true),
            ("[0-9]{4}", "01234", false),
            ("[0-9]{4}", "a0123", false),
            ("[0-9]{4}", "0123\n", false),
            // Each alternative, not only the first and the last one's ends.
            ("north|south", "northern", false),
            ("north|south", "south", true),
            (r"\p{L}+", "\u{6771}\u{4EAC}", true),
            (r"\p{L}+", "Tokyo1", false),
            ("(?i:yes|no)", "YES", true),
            // One character, though two units in UTF-16.
            (".", "\u{1F600}", true),
            // The `v` flag's: letters but for ASCII ones.
            (r"[\p{L}--[a-z]]", "a", false),
            (r"[\p{L}--[a-z]]", "\u{E9}", true),
        ] {
            let parsed: Pattern = pattern.parse().unwrap();
            assert_eq!(parsed.matches(text), matches, "{pattern} on {text:?}");
        }
    }

    #[test]
    fn what_is_no_pattern_is_rejected() {
        assert_eq!("".parse::<Pattern>(), Err(ParsePatternError::Empty));
        for pattern in ["(a", "a)|(b", "[a", "a{2", r"\", r"\p{Nope}", "*"] {
            let error = pattern.parse::<Pattern>().unwrap_err();
            assert!(
                matches!(error, ParsePatternError::Syntax(_)),
                "{pattern}: {error}"
            );
        }
        let error = "a\u{202E}b".parse::<Pattern>().unwrap_err();
        assert!(error.to_string().contains(r"\u202E"), "{error}");
    }
}

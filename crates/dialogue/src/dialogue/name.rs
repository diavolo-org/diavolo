use super::de::strict;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A free-form name: a string that is not empty, and that neither starts nor ends with
/// whitespace (so it is not whitespace only either); whitespace inside it, line breaks
/// included, is allowed.
///
/// "Whitespace" is [`is_whitespace`]: Unicode's `White_Space` and U+FEFF (BOM), as the schema
/// says with `[\s\u0085]`. It must be a string: YAML's `1` is not read as `"1"`. Surrounding
/// whitespace is rejected rather than trimmed, so a name reads back exactly as it was written.
/// Every way to make one from a string checks this.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Serialize)]
#[serde(transparent)]
pub struct Name(String);

/// Why a string cannot be a [`Name`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseNameError {
    /// The string is empty or has only whitespace.
    #[error("name must not be empty or whitespace only")]
    Blank,
    /// The string starts or ends with whitespace.
    #[error("name {0:?} must not start or end with whitespace")]
    SurroundingWhitespace(String),
}

impl TryFrom<String> for Name {
    type Error = ParseNameError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        let trimmed = s.trim_matches(is_whitespace);
        if trimmed.is_empty() {
            Err(ParseNameError::Blank)
        } else if trimmed.len() != s.len() {
            Err(ParseNameError::SurroundingWhitespace(s))
        } else {
            Ok(Name(s))
        }
    }
}

impl FromStr for Name {
    type Err = ParseNameError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        strict::string(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl Name {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

/// Whitespace, wherever a dialogue file asks whether a string is blank or has whitespace
/// around it (a [`Name`], JavaScript code): Unicode's `White_Space` (as [`str::trim`] uses)
/// and U+FEFF (BOM).
///
/// This is the union of Rust's whitespace and JavaScript's `\s`, the latter adding U+FEFF and
/// lacking U+0085 (NEL). The schema uses `[\s\u0085]` in its patterns for the same set, so the
/// two agree; and code made of U+FEFF only, which JavaScript reads as blank, is blank here too.
pub(crate) fn is_whitespace(c: char) -> bool {
    c.is_whitespace() || c == '\u{FEFF}'
}

/// Whether `s` is empty or whitespace only, by [`is_whitespace`].
pub(crate) fn is_blank(s: &str) -> bool {
    s.chars().all(is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_str_and_display() {
        let name: Name = serde_yaml::from_str("test dialogue script").unwrap();
        assert_eq!(name.as_str(), "test dialogue script");
        assert_eq!(name.to_string(), "test dialogue script");
        assert_eq!(format!("[{name:>22}]"), "[  test dialogue script]");
    }

    #[test]
    fn rejects_empty_and_whitespace_only() {
        for name in [
            "", " ", "   ", "\t", "\n", " \t\r\n ", "\u{3000}", "\u{00A0}",
        ] {
            assert_eq!(name.parse::<Name>(), Err(ParseNameError::Blank), "{name:?}");
        }
        assert_eq!(Name::try_from(String::new()), Err(ParseNameError::Blank));
        for yaml in ["''", "' '", "\"\\t\""] {
            let error = serde_yaml::from_str::<Name>(yaml).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("must not be empty or whitespace only"),
                "{yaml}: {error}"
            );
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names in other scripts")]
    fn rejects_surrounding_whitespace() {
        for name in [
            " a",
            "a ",
            " a ",
            "\ta",
            "a\n",
            "\u{3000}名前",
            "名前\u{3000}",
            "a\u{00A0}",
            "a\u{0085}",
            "\u{FEFF}a",
            "a\u{FEFF}",
        ] {
            assert_eq!(
                name.parse::<Name>(),
                Err(ParseNameError::SurroundingWhitespace(name.to_owned())),
                "{name:?}"
            );
        }
        // A `|` block scalar ends with a line break; `|-` does not.
        let error = serde_yaml::from_str::<Name>("|\n  foo\n").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("must not start or end with whitespace"),
            "{error}"
        );
        assert_eq!(
            serde_yaml::from_str::<Name>("|-\n  foo\n")
                .unwrap()
                .as_str(),
            "foo"
        );
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names in other scripts")]
    fn allows_inner_whitespace() {
        for name in ["a", "a b", "a\u{3000}b", "a\nb", "a \t b", "名前"] {
            assert_eq!(name.parse::<Name>().unwrap().as_str(), name);
        }
        // U+FEFF and U+0085 count as whitespace only at the ends.
        assert!("a\u{FEFF}b".parse::<Name>().is_ok());
        assert!("a\u{0085}b".parse::<Name>().is_ok());
    }

    #[test]
    fn rejects_non_strings() {
        assert!(serde_yaml::from_str::<Name>("1").is_err());
    }
}

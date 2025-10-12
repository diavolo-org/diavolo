//! The format version a dialogue file declares (`version: '1.0'`).

use super::de::strict::StringOf;

use serde::de::DeserializeSeed;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// The version of the dialogue format a file is written in (`version`), `MAJOR.MINOR`.
///
/// A new MINOR only adds to the format: a parser reads every file of its MAJOR up to its own
/// MINOR. A new MAJOR may change what a file means. A file declares the version whose features
/// it uses, so that a parser too old for it says so instead of failing on a key it does not
/// know.
///
/// Every value is one this parser reads: parsing a version it does not read fails with
/// [`UnsupportedVersionError`].
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
pub struct FormatVersion {
    major: u32,
    minor: u32,
}

impl FormatVersion {
    /// The latest version this parser reads.
    pub const CURRENT: FormatVersion = FormatVersion { major: 1, minor: 0 };

    /// The MAJOR part: a new one may change what a file means.
    pub fn major(self) -> u32 {
        self.major
    }

    /// The MINOR part: a new one only adds to the format.
    pub fn minor(self) -> u32 {
        self.minor
    }

    /// Every version this parser reads, oldest first: `CURRENT.major`.0 to [`Self::CURRENT`].
    pub fn supported() -> impl Iterator<Item = FormatVersion> {
        (0..=Self::CURRENT.minor).map(|minor| FormatVersion {
            major: Self::CURRENT.major,
            minor,
        })
    }

    fn is_supported(major: u32, minor: u32) -> bool {
        // As a pair: with a MINOR of 0, `minor <= 0` alone is a comparison clippy denies.
        major == Self::CURRENT.major && (major, minor) <= (Self::CURRENT.major, Self::CURRENT.minor)
    }
}

impl fmt::Display for FormatVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Why a text is not a [`FormatVersion`].
#[derive(thiserror::Error, Debug, PartialEq, Eq, Clone)]
pub enum ParseFormatVersionError {
    /// The text is not `MAJOR.MINOR`: two numbers without leading zeros, joined by a dot.
    #[error("'{0}' is not a format version: write MAJOR.MINOR, e.g. '{current}'", current = FormatVersion::CURRENT)]
    Malformed(String),
    /// The text is a version, but not one this parser reads.
    #[error(transparent)]
    Unsupported(#[from] UnsupportedVersionError),
}

/// A file declares a format version this parser does not read.
#[derive(thiserror::Error, Debug, PartialEq, Eq, Clone)]
#[error("{}", self.message())]
pub struct UnsupportedVersionError {
    major: u32,
    minor: u32,
}

impl UnsupportedVersionError {
    /// The MAJOR part of the version the file declares.
    pub fn major(&self) -> u32 {
        self.major
    }

    /// The MINOR part of the version the file declares.
    pub fn minor(&self) -> u32 {
        self.minor
    }

    /// Whether the file is newer than this parser, so that a newer diavolo may read it.
    pub fn is_newer(&self) -> bool {
        (self.major, self.minor) > (FormatVersion::CURRENT.major, FormatVersion::CURRENT.minor)
    }

    fn message(&self) -> String {
        let current = FormatVersion::CURRENT;
        let reads = format!(
            "format version {}.{} is not supported: this diavolo reads {}.0 to {current}",
            self.major, self.minor, current.major,
        );
        if self.is_newer() {
            format!("{reads}; update diavolo to read this file")
        } else {
            reads
        }
    }
}

impl FromStr for FormatVersion {
    type Err = ParseFormatVersionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let malformed = || ParseFormatVersionError::Malformed(s.to_owned());
        let (major, minor) = s.split_once('.').ok_or_else(malformed)?;
        let number = |part: &str| -> Option<u32> {
            let canonical = !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'));
            canonical.then(|| part.parse().ok()).flatten()
        };
        let (Some(major), Some(minor)) = (number(major), number(minor)) else {
            return Err(malformed());
        };
        if !Self::is_supported(major, minor) {
            return Err(UnsupportedVersionError { major, minor }.into());
        }
        Ok(FormatVersion { major, minor })
    }
}

/// Only a string: `version: 1.0` is the number 1 in YAML, and `1.10` is `1.1`.
impl<'de> Deserialize<'de> for FormatVersion {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        StringOf(Some("version"))
            .deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl Serialize for FormatVersion {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// The version `source` declares, if it is one this parser does not read; `None` for anything
/// else, left to the full parse to report.
///
/// Read before the rest of the file, so that a file too new for this parser is reported as
/// such, whatever key it has that this parser does not know and wherever `version` is written.
pub(crate) fn unsupported_in_yaml(source: &str) -> Option<UnsupportedVersionError> {
    #[derive(Deserialize)]
    struct Probe {
        version: Option<serde_yaml::Value>,
    }
    let probe: Probe = serde_yaml::from_str(source).ok()?;
    let serde_yaml::Value::String(version) = probe.version? else {
        return None;
    };
    match version.parse::<FormatVersion>() {
        Err(ParseFormatVersionError::Unsupported(error)) => Some(error),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_supported_versions_only() {
        assert_eq!("1.0".parse(), Ok(FormatVersion::CURRENT));
        assert_eq!(
            FormatVersion::supported().collect::<Vec<_>>(),
            [FormatVersion::CURRENT]
        );
        for text in ["1.1", "2.0", "0.9"] {
            assert!(
                matches!(
                    text.parse::<FormatVersion>(),
                    Err(ParseFormatVersionError::Unsupported(_))
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn rejects_text_that_is_not_major_dot_minor() {
        for text in [
            "",
            "1",
            "1.",
            ".0",
            "1.0.0",
            "v1.0",
            "01.0",
            "1.00",
            "+1.0",
            "1.-0",
            " 1.0",
            "1 .0",
            "1.0 ",
            "4294967296.0",
        ] {
            assert_eq!(
                text.parse::<FormatVersion>(),
                Err(ParseFormatVersionError::Malformed(text.to_owned())),
                "{text:?}"
            );
        }
    }

    #[test]
    fn an_unsupported_version_says_whether_to_update() {
        let newer = "1.3".parse::<FormatVersion>().unwrap_err();
        assert_eq!(
            newer.to_string(),
            "format version 1.3 is not supported: this diavolo reads 1.0 to 1.0; update diavolo \
             to read this file"
        );
        let older = "0.9".parse::<FormatVersion>().unwrap_err();
        assert_eq!(
            older.to_string(),
            "format version 0.9 is not supported: this diavolo reads 1.0 to 1.0"
        );
    }

    #[test]
    fn is_read_and_written_as_a_string() {
        assert_eq!(
            serde_yaml::from_str::<FormatVersion>("'1.0'").unwrap(),
            FormatVersion::CURRENT
        );
        let error = serde_yaml::from_str::<FormatVersion>("1.0")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("'version' must be a string, but it is the number 1"),
            "{error}"
        );
        assert_eq!(
            serde_yaml::to_string(&FormatVersion::CURRENT).unwrap(),
            "'1.0'\n"
        );
    }

    #[test]
    fn finds_an_unsupported_version_before_the_rest_is_read() {
        assert_eq!(
            unsupported_in_yaml("nodes: {}\nfuture: 1\nversion: '1.4'\n").map(|e| e.minor()),
            Some(4)
        );
        for source in [
            "version: '1.0'\n",
            "version: 1.4\n",
            "version: x\n",
            "nodes: [",
            "- a\n",
            "nodes: {}\n",
        ] {
            assert_eq!(unsupported_in_yaml(source), None, "{source:?}");
        }
    }
}

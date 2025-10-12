use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::str::FromStr;

/// The declaration of an arg in a dialogue file, such as `integer` or `mut integer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArgVar {
    arg_type: ArgType,
    mutability: Mutability,
}

/// Whether the dialogue can change an arg (`mut` in the dialogue file, e.g. `mut integer`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Mutability {
    /// Only read by the dialogue (no `mut`).
    #[default]
    Immutable,
    /// Can be changed by the dialogue (`mut`), which reports the changes.
    Mutable,
}

impl ArgVar {
    pub fn new(arg_type: ArgType, mutability: Mutability) -> Self {
        Self {
            arg_type,
            mutability,
        }
    }

    pub fn arg_type(&self) -> ArgType {
        self.arg_type
    }

    pub fn mutability(&self) -> Mutability {
        self.mutability
    }

    pub fn is_mutable(&self) -> bool {
        self.mutability == Mutability::Mutable
    }
}

/// The type of an arg. Written in a dialogue file by its [keyword](ArgType::keyword), and
/// read and written as that keyword by serde too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArgType {
    String,
    Integer,
    Number,
    Bool,
}

impl ArgType {
    /// Every type. Keep in step with [`ArgType::keyword`].
    pub const ALL: [ArgType; 4] = [
        ArgType::String,
        ArgType::Integer,
        ArgType::Number,
        ArgType::Bool,
    ];

    /// The name of the type in a dialogue file.
    pub fn keyword(self) -> &'static str {
        match self {
            ArgType::String => "string",
            ArgType::Integer => "integer",
            ArgType::Number => "number",
            ArgType::Bool => "boolean",
        }
    }

    fn from_keyword(keyword: &str) -> Option<Self> {
        ArgType::ALL.into_iter().find(|t| t.keyword() == keyword)
    }
}

impl Display for ArgType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}

/// The keywords of [`ArgType::ALL`], for error messages: `string, integer, number or boolean`.
fn keywords() -> String {
    let (last, rest) = ArgType::ALL.split_last().expect("there are types");
    let rest: Vec<_> = rest.iter().map(|t| t.keyword()).collect();
    format!("{} or {}", rest.join(", "), last.keyword())
}

/// Why a string is not an [`ArgType`] keyword.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("arg type '{0}' is unknown: expected {expected}", expected = keywords())]
pub struct ParseArgTypeError(String);

impl FromStr for ArgType {
    type Err = ParseArgTypeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        ArgType::from_keyword(s).ok_or_else(|| ParseArgTypeError(s.to_owned()))
    }
}

impl Serialize for ArgType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.keyword())
    }
}

impl<'de> Deserialize<'de> for ArgType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::dialogue::de::strict::string(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The `mut ` before the type of a mutable arg in a dialogue file.
const MUT_PREFIX: &str = "mut ";

/// Writes the declaration as in a dialogue file: `integer`, `mut integer`. [`FromStr`] reads it
/// back.
impl Display for ArgVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_mutable() {
            f.write_str(MUT_PREFIX)?;
        }
        f.write_str(self.arg_type.keyword())
    }
}

/// Why a string is not an arg declaration of a dialogue file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseArgVarError {
    /// Only `mut`, with no type after it.
    #[error("arg declaration '{0}' has no type: write one after `mut`, such as `mut integer`")]
    MissingType(String),
    /// Spaces around the type, or more than one between `mut` and it.
    #[error("arg declaration '{0}' has extra spaces: write `{1}`")]
    ExtraSpaces(String, String),
    /// A type that is none of [`ArgType::ALL`].
    #[error("arg type '{0}' is unknown: expected {expected}, optionally after `mut `", expected = keywords())]
    UnknownType(String),
}

/// Reads a declaration written as in a dialogue file: `integer`, `mut integer`.
impl FromStr for ArgVar {
    type Err = ParseArgVarError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (mutability, type_name) = match s.strip_prefix(MUT_PREFIX) {
            Some(rest) => (Mutability::Mutable, rest),
            None if s.trim() == "mut" => {
                return Err(ParseArgVarError::MissingType(s.to_owned()));
            }
            None => (Mutability::Immutable, s),
        };
        if let Some(arg_type) = ArgType::from_keyword(type_name) {
            return Ok(Self::new(arg_type, mutability));
        }
        // Read it again without the extra spaces, to say how it should have been written.
        let mut words = s.split_whitespace();
        let tidy = match (words.next(), words.next(), words.next()) {
            (Some("mut"), Some(t), None) => ArgType::from_keyword(t).map(|t| format!("mut {t}")),
            (Some(t), None, None) => ArgType::from_keyword(t).map(|t| t.to_string()),
            _ => None,
        };
        Err(match tidy {
            Some(tidy) => ParseArgVarError::ExtraSpaces(s.to_owned(), tidy),
            None if type_name.trim().is_empty() => ParseArgVarError::MissingType(s.to_owned()),
            None => ParseArgVarError::UnknownType(type_name.trim().to_owned()),
        })
    }
}

impl Serialize for ArgVar {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ArgVar {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::dialogue::de::strict::string(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde() {
        let raw = "mut string\n";
        let deserialized: ArgVar = serde_yaml::from_str(raw).unwrap();
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(
            deserialized,
            ArgVar::new(ArgType::String, Mutability::Mutable)
        );
        assert_eq!(serialized, raw);
    }

    #[test]
    fn every_declaration_reads_back_what_it_writes() {
        for arg_type in ArgType::ALL {
            for mutability in [Mutability::Immutable, Mutability::Mutable] {
                let arg_var = ArgVar::new(arg_type, mutability);
                let written = arg_var.to_string();
                assert_eq!(written.parse(), Ok(arg_var), "{written}");
            }
        }
        assert_eq!(
            "mut boolean".parse(),
            Ok(ArgVar::new(ArgType::Bool, Mutability::Mutable))
        );
    }

    #[test]
    fn arg_type_is_read_and_written_as_its_keyword() {
        for arg_type in ArgType::ALL {
            let yaml = serde_yaml::to_string(&arg_type).unwrap();
            assert_eq!(yaml, format!("{}\n", arg_type.keyword()));
            assert_eq!(serde_yaml::from_str::<ArgType>(&yaml).unwrap(), arg_type);
        }
        assert_eq!("boolean".parse(), Ok(ArgType::Bool));
        assert_eq!(
            "Bool".parse::<ArgType>(),
            Err(ParseArgTypeError("Bool".into()))
        );
    }

    #[test]
    fn unknown_declarations_are_rejected() {
        use ParseArgVarError::*;
        for (input, expected) in [
            ("float", UnknownType("float".into())),
            ("mut float", UnknownType("float".into())),
            ("Integer", UnknownType("Integer".into())),
            ("integer mut", UnknownType("integer mut".into())),
            ("mut", MissingType("mut".into())),
            ("mut ", MissingType("mut ".into())),
            ("", MissingType("".into())),
            (
                "mut  integer",
                ExtraSpaces("mut  integer".into(), "mut integer".into()),
            ),
            (" integer", ExtraSpaces(" integer".into(), "integer".into())),
            ("string ", ExtraSpaces("string ".into(), "string".into())),
        ] {
            assert_eq!(input.parse::<ArgVar>(), Err(expected), "{input:?}");
        }
    }

    #[test]
    fn errors_say_what_to_write() {
        for (yaml, message) in [
            (
                "mut float",
                "arg type 'float' is unknown: expected string, integer, number or boolean, \
                 optionally after `mut `",
            ),
            ("mut", "has no type: write one after `mut`"),
            ("'mut  integer'", "has extra spaces: write `mut integer`"),
        ] {
            let error = serde_yaml::from_str::<ArgVar>(yaml).unwrap_err();
            assert!(error.to_string().contains(message), "{yaml}: {error}");
        }
    }

    #[test]
    fn serde_without_mut() {
        let raw = "integer\n";
        let deserialized: ArgVar = serde_yaml::from_str(raw).unwrap();
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(
            deserialized,
            ArgVar::new(ArgType::Integer, Mutability::Immutable)
        );
        assert_eq!(deserialized.mutability(), Mutability::default());
        assert!(!deserialized.is_mutable());
        assert_eq!(serialized, raw);
    }
}

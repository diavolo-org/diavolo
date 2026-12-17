use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::str::FromStr;

/// The declaration of a param in a dialogue file, such as `integer` or `mut integer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParamVar {
    param_type: ParamType,
    mutability: Mutability,
}

/// Whether the dialogue can change a param (`mut` in the dialogue file, e.g. `mut integer`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Mutability {
    /// Only read by the dialogue (no `mut`).
    #[default]
    Immutable,
    /// Can be changed by the dialogue (`mut`), which reports the changes.
    Mutable,
}

impl ParamVar {
    pub fn new(param_type: ParamType, mutability: Mutability) -> Self {
        Self {
            param_type,
            mutability,
        }
    }

    pub fn param_type(&self) -> ParamType {
        self.param_type
    }

    pub fn mutability(&self) -> Mutability {
        self.mutability
    }

    pub fn is_mutable(&self) -> bool {
        self.mutability == Mutability::Mutable
    }
}

/// The type of a param. Written in a dialogue file by its [keyword](ParamType::keyword), and
/// read and written as that keyword by serde too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamType {
    String,
    Integer,
    Number,
    Bool,
}

impl ParamType {
    /// Every type. Keep in step with [`ParamType::keyword`].
    pub const ALL: [ParamType; 4] = [
        ParamType::String,
        ParamType::Integer,
        ParamType::Number,
        ParamType::Bool,
    ];

    /// The name of the type in a dialogue file.
    pub fn keyword(self) -> &'static str {
        match self {
            ParamType::String => "string",
            ParamType::Integer => "integer",
            ParamType::Number => "number",
            ParamType::Bool => "boolean",
        }
    }

    fn from_keyword(keyword: &str) -> Option<Self> {
        ParamType::ALL.into_iter().find(|t| t.keyword() == keyword)
    }
}

impl Display for ParamType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}

/// The keywords of [`ParamType::ALL`], for error messages: `string, integer, number or boolean`.
fn keywords() -> String {
    let (last, rest) = ParamType::ALL.split_last().expect("there are types");
    let rest: Vec<_> = rest.iter().map(|t| t.keyword()).collect();
    format!("{} or {}", rest.join(", "), last.keyword())
}

/// Why a string is not a [`ParamType`] keyword.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("param type '{0}' is unknown: expected {expected}", expected = keywords())]
pub struct ParseParamTypeError(String);

impl FromStr for ParamType {
    type Err = ParseParamTypeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        ParamType::from_keyword(s).ok_or_else(|| ParseParamTypeError(s.to_owned()))
    }
}

impl Serialize for ParamType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.keyword())
    }
}

impl<'de> Deserialize<'de> for ParamType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::dialogue::de::strict::string(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The `mut ` before the type of a mutable param in a dialogue file.
const MUT_PREFIX: &str = "mut ";

/// Writes the declaration as in a dialogue file: `integer`, `mut integer`. [`FromStr`] reads it
/// back.
impl Display for ParamVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_mutable() {
            f.write_str(MUT_PREFIX)?;
        }
        f.write_str(self.param_type.keyword())
    }
}

/// Why a string is not a param declaration of a dialogue file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseParamVarError {
    /// Only `mut`, with no type after it.
    #[error("param declaration '{0}' has no type: write one after `mut`, such as `mut integer`")]
    MissingType(String),
    /// Spaces around the type, or more than one between `mut` and it.
    #[error("param declaration '{0}' has extra spaces: write `{1}`")]
    ExtraSpaces(String, String),
    /// A type that is none of [`ParamType::ALL`].
    #[error("param type '{0}' is unknown: expected {expected}, optionally after `mut `", expected = keywords())]
    UnknownType(String),
}

/// Reads a declaration written as in a dialogue file: `integer`, `mut integer`.
impl FromStr for ParamVar {
    type Err = ParseParamVarError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (mutability, type_name) = match s.strip_prefix(MUT_PREFIX) {
            Some(rest) => (Mutability::Mutable, rest),
            None if s.trim() == "mut" => {
                return Err(ParseParamVarError::MissingType(s.to_owned()));
            }
            None => (Mutability::Immutable, s),
        };
        if let Some(param_type) = ParamType::from_keyword(type_name) {
            return Ok(Self::new(param_type, mutability));
        }
        // Read it again without the extra spaces, to say how it should have been written.
        let mut words = s.split_whitespace();
        let tidy = match (words.next(), words.next(), words.next()) {
            (Some("mut"), Some(t), None) => ParamType::from_keyword(t).map(|t| format!("mut {t}")),
            (Some(t), None, None) => ParamType::from_keyword(t).map(|t| t.to_string()),
            _ => None,
        };
        Err(match tidy {
            Some(tidy) => ParseParamVarError::ExtraSpaces(s.to_owned(), tidy),
            None if type_name.trim().is_empty() => ParseParamVarError::MissingType(s.to_owned()),
            None => ParseParamVarError::UnknownType(type_name.trim().to_owned()),
        })
    }
}

impl Serialize for ParamVar {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ParamVar {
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
        let deserialized: ParamVar = serde_yaml::from_str(raw).unwrap();
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(
            deserialized,
            ParamVar::new(ParamType::String, Mutability::Mutable)
        );
        assert_eq!(serialized, raw);
    }

    #[test]
    fn every_declaration_reads_back_what_it_writes() {
        for param_type in ParamType::ALL {
            for mutability in [Mutability::Immutable, Mutability::Mutable] {
                let arg_var = ParamVar::new(param_type, mutability);
                let written = arg_var.to_string();
                assert_eq!(written.parse(), Ok(arg_var), "{written}");
            }
        }
        assert_eq!(
            "mut boolean".parse(),
            Ok(ParamVar::new(ParamType::Bool, Mutability::Mutable))
        );
    }

    #[test]
    fn arg_type_is_read_and_written_as_its_keyword() {
        for param_type in ParamType::ALL {
            let yaml = serde_yaml::to_string(&param_type).unwrap();
            assert_eq!(yaml, format!("{}\n", param_type.keyword()));
            assert_eq!(
                serde_yaml::from_str::<ParamType>(&yaml).unwrap(),
                param_type
            );
        }
        assert_eq!("boolean".parse(), Ok(ParamType::Bool));
        assert_eq!(
            "Bool".parse::<ParamType>(),
            Err(ParseParamTypeError("Bool".into()))
        );
    }

    #[test]
    fn unknown_declarations_are_rejected() {
        use ParseParamVarError::*;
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
            assert_eq!(input.parse::<ParamVar>(), Err(expected), "{input:?}");
        }
    }

    #[test]
    fn errors_say_what_to_write() {
        for (yaml, message) in [
            (
                "mut float",
                "param type 'float' is unknown: expected string, integer, number or boolean, \
                 optionally after `mut `",
            ),
            ("mut", "has no type: write one after `mut`"),
            ("'mut  integer'", "has extra spaces: write `mut integer`"),
        ] {
            let error = serde_yaml::from_str::<ParamVar>(yaml).unwrap_err();
            assert!(error.to_string().contains(message), "{yaml}: {error}");
        }
    }

    #[test]
    fn serde_without_mut() {
        let raw = "integer\n";
        let deserialized: ParamVar = serde_yaml::from_str(raw).unwrap();
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(
            deserialized,
            ParamVar::new(ParamType::Integer, Mutability::Immutable)
        );
        assert_eq!(deserialized.mutability(), Mutability::default());
        assert!(!deserialized.is_mutable());
        assert_eq!(serialized, raw);
    }
}

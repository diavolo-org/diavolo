use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::str::FromStr;

use crate::dialogue::qualified::Qualified;
use crate::dialogue::types::TypeName;

/// The declaration of a param in a dialogue file, such as `integer`, `mut integer` or
/// `list<Quest>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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

    pub fn param_type(&self) -> &ParamType {
        &self.param_type
    }

    pub fn mutability(&self) -> Mutability {
        self.mutability
    }

    pub fn is_mutable(&self) -> bool {
        self.mutability == Mutability::Mutable
    }
}

/// The type of a param, or of a field or an element of one. Written in a dialogue file as
/// `string`, `integer`, `number`, `boolean`, `map<T>`, `list<T>` or the name of a record type
/// declared under `types`, in the file itself or in one it imports (`game.Quest`), and read and written that way by serde too.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParamType {
    String,
    Integer,
    Number,
    Bool,
    /// An object whose keys are names (decided by the value, not the type), each holding a
    /// value of the type.
    Map(Box<ParamType>),
    /// An array of values of the type.
    List(Box<ParamType>),
    /// A record type, by the name it has in the file it is written in, whose
    /// [`TypeScope`](crate::TypeScope) tells what it refers to. Validation checks that it is
    /// declared.
    Record(Qualified<TypeName>),
}

impl ParamType {
    /// Every scalar type: the ones a keyword alone names. Keep in step with
    /// [`ParamType::scalar_keyword`].
    pub const SCALARS: [ParamType; 4] = [
        ParamType::String,
        ParamType::Integer,
        ParamType::Number,
        ParamType::Bool,
    ];

    /// The keyword of a scalar type in a dialogue file, `None` for any other type.
    pub fn scalar_keyword(&self) -> Option<&'static str> {
        Some(match self {
            ParamType::String => "string",
            ParamType::Integer => "integer",
            ParamType::Number => "number",
            ParamType::Bool => "boolean",
            _ => return None,
        })
    }

    /// Whether it is a scalar type, not a map, list or record.
    pub fn is_scalar(&self) -> bool {
        self.scalar_keyword().is_some()
    }

    /// The record type it names, directly or as the type of a map's or a list's values.
    pub fn record_name(&self) -> Option<&Qualified<TypeName>> {
        match self {
            ParamType::Map(inner) | ParamType::List(inner) => inner.record_name(),
            ParamType::Record(name) => Some(name),
            _ => None,
        }
    }

    fn from_scalar_keyword(keyword: &str) -> Option<Self> {
        ParamType::SCALARS
            .into_iter()
            .find(|t| t.scalar_keyword() == Some(keyword))
    }
}

/// Writes the type as in a dialogue file: `integer`, `map<list<Quest>>`.
impl Display for ParamType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParamType::Map(inner) => write!(f, "map<{inner}>"),
            ParamType::List(inner) => write!(f, "list<{inner}>"),
            ParamType::Record(name) => name.fmt(f),
            scalar => f.write_str(scalar.scalar_keyword().expect("a scalar type")),
        }
    }
}

/// What a type may be, for error messages.
const TYPES: &str =
    "string, integer, number, boolean, map<T>, list<T> or a type declared under `types`";

/// Why a string is not a [`ParamType`]: the part of it that is no type, as `float` in
/// `map<float>`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("param type '{0}' is unknown: expected {TYPES}")]
pub struct ParseParamTypeError(pub String);

impl FromStr for ParamType {
    type Err = ParseParamTypeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Some(scalar) = ParamType::from_scalar_keyword(s) {
            return Ok(scalar);
        }
        let inner = |prefix: &str| {
            s.strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix('>'))
        };
        if let Some(inner) = inner("map<") {
            return Ok(ParamType::Map(Box::new(inner.parse()?)));
        }
        if let Some(inner) = inner("list<") {
            return Ok(ParamType::List(Box::new(inner.parse()?)));
        }
        s.parse::<Qualified<TypeName>>()
            .map(ParamType::Record)
            .map_err(|_| ParseParamTypeError(s.to_owned()))
    }
}

impl Serialize for ParamType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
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
        self.param_type.fmt(f)
    }
}

/// Why a string is not a param declaration of a dialogue file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseParamVarError {
    /// Only `mut`, with no type after it.
    #[error("param declaration '{0}' has no type: write one after `mut`, such as `mut integer`")]
    MissingType(String),
    /// Spaces around the type or within it, or more than one between `mut` and it.
    #[error("param declaration '{0}' has extra spaces: write `{1}`")]
    ExtraSpaces(String, String),
    /// A type, or a part of one, that is no type.
    #[error("param type '{0}' is unknown: expected {TYPES}, optionally after `mut `")]
    UnknownType(String),
}

/// Reads a declaration written as in a dialogue file: `integer`, `mut map<integer>`.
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
        let error = match type_name.parse::<ParamType>() {
            Ok(param_type) => return Ok(Self::new(param_type, mutability)),
            Err(error) => error,
        };
        // Read it again without the extra spaces, to say how it should have been written.
        let tidy = tidy(s).and_then(|(mutable, rest)| {
            let t: ParamType = rest.parse().ok()?;
            Some(if mutable {
                format!("{MUT_PREFIX}{t}")
            } else {
                t.to_string()
            })
        });
        Err(match tidy {
            Some(tidy) => ParseParamVarError::ExtraSpaces(s.to_owned(), tidy),
            None if type_name.trim().is_empty() => ParseParamVarError::MissingType(s.to_owned()),
            None => ParseParamVarError::UnknownType(error.0.trim().to_owned()),
        })
    }
}

/// `s` without extra spaces: whether it starts with `mut`, and the type after it without the
/// spaces around it or next to `<` and `>`. `None` if no type is left, or spaces part two words
/// of it (`integer mut`), where removing them would make another word.
fn tidy(s: &str) -> Option<(bool, String)> {
    let s = s.trim();
    let (mutable, rest) = match s.strip_prefix("mut") {
        Some(rest) if rest.starts_with(char::is_whitespace) => (true, rest.trim_start()),
        _ => (false, s),
    };
    let mut tidy = String::with_capacity(rest.len());
    let mut words = rest.split_whitespace().peekable();
    while let Some(word) = words.next() {
        tidy.push_str(word);
        if let Some(next) = words.peek()
            && !(word.ends_with(['<', '>']) || next.starts_with(['<', '>']))
        {
            return None;
        }
    }
    (!tidy.is_empty()).then_some((mutable, tidy))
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
        let compound = [
            "map<integer>".parse::<ParamType>().unwrap(),
            "list<map<Quest>>".parse().unwrap(),
            "Quest".parse().unwrap(),
        ];
        for param_type in ParamType::SCALARS.into_iter().chain(compound) {
            for mutability in [Mutability::Immutable, Mutability::Mutable] {
                let arg_var = ParamVar::new(param_type.clone(), mutability);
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
        for param_type in ParamType::SCALARS {
            let yaml = serde_yaml::to_string(&param_type).unwrap();
            assert_eq!(yaml, format!("{}\n", param_type.scalar_keyword().unwrap()));
            assert_eq!(
                serde_yaml::from_str::<ParamType>(&yaml).unwrap(),
                param_type
            );
        }
        assert_eq!("boolean".parse(), Ok(ParamType::Bool));
        assert_eq!(
            "bool".parse::<ParamType>(),
            Err(ParseParamTypeError("bool".into()))
        );
        assert_eq!(
            "map<list<Bool>>".parse(),
            Ok(ParamType::Map(Box::new(ParamType::List(Box::new(
                ParamType::Record("Bool".parse().unwrap())
            )))))
        );
    }

    #[test]
    fn unknown_declarations_are_rejected() {
        use ParseParamVarError::*;
        for (input, expected) in [
            ("float", UnknownType("float".into())),
            ("mut float", UnknownType("float".into())),
            ("integr", UnknownType("integr".into())),
            ("map<float>", UnknownType("float".into())),
            ("list<map<>>", UnknownType("".into())),
            ("map<integer", UnknownType("map<integer".into())),
            ("Quest Log", UnknownType("Quest Log".into())),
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
            (
                "mut map< list<Quest> >",
                ExtraSpaces(
                    "mut map< list<Quest> >".into(),
                    "mut map<list<Quest>>".into(),
                ),
            ),
        ] {
            assert_eq!(input.parse::<ParamVar>(), Err(expected), "{input:?}");
        }
    }

    #[test]
    fn errors_say_what_to_write() {
        for (yaml, message) in [
            (
                "mut float",
                "param type 'float' is unknown: expected string, integer, number, boolean, \
                 map<T>, list<T> or a type declared under `types`, optionally after `mut `",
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

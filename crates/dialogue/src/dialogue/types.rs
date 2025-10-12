//! The record types a dialogue declares (`types` in a dialogue file), which its params use by
//! name.

use super::de::strict::{NotNull, StringOf};
use super::ident::{IDENT_RULE, Ident, ident_newtype};
use super::params::ParamType;

use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;

ident_newtype! {
    /// The name of a record type, a key of `types` in a dialogue file, by which a param's type
    /// names it (`player: Player`, `quests: list<Quest>`).
    ///
    /// It follows the rule for every name, and starts with an uppercase ASCII letter, so it is
    /// never taken for a built-in type (`string`, `map<T>`, ...), and a misspelt built-in type
    /// (`strng`) is reported as unknown rather than as a type nobody declared.
    pub struct TypeName(Ident);
    error = ParseTypeNameError;
    check = check_capitalized;
}

/// Why a string cannot be a [`TypeName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseTypeNameError {
    #[error("type name must not be empty")]
    Empty,
    #[error("type name '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
    #[error("type name '{0}' must start with an uppercase letter, as `Quest` does")]
    NotCapitalized(String),
}

fn check_capitalized(ident: Ident) -> Result<Ident, ParseTypeNameError> {
    if ident.as_str().starts_with(|c: char| c.is_ascii_uppercase()) {
        Ok(ident)
    } else {
        Err(ParseTypeNameError::NotCapitalized(ident.into_inner()))
    }
}

ident_newtype! {
    /// The name of a field of a record type. It follows the rule for every name, so it can be
    /// read as `player.gold` in an expression.
    pub struct FieldName(Ident);
    error = ParseFieldNameError;
}

/// Why a string cannot be a [`FieldName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseFieldNameError {
    #[error("field name must not be empty")]
    Empty,
    #[error("field name '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

/// One field of a record type: its type, and whether a value may leave it out (written with
/// `?` after its name, `due?: integer`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Field {
    pub ty: ParamType,
    pub optional: bool,
}

/// A record type: its fields, in the order they are written. A value has every field that is
/// not optional, and no other.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecordType(IndexMap<FieldName, Field>);

impl RecordType {
    /// A record type of `fields`. Fails if a name is given twice.
    pub fn new(
        fields: impl IntoIterator<Item = (FieldName, Field)>,
    ) -> Result<Self, DuplicateFieldError> {
        let mut map = IndexMap::new();
        for (name, field) in fields {
            match map.entry(name) {
                Entry::Occupied(entry) => return Err(DuplicateFieldError(entry.key().clone())),
                Entry::Vacant(entry) => {
                    entry.insert(field);
                }
            }
        }
        Ok(Self(map))
    }

    /// The field named `name`.
    pub fn get(&self, name: &str) -> Option<&Field> {
        self.0.get(name)
    }

    /// The position of the field named `name` among the fields, counted from 0.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.0.get_index_of(name)
    }

    /// The fields, in the order they are written.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&FieldName, &Field)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Two fields of the same name in a record type (`a` and `a?` included).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("field '{0}' is declared twice")]
pub struct DuplicateFieldError(pub FieldName);

/// The `?` after the name of an optional field.
const OPTIONAL_SUFFIX: char = '?';

impl Serialize for RecordType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (name, field) in self.iter() {
            let key = if field.optional {
                format!("{name}{OPTIONAL_SUFFIX}")
            } else {
                name.to_string()
            };
            map.serialize_entry(&key, &field.ty)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for RecordType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = RecordType;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of field names (with `?` if optional) to types")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(key) = map.next_key::<String>()? {
                    let (name, optional) = match key.strip_suffix(OPTIONAL_SUFFIX) {
                        Some(name) => (name, true),
                        None => (key.as_str(), false),
                    };
                    let name: FieldName = name.parse().map_err(de::Error::custom)?;
                    let written = map.next_value_seed(StringOf(Some(&key)))?;
                    if written.starts_with("mut ") {
                        return Err(de::Error::custom(format!(
                            "field '{name}' cannot be `mut`: `mut` is written on a param, for the whole of its value"
                        )));
                    }
                    let ty: ParamType = written
                        .parse()
                        .map_err(|error| de::Error::custom(format!("field '{name}': {error}")))?;
                    match fields.entry(name) {
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(DuplicateFieldError(
                                entry.key().clone(),
                            )));
                        }
                        Entry::Vacant(entry) => {
                            entry.insert(Field { ty, optional });
                        }
                    }
                }
                Ok(RecordType(fields))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

/// The record types a dialogue declares (`types` in a dialogue file), in the order they are
/// written. Each name is declared once.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Types(IndexMap<TypeName, RecordType>);

/// Two record types of the same name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("type '{0}' is declared twice")]
pub struct DuplicateTypeError(pub TypeName);

impl Types {
    /// Types declared in the order given. Fails if a name is declared twice.
    pub fn new(
        types: impl IntoIterator<Item = (TypeName, RecordType)>,
    ) -> Result<Self, DuplicateTypeError> {
        let mut map = IndexMap::new();
        for (name, record) in types {
            match map.entry(name) {
                Entry::Occupied(entry) => return Err(DuplicateTypeError(entry.key().clone())),
                Entry::Vacant(entry) => {
                    entry.insert(record);
                }
            }
        }
        Ok(Self(map))
    }

    /// The record type named `name`.
    pub fn get(&self, name: &str) -> Option<&RecordType> {
        self.0.get(name)
    }

    /// Names and record types, in the order they are written.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&TypeName, &RecordType)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for Types {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (name, record) in self.iter() {
            map.serialize_entry(name, record)?;
        }
        map.end()
    }
}

/// Written by hand so that a name declared twice is an error, as for params.
impl<'de> Deserialize<'de> for Types {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Types;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of type names to record types")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut types = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(name) = map.next_key::<TypeName>()? {
                    match types.entry(name) {
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(DuplicateTypeError(entry.key().clone())));
                        }
                        Entry::Vacant(entry) => {
                            // `Quest:` with no fields is written `Quest: {}`, as the schema says.
                            entry.insert(map.next_value_seed(NotNull::<RecordType>::new())?);
                        }
                    }
                }
                Ok(Types(types))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_read_and_written_back() {
        let yaml = "Quest:\n  id: string\n  reward: integer\n  due?: integer\n  tags: list<string>\nPlayer:\n  bag: map<integer>\n  quests: list<Quest>\n";
        let types: Types = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(serde_yaml::to_string(&types).unwrap(), yaml);
        let quest = types.get("Quest").unwrap();
        assert_eq!(quest.len(), 4);
        let due = quest.get("due").unwrap();
        assert!(due.optional);
        assert_eq!(due.ty, ParamType::Integer);
        assert!(!quest.get("id").unwrap().optional);
        assert_eq!(
            types.get("Player").unwrap().get("quests").unwrap().ty,
            ParamType::List(Box::new(ParamType::Record("Quest".parse().unwrap())))
        );
    }

    #[test]
    fn wrong_types_are_rejected() {
        for (yaml, expected) in [
            (
                "quest: {}",
                "type name 'quest' must start with an uppercase letter",
            ),
            (
                "A:\n  a: integer\n  a?: string",
                "field 'a' is declared twice",
            ),
            ("A:\n  a: mut integer", "field 'a' cannot be `mut`"),
            ("A:\n  a: float", "field 'a': param type 'float' is unknown"),
            (
                "A:\n  a-b: integer",
                "field name 'a-b' is not an identifier",
            ),
            ("A:\n  a: 3", "'a' must be a string"),
            ("A: [a]", "a map of field names"),
        ] {
            let error = serde_yaml::from_str::<Types>(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }
}

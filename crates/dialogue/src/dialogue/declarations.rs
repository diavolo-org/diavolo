use super::ParseDialogueError;
use super::de::{locate, strict};
use super::dialogue_name::DialogueName;
use super::emphases::{Emphases, EmphasisName};
use super::events::{Event, EventName, Events};
use super::format_version::{self, FormatVersion};
use super::imports::{self, DeclaredEvent, Imports};
use super::load::{LoadDialogueError, Loader};
use super::qualified::Qualified;
use super::type_scope::TypeScope;
use super::types::Types;
use super::validate_impl::{Declared, ValidationErrors};

use serde::{Deserialize, Serialize};
use std::error::Error;
use std::str::FromStr;

/// A declaration file (`<name>.dialogue.d.yml`): events, types and kinds of emphasis for dialogue files to import,
/// and nothing to play. Always valid, as a [`Dialogue`](crate::Dialogue) is.
///
/// A dialogue file imports it by itself. A game reads one to check that it handles the events
/// its dialogues may send ([`Declarations::all_events`]).
#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
// See `Dialogue` for `remote = "Self"`.
#[serde(remote = "Self", deny_unknown_fields)]
pub struct Declarations {
    #[serde(
        rename = "$schema",
        default,
        deserialize_with = "strict::some_string",
        skip_serializing_if = "Option::is_none"
    )]
    schema: Option<String>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    version: Option<FormatVersion>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    name: Option<DialogueName>,
    #[serde(
        default,
        deserialize_with = "strict::not_null",
        skip_serializing_if = "Imports::is_empty"
    )]
    imports: Imports,
    #[serde(
        default,
        deserialize_with = "strict::not_null",
        skip_serializing_if = "Types::is_empty"
    )]
    types: Types,
    #[serde(
        default,
        deserialize_with = "strict::not_null",
        skip_serializing_if = "Events::is_empty"
    )]
    events: Events,
    #[serde(
        default,
        deserialize_with = "strict::not_null",
        skip_serializing_if = "Emphases::is_empty"
    )]
    emphases: Emphases,
}

impl Declarations {
    /// Reads a declaration file without `imports` from YAML and checks it. Use
    /// [`Declarations::load`] for one with them.
    ///
    /// # Errors
    ///
    /// As [`Dialogue::from_yaml`](crate::Dialogue::from_yaml).
    pub fn from_yaml(source: &str) -> Result<Self, ParseDialogueError> {
        Self::read(source)?.checked(source)
    }

    /// Reads the declaration file at `path`, and every file it imports, and checks them. See
    /// [`Dialogue::load`](crate::Dialogue::load).
    ///
    /// # Errors
    ///
    /// The first file that cannot be read or is wrong, and why.
    pub fn load<E>(
        path: &str,
        read: impl FnMut(&str) -> Result<String, E>,
    ) -> Result<Self, LoadDialogueError>
    where
        E: Into<Box<dyn Error + Send + Sync>>,
    {
        Loader::new(read).declarations(path)
    }

    /// The file as written, its imports still to be read, and nothing checked.
    pub(crate) fn read(source: &str) -> Result<Self, ParseDialogueError> {
        if let Some(error) = format_version::unsupported_in_yaml(source) {
            return Err(error.into());
        }
        Ok(Self::deserialize(serde_yaml::Deserializer::from_str(
            source,
        ))?)
    }

    pub(crate) fn checked(self, source: &str) -> Result<Self, ParseDialogueError> {
        match self.validate() {
            Ok(()) => Ok(self),
            Err(mut errors) => {
                errors.locate(|location| locate::in_yaml(source, location));
                Err(errors.into())
            }
        }
    }

    fn validate(&self) -> Result<(), ValidationErrors> {
        let errors = Declared {
            types: &self.types,
            events: &self.events,
            imports: &self.imports,
        }
        .validate(None);
        ValidationErrors::new(errors).map_or(Ok(()), Err)
    }

    pub(crate) fn imports_mut(&mut self) -> &mut Imports {
        &mut self.imports
    }

    /// URL or path of the JSON Schema the file follows (`$schema`). Editor hint only.
    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    /// The format version the file declares (`version`); `None` when it declares none.
    pub fn version(&self) -> Option<FormatVersion> {
        self.version
    }

    /// The file's name (`name`), for people and tools.
    pub fn name(&self) -> Option<&DialogueName> {
        self.name.as_ref()
    }

    /// The declaration files it imports (`imports`), in the order they are written.
    pub fn imports(&self) -> &Imports {
        &self.imports
    }

    /// The record types it declares (`types`), in the order they are written.
    pub fn types(&self) -> &Types {
        &self.types
    }

    /// The events it declares (`events`), in the order they are written.
    pub fn events(&self) -> &Events {
        &self.events
    }

    /// The kinds of emphasis it declares (`emphases`), in the order they are written.
    pub fn emphases(&self) -> &Emphases {
        &self.emphases
    }

    /// The kinds of emphasis of the file and of all it imports, each once.
    pub fn all_emphases(&self) -> Vec<&EmphasisName> {
        imports::all_emphases(&self.emphases, &self.imports)
    }

    /// The event `name` refers to in this file.
    pub fn event(&self, name: &Qualified<EventName>) -> Option<&Event> {
        imports::find_event(name, &self.events, &self.imports)
    }

    /// What the types written in this file name.
    pub fn type_scope(&self) -> TypeScope {
        TypeScope::new(&self.types, &self.imports)
    }

    /// The events of the file and of all it imports, by the name each is declared with. Files
    /// that declare an event of the same name declare the same one.
    pub fn all_events(&self) -> Vec<DeclaredEvent<'_>> {
        imports::all_events(&self.events, &self.type_scope(), &self.imports)
    }
}

/// Reads YAML, as [`Declarations::from_yaml`].
impl FromStr for Declarations {
    type Err = ParseDialogueError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Declarations::from_yaml(s)
    }
}

/// Checks the file too, but reports a contradiction only as a message, without its position.
impl<'de> Deserialize<'de> for Declarations {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let declarations = Declarations::deserialize(deserializer)?;
        declarations.validate().map_err(serde::de::Error::custom)?;
        Ok(declarations)
    }
}

impl Serialize for Declarations {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Declarations::serialize(self, serializer)
    }
}

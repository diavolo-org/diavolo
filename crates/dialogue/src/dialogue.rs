pub(crate) mod actor_info;
mod de;
pub(crate) mod declarations;
pub(crate) mod dialogue_name;
pub(crate) mod emphases;
pub(crate) mod events;
pub(crate) mod format_version;
pub(crate) mod hidden_char;
pub(crate) mod ident;
pub(crate) mod imports;
pub(crate) mod js;
pub(crate) mod line;
pub(crate) mod line_location;
pub(crate) mod load;
pub(crate) mod name;
pub(crate) mod node;
pub(crate) mod node_key;
pub(crate) mod nodes;
pub(crate) mod params;
pub(crate) mod qualified;
pub(crate) mod texts;
pub(crate) mod type_scope;
pub(crate) mod types;
mod validate_impl;

pub use validate_impl::{SourcePosition, ValidationError, ValidationErrorKind, ValidationErrors};

use actor_info::{ActorCount, ActorInfo};
use de::strict;
use dialogue_name::DialogueName;
use emphases::{Emphases, EmphasisName};
use events::{Event, EventName, Events};
use format_version::{FormatVersion, UnsupportedVersionError};
use imports::{DeclaredEvent, Imports};
use line_location::DialogueLocation;
use load::{LoadDialogueError, Loader};
use node::Node;
use node_key::NodeKey;
use nodes::Nodes;
use params::Params;
use qualified::Qualified;
use type_scope::TypeScope;
use types::Types;

use serde::{Deserialize, Serialize};
use std::error::Error;
use std::str::FromStr;

/// A dialogue file, always valid: every way to make one checks it.
///
/// Read one with [`Dialogue::load`], together with the files it imports, or one without
/// `imports` with [`Dialogue::from_yaml`] (also `str::parse`). Both report every contradiction
/// with its position in the text; [`Deserialize`], also only for one without `imports`,
/// reports them as a message. To change one, take it apart with [`Dialogue::into_parts`]
/// and put it back with [`Dialogue::from_parts`], which checks it again.
#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
// `remote = "Self"` makes the derives inherent functions (`Dialogue::deserialize`), wrapped by
// the trait impls below so that deserializing checks the dialogue.
#[serde(remote = "Self", deny_unknown_fields)]
pub struct Dialogue {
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
    #[serde(default, skip_serializing_if = "ActorInfo::is_unspecified")]
    actor: ActorInfo,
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
        skip_serializing_if = "Params::is_empty"
    )]
    params: Params,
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
    nodes: Nodes,
}

/// Why a dialogue file could not be read: [`Dialogue::from_yaml`].
#[derive(thiserror::Error, Debug)]
pub enum ParseDialogueError {
    /// The file is not valid YAML, or a value is not in the form the format allows.
    #[error("YAML parsing error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    /// The file is well-formed, but contradicts itself: every contradiction found.
    #[error(transparent)]
    Validation(#[from] ValidationErrors),
    /// The file declares a format `version` this parser does not read. Reported before
    /// anything else in the file, which may use keys this parser does not know.
    #[error(transparent)]
    UnsupportedVersion(#[from] UnsupportedVersionError),
    /// The file is a declaration file (`.dialogue.d.yml`), which has no `nodes` to play. Read
    /// one with [`Declarations`](crate::Declarations).
    #[error(
        "this is a declaration file, which cannot be played: a dialogue file has `nodes`, \
         and imports a declaration file"
    )]
    Declarations,
}

/// The parts of a [`Dialogue`], free to change. [`Dialogue::from_parts`] checks them.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct DialogueParts {
    /// URL or path of the JSON Schema the file follows (`$schema`). Editor hint only: kept on
    /// round-trip, but it does not affect parsing or execution.
    pub schema: Option<String>,
    /// The format version the file declares (`version`); `None` when it declares none.
    pub version: Option<FormatVersion>,
    /// The dialogue's name (`name`), for people and tools; not used when running it.
    pub name: Option<DialogueName>,
    /// The `actor` section: how many actors speak.
    pub actor: ActorInfo,
    /// The files the dialogue imports (`imports`), in the order they are written.
    pub imports: Imports,
    /// The record types the params use by name (`types`), in the order they are written.
    pub types: Types,
    /// The params the host gives values for (`params`), in the order they are written.
    pub params: Params,
    /// The events the lines send to the host (`events`), in the order they are written.
    pub events: Events,
    /// The kinds of emphasis the texts use by name (`emphases`), in the order they are written.
    pub emphases: Emphases,
    /// The nodes (`nodes`), in the order they are written; `main` is where the dialogue starts.
    pub nodes: Nodes,
}

impl Dialogue {
    /// Reads a dialogue without `imports` from YAML and checks it. Use [`Dialogue::load`] for
    /// one with them, which is refused here: its files are needed to check it.
    ///
    /// # Errors
    ///
    /// [`ParseDialogueError::UnsupportedVersion`] if it declares a format version this parser
    /// does not read, [`ParseDialogueError::Declarations`] if it is a declaration file,
    /// [`ParseDialogueError::Yaml`] if it is not a dialogue file, and
    /// [`ParseDialogueError::Validation`] with every contradiction, each with its [position](ValidationError::position) in `source`.
    pub fn from_yaml(source: &str) -> Result<Self, ParseDialogueError> {
        Self::read(source)?.checked_in(source)
    }

    /// Reads the dialogue file at `path`, and every file it imports, and checks them.
    ///
    /// This crate reads no files itself: `read` gives the content of the file at a path, first
    /// of the one at `path`. Paths are written with `/`, with `.` and `..` resolved, and each
    /// file is read once. `path` may be empty for a dialogue that is in no file: its imports are
    /// then paths of their own. Which files may be read is up to `read`: an import can lead out
    /// of the directory of the dialogue (`../`), which matters for one the host does not trust.
    ///
    /// ```
    /// # use diavolo_dialogue::Dialogue;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let directory = std::env::temp_dir().join("diavolo-dialogue-load");
    /// # std::fs::create_dir_all(&directory)?;
    /// # std::fs::write(directory.join("game.dialogue.d.yml"), "events:\n  shake: {}\n")?;
    /// # std::fs::write(
    /// #     directory.join("intro.dialogue.yml"),
    /// #     "imports:\n  game: ./game.dialogue.d.yml\nnodes:\n  main:\n  - emit: game.shake\n",
    /// # )?;
    /// let dialogue = Dialogue::load("intro.dialogue.yml", |path| {
    ///     std::fs::read_to_string(directory.join(path))
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// The first file that cannot be read or is wrong, and why: as [`Dialogue::from_yaml`].
    pub fn load<E>(
        path: &str,
        read: impl FnMut(&str) -> Result<String, E>,
    ) -> Result<Self, LoadDialogueError>
    where
        E: Into<Box<dyn Error + Send + Sync>>,
    {
        Loader::new(read).dialogue(path)
    }

    /// The dialogue as written, its imports still to be read, and nothing checked.
    fn read(source: &str) -> Result<Self, ParseDialogueError> {
        if let Some(error) = format_version::unsupported_in_yaml(source) {
            return Err(error.into());
        }
        // Not through `Deserialize`, so that a failed check stays a
        // `ParseDialogueError::Validation`.
        Dialogue::deserialize(serde_yaml::Deserializer::from_str(source)).map_err(|error| {
            if load::is_declarations(source) {
                ParseDialogueError::Declarations
            } else {
                error.into()
            }
        })
    }

    fn checked_in(self, source: &str) -> Result<Self, ParseDialogueError> {
        Ok(self.checked(|location| de::locate::in_yaml(source, location))?)
    }

    fn imports_mut(&mut self) -> &mut Imports {
        &mut self.imports
    }

    /// Puts a dialogue together from its parts and checks it.
    ///
    /// # Errors
    ///
    /// Every contradiction, without [positions](ValidationError::position): there is no text.
    pub fn from_parts(parts: DialogueParts) -> Result<Self, ValidationErrors> {
        let DialogueParts {
            schema,
            version,
            name,
            actor,
            imports,
            types,
            params,
            events,
            emphases,
            nodes,
        } = parts;
        Dialogue {
            schema,
            version,
            name,
            actor,
            imports,
            types,
            params,
            events,
            emphases,
            nodes,
        }
        .checked(|_| None)
    }

    /// Takes the dialogue apart, e.g. to change it and put it back with
    /// [`Dialogue::from_parts`].
    pub fn into_parts(self) -> DialogueParts {
        let Dialogue {
            schema,
            version,
            name,
            actor,
            imports,
            types,
            params,
            events,
            emphases,
            nodes,
        } = self;
        DialogueParts {
            schema,
            version,
            name,
            actor,
            imports,
            types,
            params,
            events,
            emphases,
            nodes,
        }
    }

    /// The dialogue if it is valid, else every contradiction, each with the position `position`
    /// finds for its line.
    fn checked(
        self,
        position: impl Fn(&DialogueLocation) -> Option<SourcePosition>,
    ) -> Result<Self, ValidationErrors> {
        let Err(mut errors) = self.validate() else {
            return Ok(self);
        };
        errors.locate(position);
        Err(errors)
    }

    /// URL or path of the JSON Schema the file follows (`$schema`). Editor hint only: kept on
    /// round-trip, but it does not affect parsing or execution.
    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    /// The format version the file declares (`version`); `None` when it declares none, which
    /// is read as any version this parser reads.
    pub fn version(&self) -> Option<FormatVersion> {
        self.version
    }

    /// The dialogue's name (`name`), for people and tools; not used when running it.
    pub fn name(&self) -> Option<&DialogueName> {
        self.name.as_ref()
    }

    /// The `actor` section as written. See [`Dialogue::actor_count`] for the count itself.
    pub fn actor(&self) -> &ActorInfo {
        &self.actor
    }

    /// The files the dialogue imports (`imports`), in the order they are written.
    pub fn imports(&self) -> &Imports {
        &self.imports
    }

    /// The record types the params use by name (`types`), in the order they are written.
    pub fn types(&self) -> &Types {
        &self.types
    }

    /// The params the host gives values for (`params`), in the order they are written.
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The events the lines send to the host (`events`), in the order they are written.
    pub fn events(&self) -> &Events {
        &self.events
    }

    /// The kinds of emphasis the texts use by name (`emphases`), in the order they are written.
    pub fn emphases(&self) -> &Emphases {
        &self.emphases
    }

    /// The nodes (`nodes`), in the order they are written; `main` is where the dialogue starts.
    pub fn nodes(&self) -> &Nodes {
        &self.nodes
    }

    /// The node `name` refers to in this file: one of its own, or of a dialogue it imports.
    pub fn node(&self, name: &Qualified<NodeKey>) -> Option<&Node> {
        match &name.import {
            None => self.nodes.get(&name.name),
            Some(import) => self.imports.file(import)?.node(&name.name),
        }
    }

    /// The event `name` refers to in this file: one of its own, or of a file it imports.
    pub fn event(&self, name: &Qualified<EventName>) -> Option<&Event> {
        imports::find_event(name, &self.events, &self.imports)
    }

    /// What the types written in this file name.
    pub fn type_scope(&self) -> TypeScope {
        TypeScope::new(&self.types, &self.imports)
    }

    /// Every event the dialogue may send to the host: those it and all it imports declare, by
    /// the name each is declared with. Files that declare an event of the same name declare the
    /// same one.
    pub fn all_events(&self) -> Vec<DeclaredEvent<'_>> {
        imports::all_events(&self.events, &self.type_scope(), &self.imports)
    }

    /// Every kind of emphasis the dialogue may show: those it and all it imports declare, each
    /// once.
    pub fn all_emphases(&self) -> Vec<&EmphasisName> {
        imports::all_emphases(&self.emphases, &self.imports)
    }

    /// The number of actors, [`ActorCount::DEFAULT`] when `actor.count` is not written.
    pub fn actor_count(&self) -> ActorCount {
        self.actor.count()
    }

    /// Whether any line shows a system message (`options.kind: system`): a `message`, a
    /// `confirm`, or a `choice`'s or a `selection`'s `options.message`. The lines of every
    /// dialogue it imports count, called or not. A host that runs dialogues it did not write
    /// itself (e.g. written by an AI agent) refuses these, so that only the game shows system
    /// messages.
    pub fn has_system_messages(&self) -> bool {
        let imported = self.imports.all_files();
        let imported = imported.iter().filter_map(|file| file.dialogue());
        std::iter::once(self)
            .chain(imported.map(|dialogue| &**dialogue))
            .flat_map(|dialogue| dialogue.nodes.iter())
            .flat_map(|(_, node)| node.iter())
            .filter_map(|line| line.r#type.message())
            .any(|message| message.is_system())
    }
}

/// Reads YAML, as [`Dialogue::from_yaml`].
impl FromStr for Dialogue {
    type Err = ParseDialogueError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Dialogue::from_yaml(s)
    }
}

/// Checks the dialogue too, but a contradiction can only be reported as a message here, without
/// its position: use [`Dialogue::from_yaml`] to get
/// [`ValidationErrors`].
impl<'de> Deserialize<'de> for Dialogue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let dialogue = Dialogue::deserialize(deserializer)?;
        dialogue.validate().map_err(serde::de::Error::custom)?;
        Ok(dialogue)
    }
}

impl Serialize for Dialogue {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        Dialogue::serialize(self, serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Owner;

    /// The kind of the first validation error, which must be the only error.
    fn only_validation_error(result: Result<Dialogue, ParseDialogueError>) -> ValidationError {
        match result {
            Err(ParseDialogueError::Validation(errors)) => {
                let errors = errors.into_vec();
                assert_eq!(errors.len(), 1, "{errors:?}");
                errors.into_iter().next().unwrap()
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn serde_default() {
        let raw_dialogue = r#"
nodes:
  main: []
"#
        .trim_start();
        let default_dialogue = Dialogue::default();
        let deserialized: Dialogue = serde_yaml::from_str(raw_dialogue).unwrap();
        assert_eq!(deserialized, default_dialogue);
        let serialized = serde_yaml::to_string(&default_dialogue).unwrap();
        assert_eq!(serialized, raw_dialogue);
    }

    #[test]
    fn schema_field_round_trip() {
        let raw_dialogue = r#"
$schema: https://example.com/dialogue.schema.json
nodes:
  main: []
"#
        .trim_start();
        let parsed: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(
            parsed.schema(),
            Some("https://example.com/dialogue.schema.json")
        );
        let serialized = serde_yaml::to_string(&parsed).unwrap();
        assert_eq!(serialized, raw_dialogue);
    }

    #[test]
    fn version_round_trips_after_schema() {
        let raw_dialogue =
            "$schema: ./dialogue.schema.json\nversion: '0.0'\nname: n\nnodes:\n  main: []\n";
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(dialogue.version(), Some(FormatVersion::CURRENT));
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), raw_dialogue);
        assert_eq!(
            Dialogue::from_parts(dialogue.clone().into_parts()),
            Ok(dialogue)
        );
        let without: Dialogue = "nodes:\n  main: []\n".parse().unwrap();
        assert_eq!(without.version(), None);
    }

    #[test]
    fn a_newer_version_is_reported_before_unknown_keys() {
        for raw_dialogue in [
            "future: {}\nversion: '0.7'\nnodes:\n  main: []\n",
            "version: '1.0'\nnodes:\n  main:\n  - future_line: x\n",
        ] {
            let result = raw_dialogue.parse::<Dialogue>();
            let Err(ParseDialogueError::UnsupportedVersion(error)) = &result else {
                panic!("{raw_dialogue}: {result:?}");
            };
            assert!(error.is_newer());
            assert!(
                error
                    .to_string()
                    .ends_with("update diavolo to read this file"),
                "{error}"
            );
        }
        // Through `Deserialize`, where the file is not read ahead, it is a message.
        let error = serde_yaml::from_str::<Dialogue>("version: '0.7'\nnodes:\n  main: []\n")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("format version 0.7 is not supported"),
            "{error}"
        );
    }

    #[test]
    fn version_must_be_a_quoted_major_dot_minor() {
        for (version, expected) in [
            (
                "0.0",
                "'version' must be a string, but it is the number 0; to use it as a string, quote it",
            ),
            (
                "'1'",
                "'1' is not a format version: write MAJOR.MINOR, e.g. '0.0'",
            ),
            ("'1.0.0'", "'1.0.0' is not a format version"),
            ("~", "a key that is written must have a value"),
        ] {
            let raw_dialogue = format!("version: {version}\nnodes:\n  main: []\n");
            let result = raw_dialogue.parse::<Dialogue>();
            assert!(
                matches!(result, Err(ParseDialogueError::Yaml(_))),
                "{version}: {result:?}"
            );
            let error = result.unwrap_err().to_string();
            assert!(error.contains(expected), "{version}: {error}");
        }
    }

    #[test]
    fn explicit_actor_serializing() {
        let raw_dialogue = r#"
actor:
  count: 1
nodes:
  main: []
"#
        .trim_start();
        let deserialized: Dialogue = serde_yaml::from_str(raw_dialogue).unwrap();
        assert!(!deserialized.actor().is_unspecified());
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(raw_dialogue, serialized);
    }

    #[test]
    fn parse_no_main() {
        let raw_dialogue = r#"
actor:
  count: 1
nodes:
  foo:
  - message:
      en: Hello
    owner: 0
"#
        .trim_start();
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(matches!(result, Err(ParseDialogueError::Yaml(_))));
        let error = result.unwrap_err().to_string();
        assert!(error.contains("no 'main' node"), "{error}");
    }

    #[test]
    fn parse_duplicate_node_name() {
        let raw_dialogue = "nodes:\n  main: []\n  foo:\n  - return: x\n  foo:\n  - return: y\n";
        let result = raw_dialogue.parse::<Dialogue>();
        assert!(
            matches!(result, Err(ParseDialogueError::Yaml(_))),
            "{result:?}"
        );
        let error = result.unwrap_err().to_string();
        assert!(error.contains("node 'foo' is defined twice"), "{error}");
    }

    #[test]
    fn parse_owner_out_of_range() {
        let raw_dialogue = r#"
nodes:
  main:
  - message: Hello
    owner: 1
"#
        .trim_start();
        let error = only_validation_error(raw_dialogue.parse());
        assert!(matches!(
            error.kind(),
            ValidationErrorKind::OwnerOutOfRange { .. }
        ));
        assert_eq!(
            error.to_string(),
            "Owner 1 is not an actor: actor.count is 0 at main[0] (line 3, column 5)"
        );
    }

    #[test]
    fn parse_confirm_owner_out_of_range() {
        let raw_dialogue = r#"
actor:
  count: 2
nodes:
  main:
  - confirm: OK?
    owner: 1
  - confirm: OK?
    owner: 2
"#
        .trim_start();
        let error = only_validation_error(raw_dialogue.parse());
        assert_eq!(
            error.kind(),
            &ValidationErrorKind::OwnerOutOfRange {
                owner: Owner::new(2),
                count: ActorCount::new(2),
            }
        );
        assert_eq!(
            error.to_string(),
            "Owner 2 is not an actor: actor.count is 2 at main[1] (line 7, column 5)"
        );
    }

    #[test]
    fn messages_without_owner_need_no_actor() {
        let raw_dialogue = r#"
nodes:
  main:
  - message: It was a quiet night.
  - confirm: Save the game?
    options:
      message:
        kind: system
  - choice: [a, b]
    options:
      message:
        texts: Which one?
"#
        .trim_start();
        let dialogue = raw_dialogue.parse::<Dialogue>().unwrap();
        assert_eq!(dialogue.actor_count(), ActorCount::new(0));
        let owners: Vec<_> = dialogue
            .nodes()
            .main()
            .iter()
            .map(|line| line.r#type.message().unwrap().owner())
            .collect();
        assert_eq!(owners, [None, None, None]);
        assert!(dialogue.has_system_messages());
    }

    #[test]
    fn parse_actor_zero() {
        let raw_dialogue = r#"
actor:
  count: 0
nodes:
  main:
  - message:
      en: Actor 0 does not exist because actor.count is 0.
    owner: 0
"#
        .trim_start();
        let error = only_validation_error(raw_dialogue.parse());
        assert_eq!(
            error.to_string(),
            "Owner 0 is not an actor: actor.count is 0 at main[0] (line 5, column 5)"
        );
    }

    #[test]
    fn system_message_must_not_have_owner() {
        for raw_dialogue in [
            "actor:\n  count: 1\nnodes:\n  main:\n  - message: Saved.\n    owner: 0\n    options:\n      kind: system\n",
            "actor:\n  count: 1\nnodes:\n  main:\n  - choice: [a]\n    options:\n      message:\n        texts: Pick\n        owner: 0\n        options:\n          kind: system\n",
        ] {
            let error = only_validation_error(raw_dialogue.parse());
            assert_eq!(
                error.kind(),
                &ValidationErrorKind::SystemMessageWithOwner {
                    owner: Owner::new(0)
                },
                "{raw_dialogue}"
            );
        }
    }

    #[test]
    fn system_messages_are_found_in_any_node() {
        let plain: Dialogue = "nodes:\n  main:\n  - message: hi\n".parse().unwrap();
        assert!(!plain.has_system_messages());

        let speech: Dialogue =
            "nodes:\n  main:\n  - message: hi\n    options:\n      kind: speech\n"
                .parse()
                .unwrap();
        assert!(!speech.has_system_messages());

        let system: Dialogue =
            "nodes:\n  main: []\n  other:\n  - message: Saved.\n    options:\n      kind: system\n"
                .parse()
                .unwrap();
        assert!(system.has_system_messages());
    }

    #[test]
    fn unknown_face_tag_is_rejected() {
        let error = "nodes:\n  main:\n  - message: hi\n    options:\n      face_tag: hapy\n"
            .parse::<Dialogue>()
            .unwrap_err();
        assert!(
            error.to_string().contains("unknown face tag \"hapy\""),
            "{error}"
        );
    }

    #[test]
    fn unknown_message_kind_is_rejected() {
        let result = "nodes:\n  main:\n  - message: hi\n    options:\n      kind: narrator\n"
            .parse::<Dialogue>();
        assert!(
            matches!(result, Err(ParseDialogueError::Yaml(_))),
            "{result:?}"
        );
    }

    #[test]
    fn parse_invalid_timeout() {
        for timeout in ["-1.0", "1e30"] {
            let raw_dialogue = format!(
                "nodes:\n  main:\n  - choice: [a, b]\n    options:\n      timeout: {timeout}\n"
            );
            let result = raw_dialogue.parse::<Dialogue>();
            assert!(
                matches!(result, Err(ParseDialogueError::Yaml(_))),
                "timeout {timeout}: {result:?}"
            );
        }
    }

    #[test]
    fn parse_choice_default_not_found() {
        let raw_dialogue = r#"
nodes:
  main:
  - choice:
      foo: Foo
      bar: Bar
    options:
      default: baz
"#
        .trim_start();
        let error = only_validation_error(raw_dialogue.parse());
        assert!(matches!(
            error.kind(),
            ValidationErrorKind::ChoiceDefaultNotFound { .. }
        ));
        assert_eq!(
            error.to_string(),
            "Choice default 'baz' is not one of the item keys at main[0] (line 3, column 5)"
        );

        let raw_dialogue =
            "nodes:\n  main:\n  - choice: [a, b]\n    options:\n      default: '1'\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_ok());
    }

    #[test]
    fn parse_choice_with_items_of_an_expression_leaves_its_default_to_the_runner() {
        let raw_dialogue =
            "nodes:\n  main:\n  - choice: items\n    options:\n      default: anything\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_ok());
        let raw_dialogue =
            "nodes:\n  main:\n  - choice: [a]\n    options:\n      default: anything\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_err());
    }

    #[test]
    fn parse_choice_item_conditions() {
        let choice = |choice: &str, options: &str| {
            format!("nodes:\n  main:\n  - choice: {choice}\n    options: {{ {options} }}\n")
                .parse::<Dialogue>()
        };
        let kind = |result| only_validation_error(result).kind().clone();

        assert_eq!(
            kind(choice("[a, b]", "items: { '2': { if: x } }")),
            ValidationErrorKind::ChoiceItemNotFound { key: "2".into() }
        );
        for condition in ["if", "enabled"] {
            let options = format!("default: '1', items: {{ '1': {{ {condition}: x }} }}");
            assert_eq!(
                kind(choice("[a, b]", &options)),
                ValidationErrorKind::ChoiceDefaultConditional {
                    default: "1".into()
                }
            );
        }
        assert_eq!(
            kind(choice("items", "items: { a: { if: x } }")),
            ValidationErrorKind::ChoiceOptionNamesItemsOfExpression
        );
        // A default with no condition can always be selected, though it is listed.
        let options = "default: '1', items: { '0': { if: x }, '1': {} }";
        assert!(choice("[a, b]", options).is_ok());

        let error = choice("[a]", "items: { '0': { if: 'x &&' } }").unwrap_err();
        assert!(error.to_string().contains("syntax error"), "{error}");
        let error = choice("[a]", "items: { '0': }").unwrap_err();
        assert!(
            (error.to_string()).contains("'items.0' must have a value: write `{}`"),
            "{error}"
        );
    }

    #[test]
    fn a_kind_of_emphasis_must_be_declared() {
        let parse = |line: &str| {
            format!("emphases: [danger]\nnodes:\n  main:\n  - {line}\n").parse::<Dialogue>()
        };
        for line in [
            "message: <em kind=KIND>a</em>",
            "confirm: <ruby reading=b><em kind=KIND>a</em></ruby>",
            "input: { en: a, ja: <em kind=KIND>a</em> }",
            "choice: [<em kind=KIND>a</em>]",
            "choice: [a]\n    options: { message: { texts: <em kind=KIND>a</em> } }",
            "confirm: a\n    options: { response: { yes: <em kind=KIND>a</em>, no: b } }",
        ] {
            let of = |kind: &str| parse(&line.replace("KIND", kind));
            assert!(of("danger").is_ok(), "{line}");
            assert_eq!(
                only_validation_error(of("dangre")).kind(),
                &ValidationErrorKind::UndeclaredEmphasis {
                    kind: "dangre".parse().unwrap()
                },
                "{line}"
            );
            assert!(matches!(
                only_validation_error(of("game.danger")).kind(),
                ValidationErrorKind::UndeclaredImport { .. }
            ));
        }
    }

    #[test]
    fn kinds_of_emphasis_can_be_imported() {
        let load = |kind: &str| {
            let main = format!(
                "imports: {{ game: ./game.dialogue.d.yml }}\nemphases: [own, item]\nnodes:\n  main:\n  - message: <em kind={kind}>a</em>\n"
            );
            Dialogue::load("main.dialogue.yml", |path| {
                Ok::<_, String>(match path {
                    "main.dialogue.yml" => main.clone(),
                    _ => "emphases: [danger, item]\n".to_owned(),
                })
            })
        };
        let dialogue = load("game.danger").unwrap();
        let all: Vec<_> = dialogue.all_emphases().into_iter().cloned().collect();
        assert_eq!(all, ["own", "item", "danger"]);
        assert_eq!(dialogue.clone().into_parts().emphases.len(), 2);

        let error = load("game.own").unwrap_err().to_string();
        assert!(error.contains("game.own"), "{error}");
        // What a file imports is used by the name of the import.
        assert!(load("danger").is_err());
    }

    #[test]
    fn only_a_message_may_pause() {
        let main = |line: &str| format!("nodes:\n  main:\n  - {line}\n").parse::<Dialogue>();
        for line in [
            "message: a<pause seconds=1>",
            "confirm: a<pause seconds=1>",
            "input: a<pause seconds=1>",
            "choice: [a]\n    options: { message: { texts: a<pause seconds=1> } }",
            "choice: [<em>a</em>]",
        ] {
            assert!(main(line).is_ok(), "{line}");
        }
        for line in [
            "choice: [a, b<pause seconds=1>]",
            "selection: { a: { en: a, ja: b<pause seconds=1> } }",
            "confirm: a\n    options: { response: { yes: a, no: b<pause seconds=1> } }",
        ] {
            assert_eq!(
                only_validation_error(main(line)).kind(),
                &ValidationErrorKind::PauseOutsideMessage {
                    text: "b<pause seconds=1>".into()
                },
                "{line}"
            );
        }
        // These are no text that is shown, or are plain.
        assert!(main("goto: '${\"0\"}<em>'").is_ok());
        assert!(main("input: a\n    options: { hint: <em> }").is_ok());
    }

    #[test]
    fn parse_selection_with_items_of_an_expression_names_no_item() {
        let raw_dialogue =
            "nodes:\n  main:\n  - selection: items\n    options:\n      min: 3\n      max: 1\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_err(), "min above max");
        // `min` is checked against the items only once they are known.
        let raw_dialogue = "nodes:\n  main:\n  - selection: items\n    options:\n      min: 3\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_ok());

        let raw_dialogue = "nodes:\n  main:\n  - selection: items\n    options:\n      quantity:\n        items:\n          a: { max: 3 }\n      initial: { a: 1 }\n";
        let error = raw_dialogue.parse::<Dialogue>().unwrap_err().to_string();
        assert!(
            error.contains(
                "Selection items come from an expression, so options.initial cannot name them: give each item's initial in the expression"
            ),
            "{error}"
        );
        assert!(
            error.contains("options.quantity.items cannot name them: give each item's min and max"),
            "{error}"
        );
    }

    #[test]
    fn parse_selection_checks_initial_and_min_against_the_items() {
        let raw_dialogue =
            "nodes:\n  main:\n  - selection: [a, b]\n    options:\n      initial: ['1', '2']\n";
        let error = only_validation_error(raw_dialogue.parse());
        assert_eq!(
            error.to_string(),
            "Selection initial '2' is not one of the item keys at main[0] (line 3, column 5)"
        );

        let raw_dialogue = "nodes:\n  main:\n  - selection: [a, b]\n    options:\n      min: 3\n";
        let error = only_validation_error(raw_dialogue.parse());
        assert!(matches!(
            error.kind(),
            ValidationErrorKind::SelectionMinAboveItems { min: 3, count: 2 }
        ));

        let raw_dialogue = "nodes:\n  main:\n  - selection: [a, b]\n    options:\n      initial: ['1']\n      min: 2\n      max: 5\n";
        assert!(raw_dialogue.parse::<Dialogue>().is_ok());

        let raw_dialogue = "nodes:\n  main:\n  - selection: [a, b]\n    options:\n      quantity:\n        items:\n          '2': { max: 3 }\n      initial: { '3': 0 }\n";
        let error = raw_dialogue.parse::<Dialogue>().unwrap_err().to_string();
        assert!(
            error.contains("Selection initial '3' is not one of the item keys")
                && error.contains(
                    "Selection quantity.items has '2', which is not one of the item keys"
                ),
            "{error}"
        );
    }

    #[test]
    fn javascript_with_a_syntax_error_is_a_parse_error() {
        // Each broken line comes after `exit: 0`, so it would never be reached when run.
        for (lines, expected) in [
            (
                "  - if: 'let a = 1; a'\n    exit: 0\n",
                "nodes.main[1]: if: JavaScript syntax error",
            ),
            (
                "  - if: 'a &&'\n    message: hi\n",
                "nodes.main[1]: if: JavaScript syntax error: unexpected token ')', primary \
                 expression at the end",
            ),
            (
                "  - return: 'a; b'\n",
                "nodes.main[1].return: JavaScript syntax error",
            ),
            (
                "  - exit: '1); (2'\n",
                "nodes.main[1].exit: it is not a single expression",
            ),
            (
                "  - id: a\n    compute: 'x +\n\n      y z'\n",
                "nodes.main[1].compute: JavaScript syntax error: ",
            ),
            ("  - set: { gold: gold -= 1 }\n", "cannot assign"),
            (
                "  - message: 'a ${gold -= 1}'\n",
                "'a ${gold -= 1}': an expression cannot assign: change a param with a `set` line \
                 (at line 1, column 5)",
            ),
            (
                "  - message: 'hi ${name'\n",
                "is not a valid template literal",
            ),
        ] {
            let raw_dialogue = format!("nodes:\n  main:\n  - exit: 0\n{lines}");
            let error = raw_dialogue.parse::<Dialogue>().unwrap_err().to_string();
            assert!(error.contains(expected), "{lines}: {error}");
        }
    }

    /// The messages of the validation errors of a dialogue with `gold` and `hp` to change, and
    /// `name`, which nothing may.
    fn mutates_errors(nodes: &str) -> Vec<String> {
        let params = "{ gold: mut integer, hp: mut integer, bag: mut map<integer>, name: string }";
        match format!("params: {params}\nnodes:\n{nodes}").parse::<Dialogue>() {
            Ok(_) => Vec::new(),
            Err(ParseDialogueError::Validation(errors)) => {
                errors.iter().map(ToString::to_string).collect()
            }
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_node_says_what_it_changes() {
        let valid = "  main:\n  - set: { gold: 1 }\n  - call: buy\n  \
                     buy:\n    mutates: [gold, bag, hp]\n    lines:\n    \
                     - set: { gold: 1, bag.a: 1 }\n    - call: heal\n    - call: look\n  \
                     heal:\n    mutates: [hp]\n    lines:\n    - set: { hp: 1 }\n  \
                     look:\n  - message: ${gold}\n";
        assert_eq!(mutates_errors(valid), Vec::<String>::new());

        assert_eq!(
            mutates_errors("  main: []\n  buy:\n  - set: { bag.a: 1, bag.b: 2 }\n"),
            ["node 'buy' changes 'bag' without saying so: \
              add it to the node's `mutates`, as in `mutates: [bag]` at buy[0] \
              (line 5, column 5)"]
        );
        assert_eq!(
            mutates_errors(
                "  main: []\n  shop:\n  - call: buy\n  \
                 buy:\n    mutates: [gold]\n    lines: []\n"
            ),
            [
                "node 'shop' calls 'buy', which may change 'gold', without saying so: \
              add it to the `mutates` of 'shop' too at shop[0] (line 5, column 5)"
            ]
        );
        assert_eq!(
            mutates_errors(
                "  main: []\n  a:\n    mutates:\n    - name\n    - gone\n    lines: []\n"
            ),
            [
                "`mutates` names 'name', which is not `mut` at nodes.a.mutates (line 6, column 5)",
                "`mutates` names 'gone', which is not declared under the dialogue's `params` \
                 at nodes.a.mutates (line 6, column 5)",
            ]
        );
    }

    #[test]
    fn a_node_says_what_the_items_of_its_choices_change() {
        for options in ["{ call: buy }", "{ items: { a: { call: buy } } }"] {
            let choice = format!("- choice: {{ a: A }}\n    options: {options}\n");
            let buy = "  buy:\n    mutates: [gold]\n    lines: []\n";
            let errors = mutates_errors(&format!("  main: []\n  shop:\n  {choice}{buy}"));
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert!(errors[0].starts_with("node 'shop' calls 'buy', which may change 'gold'"));
            let errors = mutates_errors(&format!("  main:\n  {choice}{buy}"));
            assert_eq!(errors, Vec::<String>::new());
        }
    }

    /// `main` may change every `mut` param, so what calls it may too.
    #[test]
    fn a_call_of_main_may_change_everything() {
        let errors = mutates_errors("  main: []\n  again:\n  - call: main\n");
        assert_eq!(errors.len(), 3, "{errors:?}");
        let said = "  main: []\n  again:\n    mutates: [gold, hp, bag]\n    lines:\n    \
                    - call: main\n";
        assert_eq!(mutates_errors(said), Vec::<String>::new());
        assert_eq!(
            mutates_errors("  main:\n  - call: main\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn parse_call_target_not_found() {
        let raw_dialogue = "nodes:\n  main:\n  - return: x\n  - call: nowhere\n";
        let error = only_validation_error(raw_dialogue.parse());
        assert!(matches!(
            error.kind(),
            ValidationErrorKind::CallTargetNotFound { .. }
        ));
        assert_eq!(
            error.to_string(),
            "call target 'nowhere' is not a node at main[1] (line 4, column 5)"
        );
        assert_eq!(
            error.location(),
            &line_location::LineLocation::new(node_key::NodeKey::main(), 1)
        );
        assert_eq!(error.position(), Some(SourcePosition::new(4, 5)));

        for target in ["foo", "main", "'${\"nowhere\"}'", r"'\x66oo'"] {
            let raw_dialogue = format!("nodes:\n  main:\n  - call: {target}\n  foo: []\n");
            assert!(raw_dialogue.parse::<Dialogue>().is_ok(), "{target}");
        }
    }

    #[test]
    fn call_args_must_match_the_called_nodes_params() {
        let raw_dialogue = r#"
nodes:
  main:
  - call: greet
    args:
      name: '"Alice"'
      loud: true
  - call: '${"greet"}'
  - call: greet
    args:
      name: x
      times: 2
  greet:
    params:
      name: string
      times: integer
    lines:
    - message: '${params.name}'
"#;
        let errors: Vec<String> = match raw_dialogue.parse::<Dialogue>() {
            Err(ParseDialogueError::Validation(errors)) => {
                errors.iter().map(|e| e.to_string()).collect()
            }
            other => panic!("{other:?}"),
        };
        // The template target is left to the runner; the last call is right.
        assert_eq!(
            errors,
            [
                "call of 'greet' gives arg 'loud', which is not one of its params at main[0] \
                 (line 4, column 5)",
                "call of 'greet' gives no arg for its param 'times' at main[0] (line 4, column 5)",
            ]
        );
    }

    #[test]
    fn events_sent_must_fit_their_declarations() {
        let result = Dialogue::from_yaml(
            "events:
  start_battle:
    params:
      enemy: string
    result: Outcome
nodes:
  main:
  - emit: walk_to
  - await: start_battle
    args:
      foe: 1
",
        );
        let errors: Vec<String> = match result {
            Err(ParseDialogueError::Validation(errors)) => {
                errors.iter().map(ToString::to_string).collect()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            errors,
            [
                "the result has type 'Outcome', which is not declared under `types` \
                 at events.start_battle (line 3, column 5)",
                "event 'walk_to' is not declared under `events` at main[0] (line 8, column 5)",
                "line sending event 'start_battle' gives arg 'foe', which is not one of its \
                 params at main[1] (line 9, column 5)",
                "line sending event 'start_battle' gives no arg for its param 'enemy' \
                 at main[1] (line 9, column 5)",
            ]
        );
    }

    #[test]
    fn a_dialogue_with_events_round_trips() {
        let raw_dialogue = "events:
  start_battle:
    params:
      enemy: string
    result: string
  fade_out: {}
nodes:
  main:
  - emit: fade_out
  - id: battle
    await: start_battle
    args:
      enemy: '\"slime\"'
";
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), raw_dialogue);
        assert_eq!(
            Dialogue::from_parts(dialogue.clone().into_parts()).unwrap(),
            dialogue
        );
    }

    #[test]
    fn a_dialogue_with_node_params_round_trips() {
        let raw_dialogue = "nodes:
  main:
  - call: greet
    args:
      name: player
  greet:
    params:
      name: string
    lines:
    - message: hi
";
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), raw_dialogue);
    }

    #[test]
    fn only_a_call_takes_args() {
        for line in [
            "return: x\n    args:\n      a: 1",
            "args:\n      a: 1\n    goto: 0",
        ] {
            let raw_dialogue = format!("nodes:\n  main:\n  - {line}\n");
            let error = raw_dialogue.parse::<Dialogue>().unwrap_err().to_string();
            assert!(
                error.contains("'args' can only be used with 'call'"),
                "{line}: {error}"
            );
        }
        let args_first = "nodes:\n  main:\n  - args:\n      n: 1\n    call: foo\n  foo:\n    params:\n      n: integer\n    lines: []\n";
        assert!(args_first.parse::<Dialogue>().is_ok());
    }

    #[test]
    fn a_set_changes_only_what_is_declared_mut() {
        let with_set = |target: &str| {
            format!(
                "types:\n  Item:\n    n: integer\n    tags: list<string>\n\
                 params:\n  gold: mut integer\n  name: string\n  bag: mut map<Item>\n\
                 nodes:\n  main:\n  - set:\n      {target}: 1\n"
            )
        };
        for target in [
            "gold",
            "bag",
            "bag.potion",
            "bag.potion.n",
            "bag.potion.tags",
        ] {
            let result = with_set(target).parse::<Dialogue>();
            assert!(result.is_ok(), "{target}: {result:?}");
        }
        for (target, expected) in [
            ("glod", "param 'glod' is not declared under `params`"),
            ("name", "param 'name' is not declared `mut`"),
            (
                "gold.a",
                "'gold' is of type integer, which holds no other values",
            ),
            ("bag.potion.m", "type 'Item' has no field 'm'"),
            (
                "bag.potion.tags.a",
                "'bag.potion.tags' is a list, which is changed only as a whole",
            ),
        ] {
            let error = only_validation_error(with_set(target).parse());
            assert_eq!(
                error.to_string(),
                format!("set of '{target}': {expected} at main[0] (line 11, column 5)")
            );
        }
    }

    #[test]
    fn a_compute_needs_an_id() {
        let error = only_validation_error("nodes:\n  main:\n  - compute: 1\n".parse());
        assert_eq!(error.kind(), &ValidationErrorKind::ComputeWithoutId);
        assert!(
            "nodes:\n  main:\n  - id: a\n    compute: 1\n"
                .parse::<Dialogue>()
                .is_ok()
        );
    }

    #[test]
    fn parse_goto_target_not_found() {
        let raw_dialogue =
            "nodes:\n  main:\n  - return: x\n  other:\n  - return: x\n  - goto: nowhere\n";
        let error = only_validation_error(raw_dialogue.parse());
        assert!(matches!(
            error.kind(),
            ValidationErrorKind::GotoTargetNotFound { .. }
        ));
        assert_eq!(
            error.to_string(),
            "goto target 'nowhere' is not a line of node 'other' at other[1] (line 6, column 5)"
        );
    }

    #[test]
    fn parse_empty_call_target() {
        let result = "nodes:\n  main:\n  - call: ''\n".parse::<Dialogue>();
        assert!(
            matches!(result, Err(ParseDialogueError::Yaml(_))),
            "{result:?}"
        );
    }

    #[test]
    fn parse_duplicate_line_id() {
        let raw_dialogue = r#"
nodes:
  main:
  - id: a
    message: one
  - return: x
  - id: a
    message: two
  other:
  - id: a
    message: same id in another node is fine
"#
        .trim_start();
        let error = only_validation_error(raw_dialogue.parse());
        assert!(matches!(
            error.kind(),
            ValidationErrorKind::DuplicateLineId { .. }
        ));
        assert_eq!(
            error.to_string(),
            "Duplicate line id 'a' (first defined at main[0]) at main[2] (line 6, column 5)"
        );
    }

    #[test]
    fn every_contradiction_is_reported_in_line_order() {
        let raw_dialogue = r#"
nodes:
  main:
  - goto: nowhere
  - call: nobody
  other:
  - message: hi
    owner: 3
"#
        .trim_start();
        let Err(ParseDialogueError::Validation(errors)) = raw_dialogue.parse::<Dialogue>() else {
            panic!("expected validation errors");
        };
        let locations: Vec<String> = errors
            .iter()
            .map(|error| format!("{} {:?}", error.location(), error.position()))
            .collect();
        assert_eq!(
            locations,
            [
                "main[0] Some(SourcePosition { line: 3, column: 5 })",
                "main[1] Some(SourcePosition { line: 4, column: 5 })",
                "other[0] Some(SourcePosition { line: 6, column: 5 })",
            ]
        );
        assert_eq!(errors.first().location().to_string(), "main[0]");
        assert_eq!(
            errors.to_string(),
            "goto target 'nowhere' is not a line of node 'main' at main[0] (line 3, column 5)\n\
             call target 'nobody' is not a node at main[1] (line 4, column 5)\n\
             Owner 3 is not an actor: actor.count is 0 at other[0] (line 6, column 5)"
        );
    }

    #[test]
    fn types_are_read_and_written_back() {
        let raw_dialogue = "types:\n  Quest:\n    id: string\n    due?: integer\nparams:\n  quests: mut list<Quest>\n  bag: map<integer>\nnodes:\n  main: []\n  show:\n    params:\n      quest: Quest\n    lines: []\n";
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(dialogue.types().len(), 1);
        assert_eq!(
            dialogue.params().get("quests").unwrap().to_string(),
            "mut list<Quest>"
        );
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), raw_dialogue);
        let round_trip = Dialogue::from_parts(dialogue.clone().into_parts()).unwrap();
        assert_eq!(round_trip, dialogue);
    }

    #[test]
    fn types_must_be_declared_and_not_contain_themselves() {
        let raw_dialogue = r#"
params:
  quest: Quest
  log: list<Log>
types:
  Quest:
    reward: Reward
    next?: map<Step>
  Step:
    quest: Quest
  Tree:
    children: list<Tree>
nodes:
  main: []
  show:
    params:
      item: map<Item>
    lines: []
"#
        .trim_start();
        let Err(ParseDialogueError::Validation(errors)) = raw_dialogue.parse::<Dialogue>() else {
            panic!("expected validation errors");
        };
        let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(
            errors,
            [
                "param 'log' has type 'Log', which is not declared under `types` at params \
                 (line 2, column 3)",
                "param 'item' has type 'Item', which is not declared under `types` at \
                 nodes.show.params (line 16, column 7)",
                "field 'Quest.reward' has type 'Reward', which is not declared under `types` at \
                 types.Quest (line 6, column 5)",
                "type 'Quest' contains itself: Quest.next -> Step.quest -> Quest at types.Quest \
                 (line 6, column 5)",
                "type 'Step' contains itself: Step.quest -> Quest.next -> Step at types.Step \
                 (line 9, column 5)",
                "type 'Tree' contains itself: Tree.children -> Tree at types.Tree \
                 (line 11, column 5)",
            ]
        );
    }

    #[test]
    fn deserializing_also_validates() {
        let error = serde_yaml::from_str::<Dialogue>(
            "nodes:\n  main:\n  - id: a\n    return: x\n  - id: a\n    return: y\n",
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("Duplicate line id 'a'"),
            "{error}"
        );

        let valid = "nodes:\n  main:\n  - id: a\n    return: x\n";
        let dialogue: Dialogue = serde_yaml::from_str(valid).unwrap();
        let round_trip: Dialogue =
            serde_yaml::from_str(&serde_yaml::to_string(&dialogue).unwrap()).unwrap();
        assert_eq!(round_trip, dialogue);
    }

    #[test]
    fn from_parts_checks_a_dialogue_changed_by_hand() {
        let dialogue: Dialogue =
            "actor:\n  count: 1\nnodes:\n  main:\n  - message: hi\n    owner: 0\n"
                .parse()
                .unwrap();
        let mut parts = dialogue.clone().into_parts();
        assert_eq!(Dialogue::from_parts(parts.clone()), Ok(dialogue));

        parts.actor = ActorInfo::new(0);
        let errors = Dialogue::from_parts(parts).unwrap_err();
        assert_eq!(
            errors.first().kind(),
            &ValidationErrorKind::OwnerOutOfRange {
                owner: Owner::new(0),
                count: ActorCount::new(0),
            }
        );
        assert_eq!(errors.first().position(), None);
        assert_eq!(
            errors.to_string(),
            "Owner 0 is not an actor: actor.count is 0 at main[0]"
        );
    }

    #[test]
    fn args_preserve_order() {
        let raw_dialogue = r#"
params:
  zeta: string
  alpha: mut integer
  mid: boolean
nodes:
  main: []
"#
        .trim_start();
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), raw_dialogue);
        let names: Vec<&str> = dialogue.params().keys().map(|name| name.as_str()).collect();
        assert_eq!(names, ["zeta", "alpha", "mid"]);
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn parse_full_dialogue() {
        let raw = r#"
name: test dialogue script
actor:
  count: 2
params:
  key1: string
  key2: number
  key3: mut boolean
nodes:
  main:
  - message:
      en: Hello
      ja: こんにちは
    options:
      face_tag: happy
      speed: 1.0
  - choice:
    - indexed zero
    - indexed one
  - choice:
      foo:
        en: Foo choice
        ja: Foo選択肢
      bar:
        en: Bar choice
        ja: Bar選択肢
    options:
      message:
        texts:
          en: Please choose an option.
          ja: オプションを選んでください。
  foo_node:
  - message:
      en: Foo is selected.
      ja: Fooが選択されました。
  bar_node:
  - message:
      en: Bar is selected.
      ja: Barが選択されました。
"#;
        let dialogue = raw.parse::<Dialogue>().unwrap();
        assert_eq!(
            dialogue.name().map(|name| name.as_str()),
            Some("test dialogue script")
        );
        assert_eq!(dialogue.actor_count(), ActorCount::new(2));
        assert!(!dialogue.has_system_messages());
        let params: Vec<&str> = dialogue.params().keys().map(|name| name.as_str()).collect();
        assert_eq!(params, ["key1", "key2", "key3"]);
        let nodes: Vec<&str> = dialogue.nodes().keys().map(|key| key.as_str()).collect();
        assert_eq!(nodes, ["main", "foo_node", "bar_node"]);
        assert_eq!(dialogue.nodes().main().len(), 3);

        let round_trip: Dialogue = serde_yaml::to_string(&dialogue).unwrap().parse().unwrap();
        assert_eq!(round_trip, dialogue);
    }
}

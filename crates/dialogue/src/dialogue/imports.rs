//! The files a dialogue imports (`imports` in a dialogue file), whose nodes, events, types
//! and kinds of emphasis it uses by name.

use super::declarations::Declarations;
use super::emphases::{Emphases, EmphasisName};
use super::events::{Event, EventName, Events};
use super::ident::{IDENT_RULE, ident_newtype};
use super::node::Node;
use super::node_key::NodeKey;
use super::qualified::Qualified;
use super::type_scope::TypeScope;
use super::types::Types;
use super::{Dialogue, de::strict};

use indexmap::map::Entry;
use indexmap::{IndexMap, IndexSet};
use serde::de::{self, Deserializer, MapAccess};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

ident_newtype! {
    /// The name of an import, a key of `imports` in a dialogue file, written before what the
    /// imported file declares (`shop.buy`). It follows the rule for every name.
    pub struct ImportName(Ident);
    error = ParseImportNameError;
}

/// Why a string cannot be an [`ImportName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseImportNameError {
    #[error("import name must not be empty")]
    Empty,
    #[error("import name '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

/// The path of an imported file, as written: relative to the file that imports it, with `/`
/// between its parts, on every system (`./common/shop.dialogue.yml`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportPath(String);

/// Why a string cannot be an [`ImportPath`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseImportPathError {
    #[error("import path must not be empty")]
    Empty,
    #[error("import path '{0}' must be relative to the file that imports it")]
    Absolute(String),
    #[error("import path '{0}' must be written with `/`, not `\\`")]
    Backslash(String),
    #[error("import path '{0}' must name a file, with no empty part")]
    NotFile(String),
}

impl ImportPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path of the file, for one imported by the file at `importer`, with `.` and `..`
    /// resolved where they can be: `../shop.yml` imported by `a/b/intro.yml` is `a/shop.yml`.
    pub fn resolve(&self, importer: &str) -> String {
        let directory = importer.rfind('/').map_or("", |end| &importer[..=end]);
        normalize(&format!("{directory}{}", self.0))
    }
}

/// `path` without `.`, and without `..` but at its start: one path for each file, so that a
/// file imported from two places is read once.
pub(crate) fn normalize(path: &str) -> String {
    let (root, rest) = match path.strip_prefix('/') {
        Some(rest) => ("/", rest),
        None => ("", path),
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            // The root is its own parent.
            ".." if !root.is_empty() => {}
            part => parts.push(part),
        }
    }
    format!("{root}{}", parts.join("/"))
}

impl TryFrom<String> for ImportPath {
    type Error = ParseImportPathError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        if s.is_empty() {
            return Err(ParseImportPathError::Empty);
        }
        if s.starts_with('/') {
            return Err(ParseImportPathError::Absolute(s));
        }
        if s.contains('\\') {
            return Err(ParseImportPathError::Backslash(s));
        }
        if s.split('/').any(str::is_empty) || matches!(s.rsplit('/').next(), Some("." | "..")) {
            return Err(ParseImportPathError::NotFile(s));
        }
        Ok(Self(s))
    }
}

impl FromStr for ImportPath {
    type Err = ParseImportPathError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

impl fmt::Display for ImportPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

impl Serialize for ImportPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ImportPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        strict::string(deserializer)?
            .try_into()
            .map_err(de::Error::custom)
    }
}

/// An imported file: a dialogue, or a declaration file. Cheap to clone: a file imported from
/// several places is shared.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedFile {
    path: Arc<str>,
    content: ImportedContent,
    types: TypeScope,
}

/// What an imported file is.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportedContent {
    /// A dialogue file, whose nodes can be called.
    Dialogue(Arc<Dialogue>),
    /// A declaration file, which only declares events, types and kinds of emphasis.
    Declarations(Arc<Declarations>),
}

impl ImportedFile {
    /// The file at `path`, as [`ImportPath::resolve`] gives it.
    pub fn new(path: &str, content: ImportedContent) -> Self {
        let types = match &content {
            ImportedContent::Dialogue(dialogue) => dialogue.type_scope(),
            ImportedContent::Declarations(declarations) => declarations.type_scope(),
        };
        Self {
            path: path.into(),
            content,
            types,
        }
    }

    /// Where the file is, as [`ImportPath::resolve`] gives it.
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn content(&self) -> &ImportedContent {
        &self.content
    }

    /// The dialogue, if it is a dialogue file.
    pub fn dialogue(&self) -> Option<&Arc<Dialogue>> {
        match &self.content {
            ImportedContent::Dialogue(dialogue) => Some(dialogue),
            ImportedContent::Declarations(_) => None,
        }
    }

    /// The node the file has under `key`: none for a declaration file.
    pub fn node(&self, key: &NodeKey) -> Option<&Node> {
        self.dialogue()?.nodes().get(key)
    }

    /// The events the file declares itself.
    pub fn events(&self) -> &Events {
        match &self.content {
            ImportedContent::Dialogue(dialogue) => dialogue.events(),
            ImportedContent::Declarations(declarations) => declarations.events(),
        }
    }

    /// The kinds of emphasis the file declares itself.
    pub fn emphases(&self) -> &Emphases {
        match &self.content {
            ImportedContent::Dialogue(dialogue) => dialogue.emphases(),
            ImportedContent::Declarations(declarations) => declarations.emphases(),
        }
    }

    /// The record types the file declares itself.
    pub fn types(&self) -> &Types {
        match &self.content {
            ImportedContent::Dialogue(dialogue) => dialogue.types(),
            ImportedContent::Declarations(declarations) => declarations.types(),
        }
    }

    /// The files it imports itself.
    pub fn imports(&self) -> &Imports {
        match &self.content {
            ImportedContent::Dialogue(dialogue) => dialogue.imports(),
            ImportedContent::Declarations(declarations) => declarations.imports(),
        }
    }

    /// What the types written in the file name.
    pub fn type_scope(&self) -> &TypeScope {
        &self.types
    }

    /// Whether they are one file read once, not two with the same content.
    fn is(&self, other: &Self) -> bool {
        match (&self.content, &other.content) {
            (ImportedContent::Dialogue(a), ImportedContent::Dialogue(b)) => Arc::ptr_eq(a, b),
            (ImportedContent::Declarations(a), ImportedContent::Declarations(b)) => {
                Arc::ptr_eq(a, b)
            }
            _ => false,
        }
    }
}

/// One import: where the file is, and the file, once it is read.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    path: ImportPath,
    file: Option<ImportedFile>,
}

impl Import {
    /// An import written as `path`, of `file`.
    pub fn new(path: ImportPath, file: ImportedFile) -> Self {
        Self {
            path,
            file: Some(file),
        }
    }

    /// The path as written.
    pub fn path(&self) -> &ImportPath {
        &self.path
    }

    /// The imported file. Every import of a [`Dialogue`] or of [`Declarations`] has it; only
    /// [`Imports`] read by themselves, e.g. with serde, do not.
    pub fn file(&self) -> Option<&ImportedFile> {
        self.file.as_ref()
    }

    pub(crate) fn set_file(&mut self, file: ImportedFile) {
        self.file = Some(file);
    }
}

/// The files a dialogue imports (`imports` in a dialogue file), in the order they are written.
/// Each name is given once.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Imports(IndexMap<ImportName, Import>);

/// Two imports of the same name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("import '{0}' is declared twice")]
pub struct DuplicateImportError(pub ImportName);

impl Imports {
    /// Imports in the order given. Fails if a name is given twice.
    pub fn new(
        imports: impl IntoIterator<Item = (ImportName, Import)>,
    ) -> Result<Self, DuplicateImportError> {
        let mut map = IndexMap::new();
        for (name, import) in imports {
            match map.entry(name) {
                Entry::Occupied(entry) => return Err(DuplicateImportError(entry.key().clone())),
                Entry::Vacant(entry) => {
                    entry.insert(import);
                }
            }
        }
        Ok(Self(map))
    }

    /// The import named `name`.
    pub fn get(&self, name: &str) -> Option<&Import> {
        self.0.get(name)
    }

    /// The file imported as `name`.
    pub fn file(&self, name: &str) -> Option<&ImportedFile> {
        self.get(name)?.file()
    }

    /// Names and imports, in the order they are written.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&ImportName, &Import)> {
        self.0.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&ImportName, &mut Import)> {
        self.0.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every file imported, by these imports and by those of the files they import, each once.
    pub fn all_files(&self) -> Vec<&ImportedFile> {
        let mut files = Vec::new();
        collect_files(self, &mut files);
        files
    }
}

fn collect_files<'a>(imports: &'a Imports, files: &mut Vec<&'a ImportedFile>) {
    for (_, import) in imports.iter() {
        let Some(file) = import.file() else { continue };
        if !files.iter().any(|known| known.is(file)) {
            files.push(file);
            collect_files(file.imports(), files);
        }
    }
}

/// The event `name` refers to in a file that declares `events` and imports `imports`.
pub(crate) fn find_event<'a>(
    name: &Qualified<EventName>,
    events: &'a Events,
    imports: &'a Imports,
) -> Option<&'a Event> {
    match &name.import {
        None => events.get(&name.name),
        Some(import) => imports.file(import)?.events().get(&name.name),
    }
}

/// An event as the host sees it, from [`Dialogue::all_events`] or [`Declarations::all_events`].
#[derive(Debug, Clone)]
pub struct DeclaredEvent<'a> {
    pub name: &'a EventName,
    pub event: &'a Event,
    /// What the types of the event's params and result name.
    pub types: TypeScope,
}

/// The events of a file that declares `events` and of all it imports, each name once.
pub(crate) fn all_events<'a>(
    events: &'a Events,
    types: &TypeScope,
    imports: &'a Imports,
) -> Vec<DeclaredEvent<'a>> {
    let mut all: IndexMap<&EventName, DeclaredEvent<'a>> = IndexMap::new();
    let files = imports.all_files();
    let imported = files.iter().map(|file| (file.events(), file.type_scope()));
    for (events, types) in std::iter::once((events, types)).chain(imported) {
        for (name, event) in events.iter() {
            all.entry(name).or_insert_with(|| DeclaredEvent {
                name,
                event,
                types: types.clone(),
            });
        }
    }
    all.into_values().collect()
}

/// The kinds of emphasis of a file that declares `emphases` and of all it imports, each once.
pub(crate) fn all_emphases<'a>(
    emphases: &'a Emphases,
    imports: &'a Imports,
) -> Vec<&'a EmphasisName> {
    let files = imports.all_files();
    let imported = files.iter().flat_map(|file| file.emphases().iter());
    let all: IndexSet<_> = emphases.iter().chain(imported).collect();
    all.into_iter().collect()
}

impl Serialize for Imports {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter().map(|(name, import)| (name, &import.path)))
    }
}

/// Reads the paths alone. Written by hand so that a name given twice is an error, as for
/// params.
impl<'de> Deserialize<'de> for Imports {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Imports;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of import names to the paths of the files")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut imports = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(name) = map.next_key::<ImportName>()? {
                    let path = map.next_value::<ImportPath>()?;
                    imports.push((name, Import { path, file: None }));
                }
                Imports::new(imports).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

/// The files the file at `path` with the content `source` imports itself, each path as
/// [`ImportPath::resolve`] gives it.
///
/// For a host that has to read the files of a dialogue before it loads it, e.g. asynchronously:
/// start with the dialogue file, and go on with each file found. None for a file that cannot
/// be read as one with imports: loading the dialogue reports what is wrong with it.
pub fn imported_paths(path: &str, source: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Probe {
        #[serde(default)]
        imports: Imports,
    }
    if super::format_version::unsupported_in_yaml(source).is_some() {
        return Vec::new();
    }
    let Ok(Probe { imports }) = serde_yaml::from_str(source) else {
        return Vec::new();
    };
    imports
        .iter()
        .map(|(_, import)| import.path.resolve(path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_resolved_from_the_importing_file() {
        for (importer, path, expected) in [
            ("", "./game.yml", "game.yml"),
            ("intro.yml", "game.yml", "game.yml"),
            ("a/intro.yml", "./b/shop.yml", "a/b/shop.yml"),
            ("a/b/intro.yml", "../shop.yml", "a/shop.yml"),
            ("a/intro.yml", "../../shop.yml", "../shop.yml"),
            ("../intro.yml", "../shop.yml", "../../shop.yml"),
            ("/a/intro.yml", "../../shop.yml", "/shop.yml"),
        ] {
            let path: ImportPath = path.parse().unwrap();
            assert_eq!(path.resolve(importer), expected, "{path} from {importer}");
        }
    }

    #[test]
    fn paths_that_are_not_relative_files_are_refused() {
        for path in [
            "",
            "/a.yml",
            "a\\b.yml",
            "https://example.com/a.yml",
            "a/",
            "..",
            "./.",
        ] {
            assert!(path.parse::<ImportPath>().is_err(), "{path}");
        }
    }

    #[test]
    fn imported_paths_of_a_source() {
        let source = "imports:\n  a: ./a.yml\n  b: ../b.yml\nnodes: anything\n";
        assert_eq!(imported_paths("x/y.yml", source), ["x/a.yml", "b.yml"]);
        for source in ["nodes: {}", "imports: 1", "imports: {a: /x}", "- a", "{"] {
            assert!(imported_paths("", source).is_empty(), "{source}");
        }
        let newer = "version: '99.0'\nimports: {a: ./a.yml}\n";
        assert!(imported_paths("", newer).is_empty());
    }
}

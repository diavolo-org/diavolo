//! Reads a dialogue together with the files it imports: [`Dialogue::load`].

use super::declarations::Declarations;
use super::imports::{ImportedContent, ImportedFile, Imports, normalize};
use super::{Dialogue, ParseDialogueError};

use serde::Deserialize;
use serde::de::IgnoredAny;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

/// Why a dialogue could not be loaded: a file that cannot be read or is wrong, the dialogue's
/// own or one it imports. Displayed with the path of the file before each error.
#[derive(Debug)]
pub struct LoadDialogueError {
    path: String,
    kind: LoadDialogueErrorKind,
}

/// What is wrong with a file of a dialogue.
#[derive(Debug)]
pub enum LoadDialogueErrorKind {
    /// The host could not read the file.
    Read {
        /// The path of the file that imports it, `None` for the one to load.
        imported_by: Option<String>,
        error: Box<dyn Error + Send + Sync>,
    },
    /// The file is wrong.
    Parse(ParseDialogueError),
    /// The file imports itself, through the files given: from it to it.
    ImportCycle(Vec<String>),
}

impl LoadDialogueError {
    /// The path of the file, as [`ImportPath::resolve`](crate::ImportPath::resolve) gives it.
    /// Empty for a dialogue loaded without one.
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn kind(&self) -> &LoadDialogueErrorKind {
        &self.kind
    }
}

impl fmt::Display for LoadDialogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = match self.path.as_str() {
            "" => String::new(),
            path => format!("{path}: "),
        };
        match &self.kind {
            LoadDialogueErrorKind::Read { imported_by, error } => {
                write!(f, "{path}cannot be read: {error}")?;
                match imported_by.as_deref() {
                    None | Some("") => Ok(()),
                    Some(importer) => write!(f, " (imported by {importer})"),
                }
            }
            LoadDialogueErrorKind::Parse(ParseDialogueError::Validation(errors)) => {
                for (i, error) in errors.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{path}{error}")?;
                }
                Ok(())
            }
            LoadDialogueErrorKind::Parse(error) => write!(f, "{path}{error}"),
            LoadDialogueErrorKind::ImportCycle(files) => {
                write!(f, "{path}imports itself: {}", files.join(" -> "))
            }
        }
    }
}

/// The message holds that of the error it wraps, so its source is what caused that one.
impl Error for LoadDialogueError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.kind {
            LoadDialogueErrorKind::Read { error, .. } => error.source(),
            LoadDialogueErrorKind::Parse(error) => error.source(),
            LoadDialogueErrorKind::ImportCycle(_) => None,
        }
    }
}

/// Reads files, each once.
pub(crate) struct Loader<R> {
    read: R,
    loaded: HashMap<String, ImportedFile>,
    /// The files being read, each importing the next.
    importing: Vec<String>,
}

impl<R, E> Loader<R>
where
    R: FnMut(&str) -> Result<String, E>,
    E: Into<Box<dyn Error + Send + Sync>>,
{
    pub(crate) fn new(read: R) -> Self {
        Self {
            read,
            loaded: HashMap::new(),
            importing: Vec::new(),
        }
    }

    /// Loads the dialogue file at `path`.
    pub(crate) fn dialogue(mut self, path: &str) -> Result<Dialogue, LoadDialogueError> {
        let path = normalize(path);
        let source = self.source(&path)?;
        self.parse_dialogue(&path, &source)
    }

    /// Loads the declaration file at `path`.
    pub(crate) fn declarations(mut self, path: &str) -> Result<Declarations, LoadDialogueError> {
        let path = normalize(path);
        let source = self.source(&path)?;
        self.parse_declarations(&path, &source)
    }

    fn source(&mut self, path: &str) -> Result<String, LoadDialogueError> {
        (self.read)(path).map_err(|error| LoadDialogueError {
            path: path.to_owned(),
            kind: LoadDialogueErrorKind::Read {
                imported_by: self.importing.last().cloned(),
                error: error.into(),
            },
        })
    }

    fn parse_dialogue(&mut self, path: &str, source: &str) -> Result<Dialogue, LoadDialogueError> {
        let mut dialogue = Dialogue::read(source).map_err(|error| wrong(path, error))?;
        self.link(path, dialogue.imports_mut())?;
        dialogue
            .checked_in(source)
            .map_err(|error| wrong(path, error))
    }

    fn parse_declarations(
        &mut self,
        path: &str,
        source: &str,
    ) -> Result<Declarations, LoadDialogueError> {
        let mut declarations = Declarations::read(source).map_err(|error| wrong(path, error))?;
        self.link(path, declarations.imports_mut())?;
        declarations
            .checked(source)
            .map_err(|error| wrong(path, error))
    }

    /// Gives each of `imports`, of the file at `path`, its file.
    fn link(&mut self, path: &str, imports: &mut Imports) -> Result<(), LoadDialogueError> {
        self.importing.push(path.to_owned());
        for (_, import) in imports.iter_mut() {
            let file = self.imported(import.path().resolve(path))?;
            import.set_file(file);
        }
        self.importing.pop();
        Ok(())
    }

    fn imported(&mut self, path: String) -> Result<ImportedFile, LoadDialogueError> {
        if let Some(file) = self.loaded.get(&path) {
            return Ok(file.clone());
        }
        if let Some(start) = self.importing.iter().position(|file| *file == path) {
            let mut files = self.importing[start..].to_vec();
            files.push(path.clone());
            return Err(LoadDialogueError {
                path,
                kind: LoadDialogueErrorKind::ImportCycle(files),
            });
        }
        let source = self.source(&path)?;
        let content = if has_nodes(&source) {
            ImportedContent::Dialogue(Arc::new(self.parse_dialogue(&path, &source)?))
        } else {
            ImportedContent::Declarations(Arc::new(self.parse_declarations(&path, &source)?))
        };
        let file = ImportedFile::new(&path, content);
        self.loaded.insert(path, file.clone());
        Ok(file)
    }
}

fn wrong(path: &str, error: ParseDialogueError) -> LoadDialogueError {
    LoadDialogueError {
        path: path.to_owned(),
        kind: LoadDialogueErrorKind::Parse(error),
    }
}

/// The top-level keys of `source`, `None` if it is not a map of them.
fn keys(source: &str) -> Option<HashMap<String, IgnoredAny>> {
    HashMap::deserialize(serde_yaml::Deserializer::from_str(source)).ok()
}

/// Whether an imported file is a dialogue file: a declaration file has no `nodes`.
fn has_nodes(source: &str) -> bool {
    keys(source).is_some_and(|keys| keys.contains_key("nodes"))
}

/// Whether `source` is a declaration file: it only declares, and declares something.
pub(crate) fn is_declarations(source: &str) -> bool {
    keys(source).is_some_and(|keys| {
        let declares = ["types", "events", "emphases", "imports"];
        let may_have = ["$schema", "version", "name"];
        keys.keys().any(|key| declares.contains(&key.as_str()))
            && keys
                .keys()
                .all(|key| declares.contains(&key.as_str()) || may_have.contains(&key.as_str()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ParamType, ValidationErrorKind};

    type Files<'a> = &'a [(&'a str, &'a str)];

    fn reader(files: Files<'_>) -> impl FnMut(&str) -> Result<String, String> {
        move |path| {
            files
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, source)| (*source).to_owned())
                .ok_or_else(|| "no such file".to_owned())
        }
    }

    /// Loads the first of `files`.
    fn load(files: Files<'_>) -> Result<Dialogue, LoadDialogueError> {
        Dialogue::load(files[0].0, reader(files))
    }

    fn error(files: Files<'_>) -> String {
        load(files).unwrap_err().to_string()
    }

    const GAME: &str = "
types:
  Quest: { id: string }
events:
  shake: {}
  start_quest: { params: { quest: Quest } }
";
    const SHOP: &str = "
imports: { game: ../game.d.yml }
nodes:
  main: []
  buy: { params: { quest: game.Quest }, lines: [] }
";

    #[test]
    fn names_of_imports_are_found() {
        let intro = "\
imports:
  game: ./game.d.yml
  shop: ./common/shop.yml
types:
  Log:
    quests: list<game.Quest>
params:
  quest: mut game.Quest
events:
  finish:
    result: map<game.Quest>
nodes:
  main:
  - emit: game.shake
  - await: game.start_quest
    args:
      quest: quest
  - call: shop.buy
    args:
      quest: quest
";
        let files = [
            ("intro.yml", intro),
            ("game.d.yml", GAME),
            ("common/shop.yml", SHOP),
        ];
        let dialogue = load(&files).unwrap();
        assert_eq!(serde_yaml::to_string(&dialogue).unwrap(), intro);
        assert_eq!(dialogue.imports().all_files().len(), 2, "game is read once");

        let node = dialogue.node(&"shop.buy".parse().unwrap()).unwrap();
        assert_eq!(node.params().len(), 1);
        assert!(dialogue.event(&"game.shake".parse().unwrap()).is_some());
        assert!(dialogue.event(&"shake".parse().unwrap()).is_none());
        let scope = dialogue.type_scope();
        assert!(scope.record(&"game.Quest".parse().unwrap()).is_some());
        assert!(scope.record(&"Quest".parse().unwrap()).is_none());

        let events = dialogue.all_events();
        let names: Vec<&str> = events.iter().map(|event| event.name.as_str()).collect();
        assert_eq!(names, ["finish", "shake", "start_quest"]);
        // The type is named as in the file that declares the event, and found there.
        let quest = events[2].event.params().get("quest").unwrap();
        let ParamType::Record(name) = quest.param_type() else {
            panic!("a record");
        };
        assert_eq!(name.to_string(), "Quest");
        assert!(events[2].types.record(name).is_some());

        let rebuilt = Dialogue::from_parts(dialogue.clone().into_parts()).unwrap();
        assert_eq!(rebuilt, dialogue);
    }

    #[test]
    fn each_file_is_read_once() {
        let files = [
            (
                "intro.yml",
                "imports: { a: ./a.yml, b: ././x/../b.yml }\nnodes: { main: [] }\n",
            ),
            ("a.yml", "imports: { b: b.yml }\nnodes: { main: [] }\n"),
            ("b.yml", "nodes: { main: [] }\n"),
        ];
        let mut read = Vec::new();
        let mut content = reader(&files);
        Dialogue::load("./intro.yml", |path| {
            read.push(path.to_owned());
            content(path)
        })
        .unwrap();
        assert_eq!(read, ["intro.yml", "a.yml", "b.yml"]);
    }

    #[test]
    fn a_name_that_is_not_there_is_an_error() {
        let in_main = |line: &str| {
            format!(
                "imports:\n  game: ./game.d.yml\n  shop: ./common/shop.yml\nnodes:\n  main:\n  - {line}\n"
            )
        };
        for (line, expected) in [
            (
                "call: shop.sell",
                "'shop.sell' is not declared in 'common/shop.yml'",
            ),
            (
                "call: game.shake",
                "'game.shake' is not declared in 'game.d.yml'",
            ),
            (
                "emit: game.shook",
                "'game.shook' is not declared in 'game.d.yml'",
            ),
            (
                "emit: gmae.shake",
                "'gmae.shake' is of import 'gmae', which is not declared under `imports`",
            ),
            // Only what a file declares itself: not what it imports.
            (
                "emit: shop.shake",
                "'shop.shake' is not declared in 'common/shop.yml'",
            ),
            (
                "call: shop.buy",
                "call of 'shop.buy' gives no arg for its param 'quest'",
            ),
        ] {
            let intro = in_main(line);
            let files = [
                ("intro.yml", intro.as_str()),
                ("game.d.yml", GAME),
                ("common/shop.yml", SHOP),
            ];
            assert_eq!(
                error(&files),
                format!("intro.yml: {expected} at main[0] (line 6, column 5)")
            );
        }

        let types = "imports: { game: ./game.d.yml }\nparams:\n  a: game.Quset\n  b: shop.Item\nnodes: { main: [] }\n";
        let error = error(&[("intro.yml", types), ("game.d.yml", GAME)]);
        assert_eq!(
            error,
            "intro.yml: 'game.Quset' is not declared in 'game.d.yml' at params (line 3, column 3)\n\
             intro.yml: 'shop.Item' is of import 'shop', which is not declared under `imports` at params (line 3, column 3)"
        );
    }

    #[test]
    fn what_cannot_be_imported_is_an_error_at_the_import() {
        let intro = "imports:\n  other: ./other.yml\nnodes:\n  main: []\n";
        for (other, expected) in [
            (
                "params: { a: string }\nnodes: { main: [] }\n",
                "import 'other' is a dialogue with `params`",
            ),
            (
                "actor: { count: 1 }\nnodes: { main: [] }\n",
                "import 'other' has actor.count 1, above this file's 0",
            ),
        ] {
            let error = error(&[("intro.yml", intro), ("other.yml", other)]);
            assert!(
                error.contains(expected) && error.contains("at imports.other (line 2, column 10)"),
                "{error}"
            );
        }
    }

    #[test]
    fn errors_name_the_file() {
        let intro = "imports: { a: ./x/a.yml }\nnodes: { main: [] }\n";
        for (a, expected) in [
            (
                "nodes:\n  main:\n  - goto: 5\n",
                "x/a.yml: goto target '5' is not a line of node 'main' at main[0] (line 3, column 5)",
            ),
            (
                "nodes: { main: [] }\nfoo: 1\n",
                "x/a.yml: YAML parsing error: unknown field `foo`",
            ),
            (
                "imports: { b: ./b.yml }\nnodes: { main: [] }\n",
                "x/b.yml: cannot be read: no such file (imported by x/a.yml)",
            ),
            ("version: '99.0'\n", "x/a.yml: format version 99.0 is not"),
        ] {
            let error = error(&[("intro.yml", intro), ("x/a.yml", a)]);
            assert!(error.starts_with(expected), "{error}");
        }

        let error = Dialogue::load("no.yml", reader(&[])).unwrap_err();
        assert_eq!(error.path(), "no.yml");
        assert!(matches!(
            error.kind(),
            LoadDialogueErrorKind::Read {
                imported_by: None,
                ..
            }
        ));
        assert_eq!(error.to_string(), "no.yml: cannot be read: no such file");
        // A dialogue in no file has nothing to name.
        let error = Dialogue::load("", |_| Ok::<_, String>("nodes: {}".into())).unwrap_err();
        assert!(
            error.to_string().starts_with("YAML parsing error"),
            "{error}"
        );
    }

    #[test]
    fn an_import_cycle_is_an_error() {
        let itself = "imports: { a: ./intro.yml }\nnodes: { main: [] }\n";
        assert_eq!(
            error(&[("intro.yml", itself)]),
            "intro.yml: imports itself: intro.yml -> intro.yml"
        );
        let files = [
            (
                "intro.yml",
                "imports: { a: ./x/a.yml }\nnodes: { main: [] }\n",
            ),
            ("x/a.yml", "imports: { b: ./b.yml }\nnodes: { main: [] }\n"),
            ("x/b.yml", "imports: { a: ./a.yml }\nnodes: { main: [] }\n"),
        ];
        assert_eq!(
            error(&files),
            "x/a.yml: imports itself: x/a.yml -> x/b.yml -> x/a.yml"
        );
    }

    /// The host tells events apart by name alone.
    #[test]
    fn events_of_one_name_must_be_the_same() {
        let run = |own: &str| {
            let intro =
                format!("imports: {{ game: ./game.d.yml }}\n{own}\nnodes: {{ main: [] }}\n");
            load(&[("intro.yml", &intro), ("game.d.yml", GAME)]).map_err(|e| e.to_string())
        };
        for same in [
            "events: { shake: {} }",
            // The same but for the name of the type.
            "types: { Task: { id: string } }\nevents: { start_quest: { params: { quest: Task } } }",
            "events: { start_quest: { params: { quest: game.Quest } } }",
        ] {
            run(same).unwrap();
        }
        for different in [
            "events: { shake: { result: string } }",
            "events: { shake: { params: { a: string } } }",
            "events: { start_quest: { params: { quest: string } } }",
            "types: { Quest: { id: integer } }\nevents: { start_quest: { params: { quest: Quest } } }",
            "types: { Quest: { id?: string } }\nevents: { start_quest: { params: { quest: Quest } } }",
        ] {
            let error = run(different).unwrap_err();
            assert!(
                error.contains(
                    "is declared differently in this file and game.d.yml at imports.game"
                ),
                "{different}: {error}"
            );
        }

        // Between two imports, one of them of an import.
        let files = [
            (
                "intro.yml",
                "imports: { a: ./a.yml, b: ./b.d.yml }\nnodes: { main: [] }\n",
            ),
            ("a.yml", "imports: { c: ./c.d.yml }\nnodes: { main: [] }\n"),
            ("b.d.yml", "events: { e: { result: string } }\n"),
            ("c.d.yml", "events: { e: {} }\n"),
        ];
        assert!(
            error(&files).contains("event 'e' is declared differently in c.d.yml and b.d.yml"),
            "{}",
            error(&files)
        );
    }

    #[test]
    fn from_yaml_refuses_imports() {
        let source = "imports:\n  game: ./game.d.yml\nnodes:\n  main:\n  - emit: game.shake\n";
        let Err(ParseDialogueError::Validation(errors)) = Dialogue::from_yaml(source) else {
            panic!("the import has no file");
        };
        assert_eq!(errors.as_slice().len(), 1, "{errors}");
        assert!(matches!(
            errors.first().kind(),
            ValidationErrorKind::ImportNotLoaded { .. }
        ));
        assert!(serde_yaml::from_str::<Dialogue>(source).is_err());
    }

    #[test]
    fn declaration_files_only_declare() {
        let declarations = Declarations::from_yaml(GAME).unwrap();
        assert_eq!(declarations.all_events().len(), 2);
        assert_eq!(
            Declarations::from_yaml("{}").unwrap(),
            Declarations::default()
        );
        for source in [
            "nodes: { main: [] }",
            "params: { a: string }",
            "actor: { count: 1 }",
            "types:",
            "events: { a: { result: Quest } }",
            "types: { A: { a: A } }",
        ] {
            assert!(Declarations::from_yaml(source).is_err(), "{source}");
        }

        let files = [
            ("a.d.yml", "imports: { b: ./b.yml }\n"),
            ("b.yml", "nodes: { main: [] }\n"),
        ];
        let error = Declarations::load("a.d.yml", reader(&files)).unwrap_err();
        assert!(
            (error.to_string()).contains("a declaration file imports only declaration files"),
            "{error}"
        );

        let files = [
            (
                "a.d.yml",
                "imports: { b: ./b.d.yml }\nevents: { e: { result: b.B } }\n",
            ),
            ("b.d.yml", "types: { B: { b: string } }\n"),
        ];
        let loaded = Declarations::load("a.d.yml", reader(&files)).unwrap();
        assert_eq!(serde_yaml::to_string(&loaded).unwrap().lines().count(), 5);
    }

    #[test]
    fn a_declaration_file_cannot_be_played() {
        assert!(matches!(
            Dialogue::from_yaml(GAME),
            Err(ParseDialogueError::Declarations)
        ));
        assert!(
            error(&[("game.d.yml", GAME)])
                .starts_with("game.d.yml: this is a declaration file, which cannot be played")
        );
        // A dialogue file that forgets its nodes is told so.
        for source in ["name: a", "params: { a: string }\nevents: {}", "{}"] {
            assert!(
                matches!(
                    Dialogue::from_yaml(source),
                    Err(ParseDialogueError::Yaml(_))
                ),
                "{source}"
            );
        }
    }
}

//! The files of a running dialogue: its own, and every dialogue file it imports, directly or
//! through another.

use dialogue::{
    Dialogue, Event, EventName, ImportName, Node, NodeKey, Nodes, ParamName, Qualified, TypeScope,
};

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// Which file of [`Files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FileId(usize);

impl FileId {
    /// The file of the dialogue itself, not one it imports.
    pub(crate) const MAIN: Self = FileId(0);
}

/// A node of a running dialogue: the file it is in, and its name there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct NodeId {
    pub file: FileId,
    pub key: NodeKey,
}

impl NodeId {
    /// `main` of the dialogue itself, where it starts.
    pub(crate) fn main() -> Self {
        NodeId {
            file: FileId::MAIN,
            key: NodeKey::main(),
        }
    }
}

/// For logs: a node of an imported file with the file's number.
impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.file != FileId::MAIN {
            write!(f, "#{}:", self.file.0)?;
        }
        self.key.fmt(f)
    }
}

/// The dialogue files, the dialogue's own first.
#[derive(Debug)]
pub(crate) struct Files(Vec<File>);

/// A dialogue file, and what the names in it refer to.
#[derive(Debug)]
pub(crate) struct File {
    dialogue: Arc<Dialogue>,
    /// Where it is, `None` for the dialogue's own.
    path: Option<String>,
    types: TypeScope,
    /// The dialogue files it imports. Not declaration files, which have no nodes.
    imports: HashMap<ImportName, FileId>,
}

impl Files {
    pub(crate) fn new(dialogue: Dialogue) -> Self {
        let mut files = Files(Vec::new());
        let types = dialogue.type_scope();
        files.add(Arc::new(dialogue), None, types);
        files
    }

    /// Adds a file and those it imports, unless it is there already.
    fn add(&mut self, dialogue: Arc<Dialogue>, path: Option<&str>, types: TypeScope) -> FileId {
        // A file imported from several places is one file, whose nodes have one history.
        if let Some(index) = self
            .0
            .iter()
            .position(|file| Arc::ptr_eq(&file.dialogue, &dialogue))
        {
            return FileId(index);
        }
        let id = FileId(self.0.len());
        self.0.push(File {
            dialogue: dialogue.clone(),
            path: path.map(str::to_owned),
            types,
            imports: HashMap::new(),
        });
        for (name, import) in dialogue.imports().iter() {
            if let Some(file) = import.file()
                && let Some(imported) = file.dialogue()
            {
                let imported = self.add(
                    imported.clone(),
                    Some(file.path()),
                    file.type_scope().clone(),
                );
                self.0[id.0].imports.insert(name.clone(), imported);
            }
        }
        id
    }

    /// The dialogue itself.
    pub(crate) fn main(&self) -> &Dialogue {
        &self.file(FileId::MAIN).dialogue
    }

    /// The file at `path`, the dialogue's own for `None`.
    pub(crate) fn find(&self, path: Option<&str>) -> Option<FileId> {
        self.0
            .iter()
            .position(|file| file.path() == path)
            .map(FileId)
    }

    pub(crate) fn file(&self, id: FileId) -> &File {
        &self.0[id.0]
    }

    pub(crate) fn node(&self, id: &NodeId) -> Option<&Node> {
        self.file(id.file).nodes().get(&id.key)
    }

    /// The node `name` refers to in the file `from`.
    pub(crate) fn find_node(&self, name: &Qualified<NodeKey>, from: FileId) -> Option<NodeId> {
        let file = match &name.import {
            None => from,
            Some(import) => *self.file(from).imports.get(import)?,
        };
        let id = NodeId {
            file,
            key: name.name.clone(),
        };
        self.node(&id).is_some().then_some(id)
    }
}

impl File {
    fn nodes(&self) -> &Nodes {
        self.dialogue.nodes()
    }

    /// The params of the file that its node `key` may change.
    pub(crate) fn changed_by(&self, key: &NodeKey) -> impl Iterator<Item = &ParamName> {
        self.dialogue.changed_by(key)
    }

    pub(crate) fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// What the types written in the file refer to.
    pub(crate) fn types(&self) -> &TypeScope {
        &self.types
    }

    /// The event `name` refers to in the file, and what the types it is declared with do.
    pub(crate) fn event(&self, name: &Qualified<EventName>) -> Option<(&Event, &TypeScope)> {
        match &name.import {
            None => Some((self.dialogue.events().get(&name.name)?, &self.types)),
            Some(import) => {
                let file = self.dialogue.imports().file(import)?;
                Some((file.events().get(&name.name)?, file.type_scope()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Action, DialogueCtx, Engine, Output, RunError, Runner, SentEvent, StartError};
    use dialogue::Dialogue;
    use serde_json::json;

    /// The dialogue of the first of `files`, each a path and its content.
    fn load(files: &[(&str, &str)]) -> Dialogue {
        Dialogue::load(files[0].0, |path| {
            files
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, source)| (*source).to_owned())
                .ok_or("missing")
        })
        .unwrap_or_else(|error| panic!("{error}"))
    }

    fn start(files: &[(&str, &str)], args: &str) -> Result<Runner, StartError> {
        let ctx = DialogueCtx::builder().args(Some(args)).unwrap().build();
        Runner::new(Engine::default(), load(files), ctx)
    }

    /// The exit code of a dialogue that never waits.
    fn exit_code(files: &[(&str, &str)]) -> u8 {
        let runner = start(files, "{}").unwrap_or_else(|error| panic!("{error}"));
        runner.exit_code().expect("the dialogue ends")
    }

    fn js_error(files: &[(&str, &str)], args: &str) -> String {
        match start(files, args) {
            Err(StartError::Run(RunError::Js(message))) => message,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("the dialogue should fail"),
        }
    }

    /// The text of the message shown.
    fn text(runner: &mut Runner) -> String {
        runner.update_view();
        runner.view().as_message().unwrap().text().to_owned()
    }

    fn sent(runner: &mut Runner) -> Vec<SentEvent> {
        let outputs = runner.take_outputs().into_iter();
        outputs
            .filter_map(|output| match output {
                Output::Event(event) => Some(event),
                Output::ArgsChanged(_) => None,
            })
            .collect()
    }

    const SHOP: &str = "
nodes:
  main:
  - exit: 9
  buy:
    params:
      gold: integer
    lines:
    - call: price
    - return: params.gold - prev.returned
  price:
  - return: 30
";

    #[test]
    fn an_imported_node_takes_args_and_returns() {
        let intro = "
imports:
  shop: ./common/shop.yml
params:
  gold: mut integer
nodes:
  main:
  - id: bought
    call: shop.buy
    args:
      gold: gold
  - set: { gold: lines.bought.returned }
  - if: lines.bought.target !== 'shop.buy'
    exit: 1
  - message: '${gold}'
  price:
  - return: 1000
";
        let files = [("intro.yml", intro), ("common/shop.yml", SHOP)];
        let mut runner = start(&files, r#"{"gold": 100}"#).unwrap();
        assert_eq!(text(&mut runner), "70");
    }

    #[test]
    fn a_template_can_name_an_imported_node() {
        let intro = "
imports: { shop: ./shop.yml }
nodes:
  main:
  - id: name
    compute: '`buy`'
  - call: 'shop.${lines.name.value}'
    args: { gold: '50' }
  - exit: prev.returned
";
        assert_eq!(exit_code(&[("intro.yml", intro), ("shop.yml", SHOP)]), 20);

        for target in ["shop.nowhere", "nowhere.buy", "nowhere"] {
            let intro = format!(
                "imports: {{ shop: ./shop.yml }}\nnodes:\n  main:\n  - id: target\n    compute: '\"{target}\"'\n  - call: '${{lines.target.value}}'\n"
            );
            let error = start(&[("intro.yml", &intro), ("shop.yml", SHOP)], "{}")
                .err()
                .unwrap();
            assert_eq!(
                error.to_string(),
                format!("call target '{target}' is not a node")
            );
        }
    }

    /// `main` of an imported file can be called, and ends like any node.
    #[test]
    fn an_imported_main_can_be_called() {
        let intro = "
imports: { other: ./other.yml }
nodes:
  main:
  - call: other.main
  - exit: prev.returned + 1
";
        let other = "nodes:\n  main:\n  - return: 4\n";
        assert_eq!(exit_code(&[("intro.yml", intro), ("other.yml", other)]), 5);
    }

    #[test]
    fn an_imported_file_sees_nothing_of_the_caller() {
        let intro = "
imports: { other: ./other.yml }
params: { gold: mut integer }
nodes:
  main:
  - id: only_here
    call: other.look
  - exit: 0
";
        let other = "nodes:\n  main: []\n  look:\n  - return: gold\n";
        let files = [("intro.yml", intro), ("other.yml", other)];
        let error = js_error(&files, r#"{"gold": 1}"#);
        assert!(
            error.starts_with("ReferenceError") && error.contains("gold"),
            "{error}"
        );
        let other = "nodes:\n  main: []\n  look:\n  - if: lines.only_here !== undefined || lines.length !== undefined\n    exit: 1\n";
        let files = [("intro.yml", intro), ("other.yml", other)];
        let runner = start(&files, r#"{"gold": 1}"#).unwrap();
        assert_eq!(runner.exit_code(), Some(0));
    }

    /// Imported by two files, a file is still one: its nodes count every visit.
    /// An imported file has global objects of its own, frozen as the dialogue's are.
    #[test]
    fn an_imported_file_cannot_change_what_expressions_read() {
        let code = exit_code(&[
            (
                "a.yml",
                "imports: { b: ./b.yml }\nnodes:\n  main:\n  - id: x\n    call: b.main\n  \
                 - exit: 'lines.x.returned === \"false,false,true\" ? 0 : 1'\n",
            ),
            (
                "b.yml",
                "nodes:\n  main:\n  - id: x\n    compute: >-\n      \
                 [Reflect.set(globalThis, 'leak', 1), Reflect.set(Math, 'leak', 1),\n      \
                 Math.random() < 1].join()\n  - return: lines.x.value\n",
            ),
        ]);
        assert_eq!(code, 0);
    }

    #[test]
    fn a_file_imported_twice_is_one_file() {
        let intro = "
imports: { a: ./a.yml, count: ./lib/count.yml }
nodes:
  main:
  - call: a.main
  - call: count.main
  - exit: prev.returned
";
        let a = "imports: { c: ./lib/count.yml }\nnodes:\n  main:\n  - call: c.main\n";
        let count = "nodes:\n  main:\n  - return: self.entered_count\n";
        let files = [("intro.yml", intro), ("a.yml", a), ("lib/count.yml", count)];
        assert_eq!(exit_code(&files), 2);
    }

    const GAME: &str = "
types:
  Item: { id: string }
  Quest: { item: Item, bonus?: integer }
events:
  reward:
    params: { quest: Quest }
    result: list<Item>
";

    #[test]
    fn imported_events_are_checked_and_sent_by_their_own_name() {
        let intro = "
imports: { game: ./game.d.yml }
types:
  Item: { other: boolean }
nodes:
  main:
  - await: game.reward
    args:
      quest: '({ item: { id: \"sword\" } })'
  - exit: prev.result.length
";
        let files = [("intro.yml", intro), ("game.d.yml", GAME)];
        let mut runner = start(&files, "{}").unwrap();
        let [event] = &sent(&mut runner)[..] else {
            panic!("one event is sent");
        };
        assert_eq!(event.name, "reward");
        assert_eq!(event.args[0].1.to_json(), json!({"item": {"id": "sword"}}));
        assert_eq!(event.result.as_ref().unwrap().to_string(), "list<Item>");

        // `Item` is the one of the file that declares the event, not of the one that sends it.
        let complete = |result| Action::Complete {
            id: event.id,
            result: Some(result),
        };
        let refused = runner.dispatch(complete(json!([{"other": true}]))).unwrap();
        assert!(!refused.is_accepted());
        let done = runner.dispatch(complete(json!([{"id": "a"}, {"id": "b"}])));
        assert!(done.unwrap().is_accepted());
        assert_eq!(runner.exit_code(), Some(2));
    }

    #[test]
    fn args_of_imported_types_are_checked_down_to_their_fields() {
        let intro = "
imports: { game: ./game.d.yml }
params:
  quests: mut map<game.Quest>
nodes:
  main:
  - set: { SET }
  - message: '${quests.a.item.id}'
";
        let args = r#"{"quests": {"a": {"item": {"id": "x"}}}}"#;
        let run = |set: &str| {
            let intro = intro.replace("SET", set);
            start(&[("intro.yml", &intro), ("game.d.yml", GAME)], args)
        };
        let mut runner = run("quests.a.item.id: '\"y\"'").unwrap();
        assert_eq!(text(&mut runner), "y");
        for set in [
            "quests.a.item.id: 1",
            "quests.a.item: '({ other: true })'",
            "quests.a: '({})'",
            "quests.b: '({ item: {} })'",
        ] {
            let error = run(set).err().unwrap().to_string();
            assert!(error.contains("set of 'quests"), "{set}: {error}");
        }
    }

    /// The args of a call are of the types of the called file.
    #[test]
    fn params_of_an_imported_node_have_its_types() {
        let shop = "
imports: { game: ./game.d.yml }
nodes:
  main: []
  sell:
    params: { item: game.Item }
    lines:
    - return: params.item.id
";
        let intro = "
imports: { shop: ./shop.yml }
nodes:
  main:
  - call: shop.sell
    args: { item: ITEM }
  - message: '${prev.returned}'
";
        let run = |item: &str| {
            let intro = intro.replace("ITEM", item);
            let files = [
                ("intro.yml", intro.as_str()),
                ("shop.yml", shop),
                ("game.d.yml", GAME),
            ];
            start(&files, "{}")
        };
        let mut runner = run("'({ id: \"bow\" })'").unwrap();
        assert_eq!(text(&mut runner), "bow");
        let error = run("'({ id: 1 })'").err().unwrap().to_string();
        assert!(
            error.starts_with("arg 'item' of the call of 'shop.sell'"),
            "{error}"
        );
    }

    /// Lines that wait work in an imported node, with its own `lines` and `valid`.
    #[test]
    fn an_imported_node_can_ask_the_player() {
        let intro = "
imports: { ask: ./ask.yml }
nodes:
  main:
  - call: ask.main
  - message: '${prev.returned}'
";
        let ask = "
nodes:
  main:
  - id: allowed
    compute: '`Ann`'
  - input: Name?
    options: { valid: self.value === lines.allowed.value }
  - return: prev.value
";
        let mut runner = start(&[("intro.yml", intro), ("ask.yml", ask)], "{}").unwrap();
        runner.dispatch(Action::Skip).unwrap();
        runner.dispatch(Action::Submit("Bob".into())).unwrap();
        assert!(runner.update_view().unwrap().as_input().is_some());
        runner.dispatch(Action::Submit("Ann".into())).unwrap();
        assert_eq!(text(&mut runner), "Ann");
    }

    #[test]
    fn an_error_in_an_imported_node_names_the_file() {
        let intro = "imports: { other: ./x/other.yml }\nnodes:\n  main:\n  - call: other.main\n";
        for (line, expected) in [
            (
                "goto: '${5}'",
                "goto target '5' is not a line of node 'main' in x/other.yml",
            ),
            ("goto: '${0}'", "(the last at main[0] in x/other.yml)"),
        ] {
            let other = format!("nodes:\n  main:\n  - {line}\n");
            let files = [("intro.yml", intro), ("x/other.yml", other.as_str())];
            let error = start(&files, "{}").err().unwrap().to_string();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn system_messages_of_imported_files_are_refused_too() {
        let intro = "imports: { a: ./a.yml }\nnodes:\n  main: []\n";
        let a = "imports: { b: ./b.yml }\nnodes:\n  main: []\n";
        let b = "nodes:\n  main:\n  - message: Saved.\n    options: { kind: system }\n";
        let dialogue = load(&[("intro.yml", intro), ("a.yml", a), ("b.yml", b)]);
        let ctx = DialogueCtx::builder()
            .allow_system_messages(Some(false))
            .build();
        let error = Runner::new(Engine::default(), dialogue, ctx).err().unwrap();
        assert!(matches!(error, StartError::SystemMessagesRefused));
    }

    #[test]
    fn actors_are_shared() {
        let intro =
            "actor: { count: 2 }\nimports: { a: ./a.yml }\nnodes:\n  main:\n  - call: a.main\n";
        let a = "actor: { count: 2 }\nnodes:\n  main:\n  - message: 'I am ${actors[1].name}'\n    owner: 1\n";
        let dialogue = load(&[("intro.yml", intro), ("a.yml", a)]);
        let ctx = DialogueCtx::builder()
            .actors(Some(r#"[{"name": "Alice"}, {"name": "Bob"}]"#))
            .unwrap()
            .build();
        let mut runner = Runner::new(Engine::default(), dialogue, ctx).unwrap();
        assert_eq!(text(&mut runner), "I am Bob");
    }
}

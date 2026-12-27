//! Keeps `schema/dialogue.schema.json` in step with the parser (`Dialogue::from_str`), and
//! `schema/declarations.schema.json` with that of declaration files.
//!
//! Every case is checked against both. When the format changes, a case here fails until
//! the schema is updated too.

use diavolo_dialogue::{Declarations, Dialogue, FaceTag, LineKind, ParamType};
use jsonschema::Validator;
use serde_json::Value;
use std::sync::LazyLock;

const SCHEMA: &str = include_str!("../schema/dialogue.schema.json");
const DECLARATIONS_SCHEMA: &str = include_str!("../schema/declarations.schema.json");
const README: &str = include_str!("../README.md");
const TESTER_EXAMPLE: &str = include_str!("../../tester/examples/dialogues/example.dialogue.yml");

static VALIDATOR: LazyLock<Validator> = LazyLock::new(|| compile(SCHEMA));
static DECLARATIONS_VALIDATOR: LazyLock<Validator> = LazyLock::new(|| compile(DECLARATIONS_SCHEMA));

fn compile(schema: &str) -> Validator {
    let schema: Value = serde_json::from_str(schema).expect("schema is valid JSON");
    jsonschema::draft202012::meta::validate(&schema).expect("schema is a valid 2020-12 schema");
    jsonschema::draft202012::new(&schema).expect("schema compiles")
}

fn schema_errors(yaml: &str) -> Vec<String> {
    errors_of(&VALIDATOR, yaml)
}

fn errors_of(validator: &Validator, yaml: &str) -> Vec<String> {
    let instance: Value = serde_yaml::from_str(yaml).expect("case is valid YAML");
    validator
        .iter_errors(&instance)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect()
}

/// The declaration file the `imports` of the README and of the cases name.
const GAME: &str = "
types:
  Quest: { id: string, title: string }
events:
  shake_screen: { params: { strength: number } }
  start_quest: { params: { quest: Quest } }
";
const SHOP: &str = "
nodes:
  main: []
  buy: { params: { gold: integer }, lines: [] }
";

/// Loads a dialogue that may import `GAME`, as any `.d.yml`, and `SHOP`, as any other file.
fn load(yaml: &str) -> Result<Dialogue, String> {
    Dialogue::load("case.yml", |path| {
        Ok::<_, String>(match path {
            "case.yml" => yaml.to_owned(),
            path if path.ends_with(".d.yml") => GAME.to_owned(),
            _ => SHOP.to_owned(),
        })
    })
    .map_err(|e| e.to_string())
}

/// Wraps lines (YAML list items without indentation) into `nodes.main`.
fn in_main(lines: &str) -> String {
    let body: String = lines.trim().lines().map(|l| format!("  {l}\n")).collect();
    format!("nodes:\n  main:\n{body}")
}

/// Same, with two actors declared.
fn in_main_2actors(lines: &str) -> String {
    format!("actor:\n  count: 2\n{}", in_main(lines))
}

fn assert_both_accept(name: &str, yaml: &str) {
    if let Err(e) = load(yaml) {
        panic!("[{name}] parser rejected: {e}\n---\n{yaml}");
    }
    let errors = schema_errors(yaml);
    assert!(
        errors.is_empty(),
        "[{name}] schema rejected:\n  {}\n---\n{yaml}",
        errors.join("\n  ")
    );
}

fn assert_both_reject(name: &str, yaml: &str) {
    assert!(load(yaml).is_err(), "[{name}] parser accepted\n---\n{yaml}");
    assert!(
        !schema_errors(yaml).is_empty(),
        "[{name}] schema accepted\n---\n{yaml}"
    );
}

/// Complete dialogues among the README's YAML blocks (those with a top-level `nodes:`).
fn readme_dialogues() -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in README.lines() {
        match (&mut current, line.trim_end()) {
            (None, "```yaml") => current = Some(String::new()),
            (Some(block), "```") => {
                if block.lines().any(|l| l == "nodes:") {
                    blocks.push(block.clone());
                }
                current = None;
            }
            (Some(block), _) => {
                block.push_str(line);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    blocks
}

#[test]
fn examples_are_accepted() {
    let readme = readme_dialogues();
    assert!(readme.len() >= 2, "README examples not found");
    for (i, yaml) in readme.iter().enumerate() {
        assert_both_accept(&format!("README block {i}"), yaml);
    }
    assert_both_accept("tester example.dialogue.yml", TESTER_EXAMPLE);
}

#[test]
#[expect(clippy::non_ascii_literal, reason = "names and texts in other scripts")]
fn valid_cases_are_accepted() {
    let cases: &[(&str, String)] = &[
        ("empty main", "nodes:\n  main: []\n".into()),
        (
            "top level",
            "name: n\nactor:\n  count: 0\nparams:\n  a: string\n  b: mut integer\n  c: number\n  d: mut boolean\nnodes:\n  main: []\n  other: []\n".into(),
        ),
        (
            "$schema",
            "$schema: https://example.com/dialogue.schema.json\nnodes:\n  main: []\n".into(),
        ),
        ("version", "version: '0.0'\nnodes:\n  main: []\n".into()),
        (
            "mutates",
            "params: { gold: mut integer }\nnodes:\n  main: { mutates: [], lines: [] }\n  a: { mutates: [gold], lines: [{ set: { gold: 1 } }] }\n  b: { params: { n: integer }, mutates: [], lines: [] }\n".into(),
        ),
        ("compute of a random number", in_main("- id: a\n  compute: Math.random()")),
        (
            "events, emitted and awaited",
            "types:\n  Quest:\n    id: string\nevents:\n  start_battle:\n    params:\n      enemy: string\n    result: string\n  give:\n    params: { quest: Quest }\n    result: list<Quest>\n  fade_out: {}\n  empty: { params: {} }\nnodes:\n  main:\n  - emit: fade_out\n  - emit: empty\n    args: {}\n  - id: battle\n    if: a\n    await: start_battle\n    args:\n      enemy: '\"slime\"'\n  - args:\n      quest: q\n    await: give\n".into(),
        ),
        ("no events", "events: {}\nnodes:\n  main: []\n".into()),
        (
            "node with params, called with args",
            "nodes:\n  main:\n  - call: greet\n    args:\n      name: player\n      times: 2\n      loud: null\n  greet:\n    params:\n      name: string\n      times: integer\n      loud: boolean\n    lines:\n    - message: hi\n".into(),
        ),
        (
            "node as a map without params",
            "nodes:\n  main:\n    lines: []\n  other:\n    params: {}\n    lines: []\n".into(),
        ),
        (
            "compound param types",
            "types:\n  Quest:\n    id: string\n    due?: integer\n    tags: list<string>\n  Log:\n    quests: map<list<Quest>>\n  Empty: {}\nparams:\n  quests: mut list<Quest>\n  bag: map<integer>\n  log: Log\nnodes:\n  main: []\n  show:\n    params:\n      quest: Quest\n      counts: list<map<number>>\n    lines: []\n".into(),
        ),
        (
            "param names",
            "params:\n  gold: integer\n  X2: string\n  _y: number\n  async: boolean\nnodes:\n  main: []\n".into(),
        ),
        (
            "actor count 255",
            "actor:\n  count: 255\nnodes:\n  main: []\n".into(),
        ),
        ("name one char", "name: a\nnodes:\n  main: []\n".into()),
        ("name quoted number", "name: '1'\nnodes:\n  main: []\n".into()),
        ("name inner spaces", "name: a  b\nnodes:\n  main: []\n".into()),
        ("name inner ideographic space", "name: \"名\\u3000前\"\nnodes:\n  main: []\n".into()),
        ("name inner line break", "name: \"a\\nb\"\nnodes:\n  main: []\n".into()),
        ("name block scalar strip", "name: |-\n  a\n  b\nnodes:\n  main: []\n".into()),
        ("name plain scalar is trimmed by YAML", "name:   a   \nnodes:\n  main: []\n".into()),
        ("message mono", in_main("- message: Hello")),
        ("message multi", in_main("- message:\n    en: Hello\n    ja: こんにちは\n    zh-Hant-TW: 你好")),
        (
            "language tags private use and grandfathered",
            in_main("- message:\n    x-pirate: Arr\n    i-klingon: nuqneH\n    en-GB-oed: Hello"),
        ),
        ("message tab and line feed", in_main("- message: \"a\\tb\\nc\"")),
        ("message escaped bidi control", in_main("- message: 'a\\u202Eb'")),
        ("message escaped backtick", in_main("- message: 'a\\`b'")),
        ("message template", in_main("- message: 'Hi ${name}'")),
        ("message id if", in_main("- id: a\n  if: x > 1\n  message: Hello")),
        (
            "message options",
            in_main_2actors(
                "- message: Hi\n  owner: 1\n  options:\n    face_tag: happy\n    speed: 1.5\n    font:\n      weight: 700\n      color: red\n      size: 12.5\n    listeners: [0, 1]",
            ),
        ),
        ("message empty options", in_main("- message: Hi\n  options: {}")),
        (
            "system message",
            in_main("- message: Saved.\n  options:\n    kind: system"),
        ),
        (
            "system confirm",
            in_main("- confirm: Save the game?\n  options:\n    message:\n      kind: system"),
        ),
        ("speech message", in_main("- message: Hi\n  options:\n    kind: speech")),
        ("confirm", in_main("- confirm: OK?")),
        (
            "confirm options",
            in_main_2actors("- confirm: OK?\n  owner: 0\n  options:\n    response:\n      yes: Y\n      no:\n        en: N\n    message:\n      speed: 0.5"),
        ),
        ("input", in_main("- input: Name?")),
        (
            "input options",
            in_main_2actors("- id: code\n  input: {en: Code?}\n  owner: 1\n  options:\n    initial: '${1}'\n    hint: {en: Digits}\n    suggestions: ['0000', {en: a}]\n    keyboard: numeric\n    trim: false\n    normalize: nfkc\n    min_length: 0\n    max_length: 4\n    pattern: '[0-9]{4}|a'\n    valid: self.value !== '1234'\n    message:\n      speed: 0.5"),
        ),
        ("choice list", in_main("- choice: [a, b]")),
        ("choice map", in_main("- choice:\n    foo: Foo\n    bar:\n      en: Bar")),
        (
            "item keys with _ and digits",
            in_main("- choice:\n    buy_item: Buy\n    _2: 買う\n  options:\n    default: buy_item"),
        ),
        ("item key index", in_main("- choice:\n    '0': a\n    '12': b")),
        (
            "message data",
            in_main(
                "- message: Hi\n  options:\n    data: { voice: a_01, volume: 0.5, x: [1, null, { y: true }] }\n- confirm: Hi\n  options:\n    message: { data: {} }",
            ),
        ),
        ("node name with _ and digits", "nodes:\n  main: []\n  buy_potion2: []\n".into()),
        (
            "choice options",
            in_main_2actors(
                "- choice: [a, b]\n  options:\n    message:\n      texts: Pick\n      owner: 0\n      options:\n        speed: 1.0\n    default: '1'\n    timeout: 0",
            ),
        ),
        (
            "choice item conditions",
            in_main(
                "- choice: [a, b, c]\n  options:\n    items:\n      '0': { if: gold > 1, enabled: '!sold' }\n      '1': {}\n    default: '1'",
            ),
        ),
        (
            "choice calls",
            format!(
                "{}  open: {{ params: {{ n: integer }}, lines: [] }}\n",
                in_main(
                    "- choice: [a, b, c]\n  options:\n    call: open\n    args: { n: 1 }\n    items:\n      '1': { if: x, call: '${x}' }\n      '2': { call: false }",
                )
            ),
        ),
        (
            "choice expression with call",
            in_main("- choice: items\n  options:\n    call: main"),
        ),
        (
            "choice item without call with timeout",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { call: false }\n    timeout: 1"),
        ),
        ("choice items empty", in_main("- choice: [a]\n  options:\n    items: {}")),
        ("choice float timeout", in_main("- choice: [a]\n  options:\n    timeout: 2.5")),
        ("choice large timeout", in_main("- choice: [a]\n  options:\n    timeout: 1e19")),
        ("selection list", in_main("- selection: [a, b]")),
        (
            "selection options",
            in_main_2actors(
                "- selection:\n    sword: Sword\n    shield: Shield\n  options:\n    message:\n      texts: Pick\n      owner: 0\n    initial: [shield]\n    min: 1\n    max: 2",
            ),
        ),
        ("selection min 0", in_main("- selection: [a]\n  options:\n    min: 0")),
        (
            "selection quantity",
            in_main(
                "- selection:\n    potion: Potion\n    ether: Ether\n  options:\n    quantity:\n      min: -20\n      max: 20\n      items:\n        ether: { min: 0, max: 5 }\n    initial: { potion: -3, ether: 0 }",
            ),
        ),
        (
            "selection quantity expressions",
            in_main(
                "- selection: [a, b]\n  options:\n    quantity:\n      min: '-inventory.potion'\n      max: 20\n      items:\n        '1': { max: 'Math.floor(gold / 50)' }\n    initial: { '0': 3 }",
            ),
        ),
        (
            "choice items expression",
            in_main(
                "- choice: 'quests.map(quest => ({ key: quest.id, text: quest.title }))'\n  options:\n    default: later\n    timeout: 5",
            ),
        ),
        (
            "selection items expression",
            in_main(
                "- selection: 'bag.map(item => ({ key: item.id, text: item.name }))'\n  options:\n    quantity: { max: 9 }\n    min: 1",
            ),
        ),
        (
            "selection total and valid",
            in_main(
                "- selection: [a, b]\n  options:\n    quantity:\n      min: -9\n      max: 9\n      total: { min: -3, max: 'bag.room' }\n    valid: 'gold >= 50 * (self.quantities[\"0\"] ?? 0)'",
            ),
        ),
        (
            "selection total without 0",
            in_main("- selection: [a]\n  options:\n    quantity:\n      total: { min: 1, max: 1 }"),
        ),
        (
            "selection quantity bounds left out",
            in_main("- selection: [a]\n  options:\n    quantity: {}"),
        ),
        (
            "selection quantity item with no bounds",
            in_main("- selection: [a]\n  options:\n    quantity:\n      items:\n        '0': {}"),
        ),
        (
            "selection initial empty list",
            in_main("- selection: [a]\n  options:\n    initial: []"),
        ),
        (
            "selection initial empty map with quantity",
            in_main("- selection: [a]\n  options:\n    quantity: {}\n    initial: {}"),
        ),
        (
            "empty maps written as such",
            "types:\n  Empty: {}\nparams: {}\nnodes:\n  main:\n  - call: foo\n    args: {}\n  foo:\n    params: {}\n    lines: []\n".into(),
        ),
        (
            "set",
            "types:\n  Item: { n: integer, note?: string }\n\
             params:\n  gold: mut integer\n  met: mut boolean\n  bag: mut map<Item>\n\
             nodes:\n  main:\n  - set:\n      gold: gold - 30\n      met: true\n\
             \x20     bag.potion.n: 1\n      bag.ether: '{ n: 1 }'\n"
                .into(),
        ),
        ("compute", in_main("- id: a\n  compute: score * 2")),
        ("compute number", in_main("- id: a\n  compute: 1.5")),
        ("compute bool", in_main("- compute: false\n  id: a")),
        ("goto number", in_main("- goto: 0")),
        ("goto id", in_main("- id: top\n  goto: top")),
        ("id with digits", in_main("- id: step2\n  goto: step2")),
        ("id with _", in_main("- id: _a\n  return: x")),
        ("id quoted true", in_main("- id: 'true'\n  return: x")),
        ("if quoted true", in_main("- if: 'true'\n  return: x")),
        ("if quoted number", in_main("- if: '1 > 0'\n  return: x")),
        ("goto template", in_main("- goto: '${x ? \"a\" : \"b\"}'")),
        ("goto quoted index", in_main("- goto: '0'")),
        // A text with no `${...}` is read once its escapes are resolved.
        ("goto escaped id", in_main("- id: ab\n  return: x\n- goto: 'a\\x62'")),
        ("goto escaped index", in_main("- goto: '\\x30'")),
        ("call", "nodes:\n  main:\n  - call: other\n  other: []\n".into()),
        ("call template", in_main("- call: '${x}'")),
        (
            "imports",
            format!(
                "imports:\n  game: ./game.dialogue.d.yml\n  shop: ../a/shop.yml\n  other: other.json\n\
                 types:\n  Log: {{ quests: list<game.Quest> }}\n\
                 params:\n  quest: mut game.Quest\n{}",
                in_main(
                    "- emit: game.shake_screen\n  args: { strength: 1 }\n\
                     - await: game.start_quest\n  args: { quest: quest }\n\
                     - call: shop.buy\n  args: { gold: 1 }\n\
                     - call: shop.main"
                )
            ),
        ),
        ("no imports", format!("imports: {{}}\n{}", in_main("- message: a"))),
        (
            "call escaped node name",
            "nodes:\n  main:\n  - call: 'a\\x62'\n  ab: []\n".into(),
        ),
        ("return string", in_main("- return: '\"done\"'")),
        ("return number", in_main("- return: 4.5")),
        ("return negative", in_main("- return: -1")),
        ("return bool", in_main("- return: false")),
        ("return null", in_main("- return: null")),
        ("wait", in_main("- wait: 0.5\n- wait: 2\n  id: pause\n  if: 'true'\n- wait: 0.001")),
        (
            "emphases",
            format!(
                "emphases: [danger, item]\n{}",
                in_main("- message: <em kind=danger>a</em>")
            ),
        ),
        ("no emphases", format!("emphases: []\n{}", in_main("- message: a"))),
        (
            "tags",
            in_main(
                r#"- message: a<pause seconds=0.5><em>b</em> <3 \<b>
- choice: ['<ruby reading="x y">c</ruby>']"#,
            ),
        ),
        ("exit code", in_main("- exit: 255")),
        ("exit expr", in_main("- exit: 'ok ? 0 : 1'")),
        ("return string with escaped bidi control", in_main("- return: 'x + \"\\u202E\"'")),
    ];
    for (name, yaml) in cases {
        assert_both_accept(name, yaml);
    }
}

#[test]
#[expect(clippy::non_ascii_literal, reason = "names and texts in other scripts")]
fn invalid_cases_are_rejected() {
    let cases: &[(&str, String)] = &[
        // top level
        ("no nodes", "name: n\n".into()),
        ("no main", "nodes:\n  other: []\n".into()),
        (
            "mutates on main",
            "params: { gold: mut integer }\nnodes:\n  main: { mutates: [gold], lines: [] }\n".into(),
        ),
        (
            "mutates twice",
            "params: { gold: mut integer }\nnodes:\n  main: []\n  a: { mutates: [gold, gold], lines: [] }\n".into(),
        ),
        (
            "mutates of one name",
            "params: { gold: mut integer }\nnodes:\n  main: []\n  a: { mutates: gold, lines: [] }\n".into(),
        ),
        (
            "mutates of no param name",
            "nodes:\n  main: []\n  a: { mutates: [1st], lines: [] }\n".into(),
        ),
        (
            "mutates without lines",
            "params: { gold: mut integer }\nnodes:\n  main: []\n  a: { mutates: [gold] }\n".into(),
        ),
        ("mutates null", "nodes:\n  main: []\n  a:\n    mutates:\n    lines: []\n".into()),
        ("empty node name", "nodes:\n  main: []\n  '': []\n".into()),
        ("node name with -", "nodes:\n  main: []\n  a-b: []\n".into()),
        (
            "node name in Japanese",
            "nodes:\n  main: []\n  序章: []\n".into(),
        ),
        (
            "node name starting with digit",
            "nodes:\n  main: []\n  1st: []\n".into(),
        ),
        (
            "call node name with space",
            "nodes:\n  main:\n  - call: a b\n  'a b': []\n".into(),
        ),
        ("message empty multi", in_main("- message: {}")),
        ("id with $", in_main("- id: _a$\n  return: x")),
        (
            "id in Japanese",
            in_main("- id: 購入確認\n  goto: 購入確認"),
        ),
        (
            "item key with space",
            in_main("- choice:\n    buy item: Buy"),
        ),
        ("item key in Japanese", in_main("- choice:\n    買う: 買う")),
        (
            "item key with leading zero",
            in_main("- choice:\n    '01': a"),
        ),
        (
            "mut node param",
            "nodes:\n  main: []\n  foo:\n    params:\n      n: mut integer\n    lines: []\n".into(),
        ),
        (
            "main with params",
            "nodes:\n  main:\n    params:\n      n: integer\n    lines: []\n".into(),
        ),
        (
            "node map without lines",
            "nodes:\n  main: []\n  foo:\n    params:\n      n: integer\n".into(),
        ),
        (
            "unknown node key",
            "nodes:\n  main: []\n  foo:\n    lines: []\n    other: 1\n".into(),
        ),
        (
            "node param named params",
            "nodes:\n  main: []\n  foo:\n    params:\n      params: integer\n    lines: []\n"
                .into(),
        ),
        (
            "event without a value",
            "events:\n  a:\nnodes:\n  main: []\n".into(),
        ),
        (
            "event name with hyphen",
            "events:\n  a-b: {}\nnodes:\n  main: []\n".into(),
        ),
        (
            "event params without a value",
            "events:\n  a:\n    params:\nnodes:\n  main: []\n".into(),
        ),
        (
            "event result without a value",
            "events:\n  a:\n    result:\nnodes:\n  main: []\n".into(),
        ),
        (
            "mut event param",
            "events:\n  a:\n    params: { n: mut integer }\nnodes:\n  main: []\n".into(),
        ),
        (
            "mut event result",
            "events:\n  a:\n    result: mut integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "event param named params",
            "events:\n  a:\n    params: { params: integer }\nnodes:\n  main: []\n".into(),
        ),
        (
            "unknown event key",
            "events:\n  a:\n    returns: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "events without a value",
            "events:\nnodes:\n  main: []\n".into(),
        ),
        ("emit empty string", in_main("- emit: ''")),
        ("await a template", in_main("- await: '${x}'")),
        ("emit a number", in_main("- emit: 1")),
        ("emit and await", in_main("- emit: a\n  await: a")),
        ("options on await", in_main("- await: a\n  options: {}")),
        (
            "args on compute",
            in_main("- id: a\n  compute: x\n  args:\n    a: 1"),
        ),
        ("args on set", in_main("- set: { a: 1 }\n  args:\n    a: 1")),
        ("args as a list", in_main("- call: main\n  args: [1]")),
        ("empty arg", in_main("- call: main\n  args:\n    a: ''")),
        (
            "dialogue param named params",
            "params:\n  params: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name in Japanese",
            "params:\n  所持金: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name with $",
            "params:\n  $x: string\nnodes:\n  main: []\n".into(),
        ),
        (
            "unknown top-level key",
            "foo: 1\nnodes:\n  main: []\n".into(),
        ),
        ("name not string", "name: [1]\nnodes:\n  main: []\n".into()),
        // YAML reads these as a number, a boolean and null, not as their text.
        ("name number", "name: 1\nnodes:\n  main: []\n".into()),
        ("name bool", "name: true\nnodes:\n  main: []\n".into()),
        ("$schema number", "$schema: 1\nnodes:\n  main: []\n".into()),
        // An optional key, when written, needs a value: null is not the same as leaving it out.
        ("name null", "name: null\nnodes:\n  main: []\n".into()),
        ("name empty value", "name:\nnodes:\n  main: []\n".into()),
        ("$schema null", "$schema: ~\nnodes:\n  main: []\n".into()),
        // YAML reads an unquoted `0.0` as a number.
        (
            "version number",
            "version: 0.0\nnodes:\n  main: []\n".into(),
        ),
        ("version null", "version: ~\nnodes:\n  main: []\n".into()),
        (
            "version without minor",
            "version: '1'\nnodes:\n  main: []\n".into(),
        ),
        (
            "version newer minor",
            "version: '0.1'\nnodes:\n  main: []\n".into(),
        ),
        (
            "version newer major",
            "version: '1.0'\nnodes:\n  main: []\n".into(),
        ),
        (
            "version leading zero",
            "version: '01.0'\nnodes:\n  main: []\n".into(),
        ),
        (
            "actor count null",
            "actor:\n  count: null\nnodes:\n  main: []\n".into(),
        ),
        ("empty name", "name: ''\nnodes:\n  main: []\n".into()),
        (
            "whitespace-only name",
            "name: ' '\nnodes:\n  main: []\n".into(),
        ),
        (
            "tab and newline name",
            "name: \"\\t\\n\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "ideographic space name",
            "name: \"\\u3000\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "name leading space",
            "name: ' a'\nnodes:\n  main: []\n".into(),
        ),
        (
            "name trailing space",
            "name: 'a '\nnodes:\n  main: []\n".into(),
        ),
        (
            "name trailing tab",
            "name: \"a\\t\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "name leading ideographic space",
            "name: \"\\u3000a\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "name trailing no-break space",
            "name: \"a\\u00A0\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "name block scalar clip",
            "name: |\n  a\nnodes:\n  main: []\n".into(),
        ),
        // Whitespace in Rust but not in JavaScript's `\s`, and the other way round.
        (
            "name trailing NEL",
            "name: \"a\\u0085\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "name leading BOM",
            "name: \"\\uFEFFa\"\nnodes:\n  main: []\n".into(),
        ),
        (
            "actor count too large",
            "actor:\n  count: 256\nnodes:\n  main: []\n".into(),
        ),
        (
            "actor count negative",
            "actor:\n  count: -1\nnodes:\n  main: []\n".into(),
        ),
        ("empty actor", "actor: {}\nnodes:\n  main: []\n".into()),
        (
            "unknown actor key",
            "actor:\n  count: 1\n  names: []\nnodes:\n  main: []\n".into(),
        ),
        (
            "unknown arg type",
            "params:\n  a: text\nnodes:\n  main: []\n".into(),
        ),
        (
            "lowercase type name",
            "types:\n  quest:\n    id: string\nnodes:\n  main: []\n".into(),
        ),
        (
            "mut field",
            "types:\n  Quest:\n    id: mut string\nnodes:\n  main: []\n".into(),
        ),
        (
            "field name with a dash",
            "types:\n  Quest:\n    my-id: string\nnodes:\n  main: []\n".into(),
        ),
        (
            "map without its type",
            "params:\n  a: map\nnodes:\n  main: []\n".into(),
        ),
        (
            "mut node param of a list",
            "nodes:\n  main: []\n  foo:\n    params:\n      n: mut list<integer>\n    lines: []\n"
                .into(),
        ),
        (
            "arg mut only",
            "params:\n  a: mut\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg not string",
            "params:\n  a: 1\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name empty",
            "params:\n  '': string\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name not identifier",
            "params:\n  my-gold: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name starts with digit",
            "params:\n  1st: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name reserved word",
            "params:\n  class: string\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name runtime global",
            "params:\n  lines: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "arg name builtin global",
            "params:\n  Date: string\nnodes:\n  main: []\n".into(),
        ),
        ("node not list", "nodes:\n  main: {}\n".into()),
        // line structure
        ("line not map", in_main("- Hello")),
        ("no line type", in_main("- id: a")),
        ("if empty", in_main("- if: ''\n  return: x")),
        ("if blank", in_main("- if: '  '\n  return: x")),
        ("if bool", in_main("- if: true\n  return: x")),
        ("if false", in_main("- if: false\n  return: x")),
        ("if number", in_main("- if: 1\n  return: x")),
        ("if null", in_main("- if: null\n  return: x")),
        ("if tilde", in_main("- if: ~\n  return: x")),
        ("if list", in_main("- if: [a]\n  return: x")),
        ("if map", in_main("- if: {a: 1}\n  return: x")),
        ("id bool", in_main("- id: true\n  return: x")),
        ("id null", in_main("- id: null\n  return: x")),
        ("id empty", in_main("- id: ''\n  return: x")),
        ("id numeric", in_main("- id: '1'\n  return: x")),
        ("id numeric with plus", in_main("- id: '+1'\n  return: x")),
        ("id leading zeros", in_main("- id: '007'\n  return: x")),
        ("id negative number", in_main("- id: '-1'\n  return: x")),
        ("id starting with digit", in_main("- id: 1a\n  return: x")),
        ("id with hyphen", in_main("- id: step-2\n  return: x")),
        ("id with space", in_main("- id: a b\n  return: x")),
        ("id with dot", in_main("- id: a.b\n  return: x")),
        ("id emoji", in_main("- id: '😀'\n  return: x")),
        ("id number", in_main("- id: 1\n  return: x")),
        ("two line types", in_main("- message: a\n  goto: 0")),
        ("unknown line key", in_main("- message: a\n  foo: 1")),
        ("owner with choice", in_main("- choice: [a]\n  owner: 0")),
        ("owner with goto", in_main("- owner: 0\n  goto: 0")),
        (
            "options with compute",
            in_main("- id: a\n  compute: x\n  options: {}"),
        ),
        ("eval, which is no line type", in_main("- eval: x")),
        ("options with exit", in_main("- options: {}\n  exit: 0")),
        // values
        ("message number", in_main("- message: 1")),
        ("message list", in_main("- message: [a]")),
        (
            "bad language tag",
            in_main("- message:\n    not a tag: Hello"),
        ),
        ("multi text not string", in_main("- message:\n    en: [a]")),
        ("owner negative", in_main("- message: a\n  owner: -1")),
        ("owner too large", in_main("- message: a\n  owner: 256")),
        ("owner string", in_main("- message: a\n  owner: zero")),
        (
            "message kind unknown",
            in_main("- message: a\n  options:\n    kind: narrator"),
        ),
        (
            "speed string",
            in_main("- message: a\n  options:\n    speed: fast"),
        ),
        (
            "font weight float",
            in_main("- message: a\n  options:\n    font:\n      weight: 1.5"),
        ),
        (
            "listeners not list",
            in_main("- message: a\n  options:\n    listeners: 1"),
        ),
        (
            "listener too large",
            in_main("- message: a\n  options:\n    listeners: [256]"),
        ),
        (
            "confirm response missing no",
            in_main("- confirm: OK?\n  options:\n    response:\n      yes: Y"),
        ),
        (
            "confirm response not map",
            in_main("- confirm: OK?\n  options:\n    response: Y"),
        ),
        (
            "input empty suggestions",
            in_main("- input: a\n  options:\n    suggestions: []"),
        ),
        (
            "input suggestion not text",
            in_main("- input: a\n  options:\n    suggestions: [1]"),
        ),
        (
            "input unknown keyboard",
            in_main("- input: a\n  options:\n    keyboard: phone"),
        ),
        (
            "input unknown form",
            in_main("- input: a\n  options:\n    normalize: NFC"),
        ),
        (
            "input trim not boolean",
            in_main("- input: a\n  options:\n    trim: 1"),
        ),
        (
            "input max_length 0",
            in_main("- input: a\n  options:\n    max_length: 0"),
        ),
        (
            "input min_length negative",
            in_main("- input: a\n  options:\n    min_length: -1"),
        ),
        (
            "input empty pattern",
            in_main("- input: a\n  options:\n    pattern: ''"),
        ),
        (
            "input pattern not string",
            in_main("- input: a\n  options:\n    pattern: 1"),
        ),
        (
            "input pattern bidi control",
            in_main("- input: a\n  options:\n    pattern: \"y\\u202D\""),
        ),
        (
            "input blank valid",
            in_main("- input: a\n  options:\n    valid: ' '"),
        ),
        (
            "input unknown option",
            in_main("- input: a\n  options:\n    maxlength: 1"),
        ),
        (
            "input hint null",
            in_main("- input: a\n  options:\n    hint: null"),
        ),
        ("choice empty list", in_main("- choice: []")),
        ("selection empty list", in_main("- selection: []")),
        (
            "selection quantity min above 0",
            in_main("- selection: [a]\n  options:\n    quantity: { min: 1, max: 9 }"),
        ),
        (
            "selection quantity max below 0",
            in_main("- selection: [a]\n  options:\n    quantity: { min: -9, max: -1 }"),
        ),
        (
            "selection quantity item min above 0",
            in_main(
                "- selection: [a]\n  options:\n    quantity:\n      items:\n        '0': { min: 1 }",
            ),
        ),
        (
            "selection quantity too large",
            in_main("- selection: [a]\n  options:\n    quantity: { max: 9007199254740992 }"),
        ),
        (
            "selection quantity empty expression",
            in_main("- selection: [a]\n  options:\n    quantity: { max: '' }"),
        ),
        (
            "selection quantity float",
            in_main("- selection: [a]\n  options:\n    quantity: { max: 1.5 }"),
        ),
        (
            "selection total float",
            in_main("- selection: [a]\n  options:\n    quantity:\n      total: { max: 2.5 }"),
        ),
        (
            "selection total unknown key",
            in_main("- selection: [a]\n  options:\n    quantity:\n      total: { each: 1 }"),
        ),
        (
            "selection valid not a string",
            in_main("- selection: [a]\n  options:\n    valid: true"),
        ),
        (
            "selection valid empty",
            in_main("- selection: [a]\n  options:\n    valid: ' '"),
        ),
        (
            "selection quantity unknown key",
            in_main("- selection: [a]\n  options:\n    quantity: { step: 1 }"),
        ),
        (
            "selection initial quantity string",
            in_main(
                "- selection: [a]\n  options:\n    quantity: { max: 9 }\n    initial: { '0': '2' }",
            ),
        ),
        (
            "selection with owner",
            in_main("- selection: [a]\n  owner: 0"),
        ),
        (
            "selection initial twice",
            in_main("- selection: [a, b]\n  options:\n    initial: ['0', '0']"),
        ),
        (
            "selection max 0",
            in_main("- selection: [a]\n  options:\n    max: 0"),
        ),
        (
            "selection min negative",
            in_main("- selection: [a]\n  options:\n    min: -1"),
        ),
        (
            "selection initial not a list",
            in_main("- selection: [a]\n  options:\n    initial: '0'"),
        ),
        (
            "selection with default",
            in_main("- selection: [a]\n  options:\n    default: '0'"),
        ),
        ("choice empty map", in_main("- choice: {}")),
        ("choice empty expression", in_main("- choice: ' '")),
        ("choice item number", in_main("- choice: [1]")),
        ("item key empty", in_main("- choice:\n    '': Foo")),
        (
            "item key leading space",
            in_main("- choice:\n    ' foo': Foo"),
        ),
        (
            "item key trailing space",
            in_main("- choice:\n    'foo ': Foo"),
        ),
        ("item key newline", in_main("- choice:\n    \"a\\nb\": Foo")),
        (
            "choice default leading space",
            in_main("- choice:\n    foo: Foo\n  options:\n    default: ' foo'"),
        ),
        (
            "choice message without texts",
            in_main("- choice: [a]\n  options:\n    message:\n      owner: 0"),
        ),
        (
            "choice message with message key",
            in_main("- choice: [a]\n  options:\n    message:\n      message: Pick"),
        ),
        (
            "choice default number",
            in_main("- choice: [a, b]\n  options:\n    default: 1"),
        ),
        (
            "choice timeout too large",
            in_main("- choice: [a]\n  options:\n    timeout: 2e19"),
        ),
        (
            "choice timeout negative",
            in_main("- choice: [a]\n  options:\n    timeout: -1"),
        ),
        (
            "choice timeout string",
            in_main("- choice: [a]\n  options:\n    timeout: soon"),
        ),
        ("set empty", in_main("- set: {}")),
        ("set null", in_main("- set: ~")),
        ("set string", in_main("- set: gold = 1")),
        ("set list", in_main("- set: [gold]")),
        ("set to null", in_main("- set: { gold: null }")),
        ("set to a list", in_main("- set: { gold: [1] }")),
        ("set to an empty string", in_main("- set: { gold: '' }")),
        ("set of an element", in_main("- set: { 'quests[0]': 1 }")),
        ("set of an empty name", in_main("- set: { bag.: 1 }")),
        ("compute without id", in_main("- compute: 1")),
        ("compute null", in_main("- id: a\n  compute: null")),
        ("compute list", in_main("- id: a\n  compute: [1]")),
        ("goto negative", in_main("- goto: -1")),
        ("goto float", in_main("- goto: 1.5")),
        ("goto bool", in_main("- goto: true")),
        ("goto not an id", in_main("- goto: foo-bar")),
        ("goto signed string", in_main("- goto: '+1'")),
        ("goto empty string", in_main("- goto: ''")),
        ("goto leading zero", in_main("- goto: '00'")),
        ("goto leading zero unquoted", in_main("- goto: 007")),
        ("call number", in_main("- call: 1")),
        ("call empty string", in_main("- call: ''")),
        ("call in an import of an import", in_main("- call: a.b.c")),
        ("call in an import with no name", in_main("- call: .buy")),
        ("emit in an import with no name", in_main("- emit: .a")),
        (
            "imports null",
            format!("imports:\n{}", in_main("- message: a")),
        ),
        (
            "import name with hyphen",
            format!("imports: {{ a-b: ./a.yml }}\n{}", in_main("- message: a")),
        ),
        (
            "import path not a string",
            format!("imports: {{ a: 1 }}\n{}", in_main("- message: a")),
        ),
        (
            "import path empty",
            format!("imports: {{ a: '' }}\n{}", in_main("- message: a")),
        ),
        (
            "import path absolute",
            format!("imports: {{ a: /a.yml }}\n{}", in_main("- message: a")),
        ),
        (
            "import path with backslash",
            format!("imports: {{ a: 'a\\b.yml' }}\n{}", in_main("- message: a")),
        ),
        (
            "import path URL",
            format!(
                "imports: {{ a: 'https://example.com/a.yml' }}\n{}",
                in_main("- message: a")
            ),
        ),
        (
            "import path to a directory",
            format!("imports: {{ a: a/.. }}\n{}", in_main("- message: a")),
        ),
        ("return list", in_main("- return: [1]")),
        ("return empty string", in_main("- return: ''")),
        ("compute empty string", in_main("- id: a\n  compute: ''")),
        ("compute blank string", in_main("- id: a\n  compute: '  '")),
        (
            "emphases twice",
            format!("emphases: [a, a]\n{}", in_main("- message: a")),
        ),
        (
            "emphases map",
            format!("emphases: {{ a: {{}} }}\n{}", in_main("- message: a")),
        ),
        (
            "emphases name",
            format!("emphases: [a b]\n{}", in_main("- message: a")),
        ),
        (
            "emphases null",
            format!("emphases:\n{}", in_main("- message: a")),
        ),
        ("wait zero", in_main("- wait: 0")),
        ("wait below the least", in_main("- wait: 0.0009999999999")),
        ("wait negative", in_main("- wait: -1")),
        ("wait too large", in_main("- wait: 2e19")),
        ("wait string", in_main("- wait: '1'")),
        ("wait null", in_main("- wait:")),
        ("wait with options", in_main("- wait: 1\n  options: {}")),
        ("exit too large", in_main("- exit: 256")),
        ("exit negative", in_main("- exit: -1")),
        ("exit float", in_main("- exit: 1.5")),
        ("exit bool", in_main("- exit: true")),
        ("exit empty string", in_main("- exit: ''")),
        ("exit blank string", in_main("- exit: '  '")),
        // Blank is whitespace in Rust or in JavaScript: U+0085 is only the former, U+FEFF only
        // the latter.
        (
            "compute NEL only",
            in_main("- id: a\n  compute: \"\\u0085\""),
        ),
        (
            "compute BOM only",
            in_main("- id: a\n  compute: \"\\uFEFF\""),
        ),
        ("if NEL only", in_main("- if: \"\\u0085\"\n  return: x")),
        ("return BOM only", in_main("- return: \"\\uFEFF\"")),
        ("exit NEL only", in_main("- exit: \"\\u0085\"")),
        // JavaScript code may not hold a bidirectional control as written.
        (
            "compute bidi control",
            in_main("- id: a\n  compute: \"x\\u202E\""),
        ),
        (
            "if bidi control",
            in_main("- if: \"x\\u2066\"\n  return: x"),
        ),
        ("return bidi control", in_main("- return: \"x\\u2069\"")),
        ("exit bidi control", in_main("- exit: \"0\\u202A\"")),
        // A text may not hold a control character but tab and line feed, nor a bidirectional
        // control or U+FEFF, as written.
        ("message carriage return", in_main("- message: \"a\\rb\"")),
        ("message control char", in_main("- message: \"a\\u0001b\"")),
        ("message DEL", in_main("- message: \"a\\u007Fb\"")),
        ("message C1 control", in_main("- message: \"a\\u0085b\"")),
        ("message bidi control", in_main("- message: \"a\\u202Eb\"")),
        ("message BOM", in_main("- message: \"a\\uFEFFb\"")),
        (
            "multi text bidi control",
            in_main("- message:\n    en: \"a\\u2067b\""),
        ),
        (
            "choice text control char",
            in_main("- choice: [\"a\\u0007\"]"),
        ),
        (
            "confirm response bidi control",
            in_main(
                "- confirm: OK?\n  options:\n    response:\n      yes: \"y\\u202D\"\n      no: n",
            ),
        ),
        (
            "goto template bidi control",
            in_main("- goto: \"${x}\\u202E\""),
        ),
        (
            "call template control char",
            in_main("- call: \"${x}\\u0001\""),
        ),
        // unknown option keys
        (
            "unknown message option",
            in_main("- message: a\n  options:\n    speeed: 1.0"),
        ),
        (
            "unknown font key",
            in_main("- message: a\n  options:\n    font:\n      family: serif"),
        ),
        (
            "unknown confirm option",
            in_main("- confirm: a\n  options:\n    respons: {}"),
        ),
        (
            "unknown confirm response key",
            in_main("- confirm: a\n  options:\n    response: {yes: y, no: n, maybe: m}"),
        ),
        (
            "unknown confirm message option",
            in_main("- confirm: a\n  options:\n    message:\n      speeed: 1.0"),
        ),
        (
            "unknown choice option",
            in_main("- choice: [a]\n  options:\n    timout: 1"),
        ),
        (
            "unknown choice message key",
            in_main("- choice: [a]\n  options:\n    message:\n      texts: m\n      ownr: 1"),
        ),
        // null option values
        (
            "message data null",
            in_main("- message: a\n  options:\n    data:"),
        ),
        (
            "message data string",
            in_main("- message: a\n  options:\n    data: voice"),
        ),
        (
            "message data list",
            in_main("- message: a\n  options:\n    data: [voice]"),
        ),
        (
            "face tag null",
            in_main("- message: a\n  options:\n    face_tag: null"),
        ),
        (
            "unknown face tag",
            in_main("- message: a\n  options:\n    face_tag: hapy"),
        ),
        (
            "face tag number",
            in_main("- message: a\n  options:\n    face_tag: 1"),
        ),
        (
            "speed null",
            in_main("- message: a\n  options:\n    speed: ~"),
        ),
        ("font null", in_main("- message: a\n  options:\n    font:")),
        (
            "font weight null",
            in_main("- message: a\n  options:\n    font:\n      weight: null"),
        ),
        (
            "font color null",
            in_main("- message: a\n  options:\n    font:\n      color: null"),
        ),
        (
            "font size null",
            in_main("- message: a\n  options:\n    font:\n      size: null"),
        ),
        (
            "listeners null",
            in_main("- message: a\n  options:\n    listeners: null"),
        ),
        (
            "confirm response null",
            in_main("- confirm: a\n  options:\n    response: null"),
        ),
        (
            "confirm message options null",
            in_main("- confirm: a\n  options:\n    message: null"),
        ),
        (
            "choice message null",
            in_main("- choice: [a]\n  options:\n    message: null"),
        ),
        (
            "choice default null",
            in_main("- choice: [a]\n  options:\n    default: null"),
        ),
        (
            "choice timeout null",
            in_main("- choice: [a]\n  options:\n    timeout: null"),
        ),
        (
            "choice message owner null",
            in_main("- choice: [a]\n  options:\n    message:\n      texts: m\n      owner: null"),
        ),
        (
            "choice message options null",
            in_main("- choice: [a]\n  options:\n    message:\n      texts: m\n      options: null"),
        ),
        ("options null", in_main("- message: a\n  options: null")),
        ("owner null", in_main("- message: a\n  owner: null")),
        // A map or a list written with no value is no empty one.
        ("params null", "params:\nnodes:\n  main: []\n".into()),
        ("types null", "types:\nnodes:\n  main: []\n".into()),
        (
            "record type null",
            "types:\n  Quest:\nnodes:\n  main: []\n".into(),
        ),
        ("main null", "nodes:\n  main:\n".into()),
        ("node null", "nodes:\n  main: []\n  foo:\n".into()),
        (
            "node params null",
            "nodes:\n  main: []\n  foo:\n    params:\n    lines: []\n".into(),
        ),
        (
            "node lines null",
            "nodes:\n  main: []\n  foo:\n    lines:\n".into(),
        ),
        (
            "args null",
            "nodes:\n  main:\n  - call: foo\n    args:\n  foo: []\n".into(),
        ),
        (
            "selection quantity items null",
            in_main("- selection: [a]\n  options:\n    quantity:\n      items:"),
        ),
        (
            "selection quantity item null",
            in_main("- selection: [a]\n  options:\n    quantity:\n      items:\n        '0':"),
        ),
        (
            "choice items null",
            in_main("- choice: [a]\n  options:\n    items:"),
        ),
        (
            "choice item null",
            in_main("- choice: [a]\n  options:\n    items:\n      '0':"),
        ),
        (
            "choice item if null",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { if: }"),
        ),
        (
            "choice item if boolean",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { if: true }"),
        ),
        (
            "choice item enabled empty",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { enabled: ' ' }"),
        ),
        (
            "choice item unknown condition",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { unless: x }"),
        ),
        (
            "choice call empty",
            in_main("- choice: [a]\n  options:\n    call: ''"),
        ),
        (
            "choice call false",
            in_main("- choice: [a]\n  options:\n    call: false"),
        ),
        (
            "choice args without call",
            in_main("- choice: [a]\n  options:\n    args: {}"),
        ),
        (
            "choice item call true",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { call: true }"),
        ),
        (
            "choice item call without a value",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { call: }"),
        ),
        (
            "choice item args without call",
            in_main(
                "- choice: [a]\n  options:\n    call: main\n    items:\n      '0': { args: {} }",
            ),
        ),
        (
            "choice item args with call false",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { call: false, args: {} }"),
        ),
        (
            "choice call with timeout",
            in_main("- choice: [a]\n  options:\n    call: main\n    timeout: 1"),
        ),
        (
            "choice item call with timeout",
            in_main(
                "- choice: [a]\n  options:\n    items:\n      '0': { call: main }\n    timeout: 1",
            ),
        ),
        (
            "choice items with an invalid key",
            in_main("- choice: [a]\n  options:\n    items:\n      'a b': {}"),
        ),
        // The form of a selection's `initial` follows `quantity`.
        (
            "selection initial quantities without quantity",
            in_main("- selection: [a, b]\n  options:\n    initial: { '0': 1 }"),
        ),
        (
            "selection initial empty map without quantity",
            in_main("- selection: [a, b]\n  options:\n    initial: {}"),
        ),
        (
            "selection initial keys with quantity",
            in_main(
                "- selection: [a, b]\n  options:\n    quantity: { max: 9 }\n    initial: ['0']",
            ),
        ),
        // Items from an expression cannot be named by the options.
        (
            "choice items expression with items",
            in_main("- choice: items\n  options:\n    items: {}"),
        ),
        (
            "selection items expression with initial",
            in_main("- selection: items\n  options:\n    initial: []"),
        ),
        (
            "selection items expression with quantity initial",
            in_main("- selection: items\n  options:\n    quantity: { max: 9 }\n    initial: {}"),
        ),
        (
            "selection items expression with quantity items",
            in_main("- selection: items\n  options:\n    quantity:\n      items: {}"),
        ),
    ];
    for (name, yaml) in cases {
        assert_both_reject(name, yaml);
    }
}

/// The schema's format versions are the ones the parser reads.
#[test]
fn versions_match_the_parser() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let in_schema: Vec<&str> = schema["properties"]["version"]["enum"]
        .as_array()
        .expect("version has an `enum` list")
        .iter()
        .map(|version| version.as_str().unwrap())
        .collect();
    let in_parser: Vec<String> = diavolo_dialogue::FormatVersion::supported()
        .map(|version| version.to_string())
        .collect();
    assert_eq!(in_schema, in_parser);
}

/// The schema's list of names an arg cannot take is the parser's.
#[test]
fn arg_names_taken_match_the_parser() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let mut in_schema: Vec<&str> = schema["$defs"]["paramName"]["not"]["enum"]
        .as_array()
        .expect("paramName has a `not.enum` list")
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    let mut in_parser: Vec<&str> = diavolo_dialogue::RUNTIME_GLOBALS
        .iter()
        .chain(diavolo_dialogue::JS_RESERVED_WORDS)
        .chain(diavolo_dialogue::JS_BUILTIN_GLOBALS)
        .copied()
        .collect();
    in_schema.sort_unstable();
    in_parser.sort_unstable();
    assert_eq!(in_schema, in_parser);
}

/// The schema's param types are the parser's: its scalar keywords, `map<T>`, `list<T>` and
/// record type names, after `mut ` only for the dialogue's own params.
#[test]
fn param_types_match_the_parser() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let keywords: Vec<&str> = ParamType::SCALARS
        .iter()
        .map(|t| t.scalar_keyword().unwrap())
        .collect();
    let param_type = format!(
        r"((map|list)<)*({}|([A-Za-z_][A-Za-z0-9_]*\.)?[A-Z][A-Za-z0-9_]*)>*",
        keywords.join("|")
    );
    let defs = &schema["$defs"];
    assert_eq!(defs["paramType"]["pattern"], format!("^{param_type}$"));
    assert_eq!(
        defs["paramVar"]["pattern"],
        format!("^(mut )?{param_type}$")
    );
    assert_eq!(
        schema["properties"]["params"]["additionalProperties"]["$ref"],
        "#/$defs/paramVar"
    );
    assert_eq!(
        defs["node"]["oneOf"][1]["properties"]["params"]["additionalProperties"]["$ref"],
        "#/$defs/paramType"
    );
}

#[test]
fn face_tags_match_the_parser() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let in_schema = &schema["$defs"]["messageOptions"]["properties"]["face_tag"]["enum"];
    assert_eq!(in_schema, &serde_json::to_value(FaceTag::ALL).unwrap());
}

/// The schema has one definition per line kind, and each allows the keys the parser allows
/// beside the kind's own: `id` and `if` always, `owner`, `args` and `options` where the kind takes them.
#[test]
fn line_kinds_match_the_parser() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let defs = &schema["$defs"];
    let mut in_schema: Vec<&str> = defs["line"]["oneOf"]
        .as_array()
        .expect("line has a `oneOf` list")
        .iter()
        .map(|line| {
            line["$ref"]
                .as_str()
                .and_then(|r| r.strip_prefix("#/$defs/"))
                .expect("each line kind is a `$ref` to a definition")
        })
        .collect();
    let mut in_parser: Vec<String> = LineKind::ALL
        .iter()
        .map(|kind| format!("{}Line", kind.key()))
        .collect();
    in_schema.sort_unstable();
    in_parser.sort_unstable();
    assert_eq!(in_schema, in_parser);

    for kind in LineKind::ALL {
        let key = kind.key();
        let def = &defs[format!("{key}Line")];
        // Its value is read by the id.
        let required = match kind {
            LineKind::Compute => serde_json::json!(["id", key]),
            _ => serde_json::json!([key]),
        };
        assert_eq!(def["required"], required, "{key}Line");
        assert_eq!(def["additionalProperties"], false, "{key}Line");
        let mut keys: Vec<&str> = def["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{key}Line has properties"))
            .keys()
            .map(String::as_str)
            .collect();
        let mut expected = vec!["id", "if", key];
        if kind.allows_owner() {
            expected.push("owner");
        }
        if kind.allows_options() {
            expected.push("options");
        }
        if kind.allows_args() {
            expected.push("args");
        }
        keys.sort_unstable();
        expected.sort_unstable();
        assert_eq!(keys, expected, "{key}Line");
    }
}

/// Every definition is used, so none is left behind when the format changes.
#[test]
fn every_definition_is_used() {
    for text in [SCHEMA, DECLARATIONS_SCHEMA] {
        let schema: Value = serde_json::from_str(text).unwrap();
        for name in schema["$defs"]
            .as_object()
            .expect("schema has $defs")
            .keys()
        {
            assert!(
                text.contains(&format!("\"#/$defs/{name}\"")),
                "$defs/{name} is not used"
            );
        }
    }
}

/// What both kinds of file have is written the same: each schema stands alone, as an editor
/// may have only one of them.
#[test]
fn definitions_of_both_schemas_are_the_same() {
    let dialogue: Value = serde_json::from_str(SCHEMA).unwrap();
    let declarations: Value = serde_json::from_str(DECLARATIONS_SCHEMA).unwrap();
    for (name, definition) in declarations["$defs"].as_object().unwrap() {
        assert_eq!(definition, &dialogue["$defs"][name], "$defs/{name}");
    }
    for (name, property) in declarations["properties"].as_object().unwrap() {
        let mut property = property.clone();
        let mut other = dialogue["properties"][name].clone();
        for value in [&mut property, &mut other] {
            value.as_object_mut().unwrap().remove("description");
        }
        assert_eq!(property, other, "{name}");
    }
}

#[test]
fn declaration_files_are_accepted_and_rejected_alike() {
    let imports = "imports: { game: ./game.dialogue.d.yml }\n";
    let parse = |yaml: &str| {
        Declarations::load("case.d.yml", |path| {
            Ok::<_, String>(if path == "case.d.yml" { yaml } else { GAME }.to_owned())
        })
    };
    for yaml in [
        "{}".to_owned(),
        GAME.to_owned(),
        format!(
            "$schema: a\nversion: '0.0'\nname: a\n{imports}events: {{ a: {{ result: map<game.Quest> }} }}\nemphases: [danger]"
        ),
    ] {
        parse(&yaml).unwrap_or_else(|e| panic!("parser rejected: {e}\n{yaml}"));
        let errors = errors_of(&DECLARATIONS_VALIDATOR, &yaml);
        assert!(errors.is_empty(), "schema rejected: {errors:?}\n{yaml}");
    }
    for yaml in [
        "nodes: { main: [] }",
        "params: { a: string }",
        "actor: { count: 1 }",
        "events:",
        "imports:",
        "imports: { a: /b.d.yml }",
        "types: { quest: {} }",
        "version: '99.0'",
    ] {
        assert!(parse(yaml).is_err(), "parser accepted\n{yaml}");
        let errors = errors_of(&DECLARATIONS_VALIDATOR, yaml);
        assert!(!errors.is_empty(), "schema accepted\n{yaml}");
    }
}

/// Rules that JSON Schema cannot express: only the parser checks them.
#[test]
fn semantic_rules_are_parser_only() {
    let cases: &[(&str, String)] = &[
        ("owner out of range", in_main("- message: a\n  owner: 1")),
        ("undeclared emphasis", in_main("- message: <em kind=a>b</em>")),
        ("unknown tag", in_main("- message: <b>a</b>")),
        ("unclosed tag", in_main("- choice: [<em>a]")),
        ("tag with a wrong value", in_main("- message: a<pause seconds=0>")),
        (
            "pause outside a message",
            in_main("- choice: [a<pause seconds=1>]"),
        ),
        (
            "set not in mutates",
            "params: { gold: mut integer }\nnodes:\n  main: []\n  a: [{ set: { gold: 1 } }]\n".into(),
        ),
        (
            "call not in mutates",
            "params: { gold: mut integer }\nnodes:\n  main: []\n  a: [{ call: b }]\n  b: { mutates: [gold], lines: [] }\n".into(),
        ),
        (
            "mutates of a param that is not mut",
            "params: { gold: integer }\nnodes:\n  main: []\n  a: { mutates: [gold], lines: [] }\n".into(),
        ),
        ("random number outside compute", in_main("- message: '${Math.random()}'")),
        ("real time outside compute", in_main("- return: realtime.now()")),
        (
            "choice message owner out of range",
            in_main("- choice: [a]\n  options:\n    message:\n      texts: t\n      owner: 1"),
        ),
        (
            "owner with actor count 0",
            format!(
                "actor:\n  count: 0\n{}",
                in_main("- message: a\n  owner: 0")
            ),
        ),
        (
            "system message with owner",
            in_main_2actors("- message: a\n  owner: 0\n  options:\n    kind: system"),
        ),
        (
            "choice default not a key",
            in_main("- choice: [a, b]\n  options:\n    default: c"),
        ),
        (
            "input min_length above max_length",
            in_main("- input: a\n  options:\n    min_length: 2\n    max_length: 1"),
        ),
        ("input pattern syntax", in_main("- input: a\n  options:\n    pattern: (a")),
        (
            "input owner out of range",
            in_main("- input: a\n  owner: 1"),
        ),
        (
            "selection initial not a key",
            in_main("- selection: [a, b]\n  options:\n    initial: [c]"),
        ),
        (
            "selection min above max",
            in_main("- selection: [a, b]\n  options:\n    min: 2\n    max: 1"),
        ),
        (
            "selection min above the items",
            in_main("- selection: [a, b]\n  options:\n    min: 3"),
        ),
        (
            "selection total min above max",
            in_main("- selection: [a]\n  options:\n    quantity:\n      total: { min: 3, max: 2 }"),
        ),
        (
            "selection initial quantity out of range",
            in_main("- selection: [a, b]\n  options:\n    quantity: { max: 9 }\n    initial: { '0': 10 }"),
        ),
        (
            "selection quantity item not a key",
            in_main("- selection: [a]\n  options:\n    quantity:\n      items:\n        b: { max: 2 }"),
        ),
        (
            "selection initial above max",
            in_main("- selection: [a, b]\n  options:\n    initial: ['0', '1']\n    max: 1"),
        ),
        // JSON Schema's `integer` takes 1.0, as JSON does not tell it from 1.
        ("selection min with a decimal point", in_main("- selection: [a]\n  options:\n    min: 1.0")),
        (
            "duplicate line id",
            in_main("- id: a\n  return: x\n- id: a\n  return: y"),
        ),
        ("choice call of an unknown node", in_main("- choice: [a]\n  options:\n    call: nowhere")),
        (
            "choice item call with an unknown arg",
            in_main("- choice: [a]\n  options:\n    items:\n      '0': { call: main, args: { n: 1 } }"),
        ),
        (
            "choice call of items from an expression without an arg",
            format!(
                "{}  open: {{ params: {{ n: integer }}, lines: [] }}\n",
                in_main("- choice: items\n  options:\n    call: open")
            ),
        ),
        ("goto index out of range", in_main("- goto: 1")),
        ("goto quoted index out of range", in_main("- goto: '1'")),
        ("goto unknown id", in_main("- goto: nowhere")),
        ("emit undeclared event", in_main("- emit: nowhere")),
        ("emit of an undeclared import", in_main("- emit: nowhere.a")),
        (
            "call of a node not in the import",
            format!("imports: {{ shop: ./shop.yml }}\n{}", in_main("- call: shop.sell")),
        ),
        (
            "imports itself",
            format!("imports: {{ a: ./case.yml }}\n{}", in_main("- message: a")),
        ),
        ("await with an unknown arg", "events:\n  a: {}\nnodes:\n  main:\n  - await: a\n    args: { n: 1 }\n".into()),
        ("emit missing an arg", "events:\n  a:\n    params: { n: integer }\nnodes:\n  main:\n  - emit: a\n".into()),
        ("event param of an undeclared type", "events:\n  a:\n    params: { q: Quest }\nnodes:\n  main: []\n".into()),
        ("event result of an undeclared type", "events:\n  a:\n    result: list<Quest>\nnodes:\n  main: []\n".into()),
        ("call unknown node", in_main("- call: nowhere")),
        (
            "call with an unknown arg",
            "nodes:\n  main:\n  - call: foo\n    args:\n      n: 1\n  foo: []\n".into(),
        ),
        (
            "call missing an arg",
            "nodes:\n  main:\n  - call: foo\n  foo:\n    params:\n      n: integer\n    lines: []\n".into(),
        ),
        // JSON Schema's `integer` takes 1.0, as JSON does not tell it from 1.
        ("exit with a decimal point", in_main("- exit: 1.0")),
        ("owner with a decimal point", in_main_2actors("- message: a\n  owner: 1.0")),
        (
            "actor count with a decimal point",
            "actor:\n  count: 1.0\nnodes:\n  main: []\n".into(),
        ),
        (
            "font weight with a decimal point",
            in_main("- message: a\n  options:\n    font:\n      weight: 700.0"),
        ),
        (
            "listener with a decimal point",
            in_main("- message: a\n  options:\n    listeners: [0.0]"),
        ),
        ("goto with a decimal point", in_main("- goto: 0.0")),
        (
            "selection max with a decimal point",
            in_main("- selection: [a]\n  options:\n    max: 1.0"),
        ),
        (
            "selection quantity with a decimal point",
            in_main("- selection: [a]\n  options:\n    quantity: { max: 2.0 }"),
        ),
        (
            "selection initial quantity with a decimal point",
            in_main("- selection: [a]\n  options:\n    quantity: { max: 2 }\n    initial: { '0': 1.0 }"),
        ),
        (
            "selection min above max with items of an expression",
            in_main("- selection: items\n  options:\n    min: 2\n    max: 1"),
        ),
        (
            "choice timeout rounding to 2^64",
            in_main("- choice: [a]\n  options:\n    timeout: 18446744073709551615"),
        ),
        (
            "field declared twice",
            "types:\n  Quest:\n    due: integer\n    due?: integer\nnodes:\n  main: []\n".into(),
        ),
        ("goto escaped to no target", in_main("- goto: 'a\\x2Db'")),
        ("call escaped to no node name", in_main("- call: 'a\\x2Db'")),
        (
            "undeclared type",
            "params:\n  a: list<Quest>\nnodes:\n  main: []\n".into(),
        ),
        (
            "recursive type",
            "types:\n  Tree:\n    children: list<Tree>\nnodes:\n  main: []\n".into(),
        ),
        (
            "unbalanced type",
            "params:\n  a: map<list<integer>\nnodes:\n  main: []\n".into(),
        ),
        (
            "goto id in another node",
            "nodes:\n  main:\n  - goto: there\n  other:\n  - id: there\n    return: x\n".into(),
        ),
        // A text with no `${...}` whose escaped value is not a target.
        ("goto escaped template", in_main("- goto: '\\${x}'")),
        ("call escaped template", in_main("- call: '\\${x}'")),
        (
            "goto index too large",
            in_main("- goto: '18446744073709551616'"),
        ),
        // Duplicates: a JSON object, which the schema checks, keeps one of them.
        (
            "duplicate arg",
            "params:\n  a: string\n  a: integer\nnodes:\n  main: []\n".into(),
        ),
        (
            "duplicate node",
            "nodes:\n  main: []\n  a: []\n  a: []\n".into(),
        ),
        (
            "duplicate item key",
            in_main("- choice:\n    a: x\n    a: y"),
        ),
        (
            "duplicate language",
            in_main("- message:\n    en: a\n    en: b"),
        ),
        (
            "duplicate option",
            in_main("- message: a\n  options:\n    speed: 1\n    speed: 2"),
        ),
        (
            "duplicate option before the kind",
            in_main("- options:\n    speed: 1\n    speed: 2\n  message: a"),
        ),
        (
            "duplicate confirm response",
            in_main(
                "- confirm: a\n  options:\n    response:\n      yes: y\n      no: n\n      no: m",
            ),
        ),
        (
            "language under two spellings",
            in_main("- message:\n    en: a\n    EN: b"),
        ),
        (
            "two spellings of a language",
            in_main("- message:\n    he: a\n    iw: b"),
        ),
        (
            "malformed language tag",
            in_main("- message:\n    en-US-US: a"),
        ),
        // Template literal syntax, and a control character from an escape.
        ("text bad escape", in_main("- message: 'a\\x4'")),
        ("text unclosed template", in_main("- message: 'a${b'")),
        ("text unescaped backtick", in_main("- message: 'a`b'")),
        ("text escaped control char", in_main("- message: 'a\\0b'")),
        ("goto unclosed template", in_main("- goto: '${'")),
        ("call unescaped backtick", in_main("- call: 'a`'")),
        // JavaScript syntax.
        ("compute syntax error", in_main("- id: a\n  compute: 'x = = 1'")),
        // JavaScript that does more than give a value.
        ("compute that assigns", in_main("- id: a\n  compute: x = 1")),
        ("if that assigns", in_main("- if: (x -= 1) > 0\n  return: x")),
        ("text that assigns", in_main("- message: '${x++}'")),
        ("return a function body", in_main("- return: '(() => { return 1 })()'")),
        // What a `set` may change depends on the params.
        ("set undeclared", in_main("- set: { gold: 1 }")),
        ("set a global", in_main("- set: { lines: 1 }")),
        (
            "set not mut",
            format!("params: {{ gold: integer }}\n{}", in_main("- set: { gold: 1 }")),
        ),
        (
            "set twice",
            format!("params: {{ gold: mut integer }}\n{}", in_main("- set: { gold: 1, gold: 2 }")),
        ),
        (
            "set overlapping",
            format!(
                "params: {{ bag: mut map<integer> }}\n{}",
                in_main("- set: { bag: '{}', bag.a: 2 }")
            ),
        ),
        ("if syntax error", in_main("- if: 'a &&'\n  return: x")),
        ("if statements", in_main("- if: 'let a = 1; a'\n  return: x")),
        ("return statements", in_main("- return: 'a; b'")),
        ("exit not one expression", in_main("- exit: '1); (2'")),
    ];
    for (name, yaml) in cases {
        assert!(load(yaml).is_err(), "[{name}] parser accepted\n---\n{yaml}");
        let errors = schema_errors(yaml);
        assert!(
            errors.is_empty(),
            "[{name}] schema rejected (expected parser-only):\n  {}",
            errors.join("\n  ")
        );
    }
}

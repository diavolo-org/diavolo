//! Nodes that a choice's items call, over which the choice stays.

use super::*;
use crate::ChoiceItem;
use std::time::Duration;

fn try_start(dialogue: &str, args: &str) -> Runner {
    let ctx = DialogueCtx::builder().args(Some(args)).unwrap().build();
    let dialogue: Dialogue = dialogue.parse().unwrap_or_else(|e| panic!("{e}"));
    let mut runner =
        Runner::new(Engine::default(), dialogue, ctx).unwrap_or_else(|e| panic!("{e}"));
    runner.update_view();
    runner
}

fn start(dialogue: &str) -> Runner {
    try_start(dialogue, "{}")
}

#[track_caller]
fn accept(runner: &mut Runner, action: Action) {
    assert_eq!(runner.dispatch(action).unwrap(), Dispatched::Accepted);
    runner.update_view();
}

#[track_caller]
fn select(runner: &mut Runner, key: &str) {
    accept(runner, Action::Select(key.parse().unwrap()));
}

#[track_caller]
fn reject_cancel(runner: &mut Runner, expected: Rejection) {
    assert!(!runner.can_cancel());
    let dispatched = runner.dispatch(Action::Cancel).unwrap();
    assert_eq!(dispatched, Dispatched::Rejected(expected));
}

/// The keys of the choice shown.
#[track_caller]
fn items(runner: &Runner) -> Vec<&str> {
    let choice = runner.view().as_choice().expect("a choice is shown");
    let keys = choice.items().iter().map(ChoiceItem::key);
    keys.map(ItemKey::as_str).collect()
}

/// The item selected of each layer.
fn layers(runner: &Runner) -> Vec<&str> {
    let selected = runner.layers().iter().map(|layer| layer.selected());
    selected.map(|key| key.unwrap().as_str()).collect()
}

const SHOP: &str = r#"
params:
  gold: mut integer
nodes:
  main:
  - id: menu
    choice: { buy: Buy, talk: Talk, leave: Leave }
    options:
      items:
        buy: { call: goods, enabled: gold > 0 }
        talk: { call: talk }
  - message: Come again! ${lines.menu.visited_count}
  goods:
    mutates: [gold]
    lines:
    - choice: { herb: Herb, ring: Ring }
      options:
        call: sure
        args: { item: self.selected, price: 'self.selected === "herb" ? 10 : 90' }
  sure:
    params: { item: string, price: integer }
    mutates: [gold]
    lines:
    - confirm: Buy ${params.item} for ${params.price}?
    - if: prev.approved
      set: { gold: gold - params.price }
  talk:
  - message: Hi
"#;

fn shop() -> Runner {
    try_start(SHOP, r#"{"gold": 10}"#)
}

/// Shows the whole message at once.
fn skip(runner: &mut Runner) {
    accept(runner, Action::Skip);
}

#[test]
fn choices_stay_under_what_they_open() {
    let mut runner = shop();
    assert!(runner.layers().is_empty());
    reject_cancel(&mut runner, Rejection::NothingToCancel);

    select(&mut runner, "buy");
    assert_eq!(items(&runner), ["herb", "ring"]);
    assert_eq!(layers(&runner), ["buy"]);

    select(&mut runner, "herb");
    skip(&mut runner);
    assert_eq!(runner.view().message(), Some("Buy herb for 10?"));
    assert_eq!(layers(&runner), ["buy", "herb"]);
    let shown: Vec<_> = runner.layers()[0]
        .items()
        .iter()
        .map(|item| item.text())
        .collect();
    assert_eq!(shown, ["Buy", "Talk", "Leave"]);
}

#[test]
fn cancel_goes_back_one_choice_at_a_time() {
    let mut runner = shop();
    select(&mut runner, "buy");
    select(&mut runner, "ring");
    // Also while the message is typing.
    assert!(runner.view().is_typing());
    assert!(runner.can_cancel());

    accept(&mut runner, Action::Cancel);
    assert_eq!(items(&runner), ["herb", "ring"]);
    assert!(runner.view().has_available_choice());
    assert_eq!(layers(&runner), ["buy"]);

    accept(&mut runner, Action::Cancel);
    assert_eq!(items(&runner), ["buy", "talk", "leave"]);
    reject_cancel(&mut runner, Rejection::NothingToCancel);

    // An item that calls nothing closes the choice and goes on.
    select(&mut runner, "leave");
    skip(&mut runner);
    assert_eq!(runner.view().message(), Some("Come again! 2"));
    reject_cancel(&mut runner, Rejection::NothingToCancel);
    accept(&mut runner, Action::Advance);
    reject_cancel(&mut runner, Rejection::Terminated(0));
}

#[test]
fn a_node_that_ends_goes_back_and_what_it_did_stays() {
    let mut runner = shop();
    select(&mut runner, "buy");
    select(&mut runner, "herb");
    skip(&mut runner);
    accept(&mut runner, Action::Confirm(true));
    assert_eq!(items(&runner), ["herb", "ring"]);
    assert_eq!(layers(&runner), ["buy"]);
    assert_eq!(runner.args_json(), r#"{"gold":0}"#);

    // The items are evaluated again: there is no gold left to buy with.
    accept(&mut runner, Action::Cancel);
    let menu = runner.view().as_choice().unwrap();
    assert!(!menu.item(&"buy".parse().unwrap()).unwrap().is_enabled());
    assert_eq!(runner.args_json(), r#"{"gold":0}"#);
}

#[test]
fn return_goes_back_and_cancel_ends_every_node_called() {
    let mut runner = start(
        r#"
nodes:
  main:
  - choice: { a: A, b: B }
    options:
      items:
        a: { call: returns }
        b: { call: outer }
  returns:
  - return: 1
  - message: never
  outer:
  - call: inner
  - message: never
  inner:
  - message: deep
"#,
    );
    // It ends at once, so the choice is there again.
    select(&mut runner, "a");
    assert_eq!(items(&runner), ["a", "b"]);
    assert!(runner.layers().is_empty());

    select(&mut runner, "b");
    assert_eq!(layers(&runner), ["b"]);
    accept(&mut runner, Action::Cancel);
    assert_eq!(items(&runner), ["a", "b"]);
}

#[test]
fn a_choice_whose_if_no_longer_holds_is_passed() {
    let mut runner = try_start(
        r#"
params: { open: mut boolean }
nodes:
  main:
  - if: open
    choice: [Close]
    options: { call: close }
  - exit: 7
  close:
    mutates: [open]
    lines:
    - set: { open: 'false' }
"#,
        r#"{"open": true}"#,
    );
    select(&mut runner, "0");
    assert_eq!(runner.exit_code(), Some(7));
}

/// As a `call` line by a template, it is checked once its target is known.
#[test]
fn an_item_may_call_only_what_changes_no_more_than_its_node() {
    let mut runner = try_start(
        r#"
params: { gold: mut integer }
nodes:
  main:
  - call: menu
  menu:
  - choice: { look: Look, pay: Pay }
    options: { call: '${self.selected}' }
  look:
  - message: ${gold}
  pay:
    mutates: [gold]
    lines:
    - set: { gold: 0 }
"#,
        r#"{"gold": 5}"#,
    );
    select(&mut runner, "look");
    assert_eq!(layers(&runner), ["look"]);
    accept(&mut runner, Action::Cancel);
    let error = (runner.dispatch(Action::Select("pay".parse().unwrap()))).unwrap_err();
    let expected = "node 'menu' calls 'pay', which may change 'gold', without saying so";
    assert!(error.to_string().contains(expected), "{error}");
}

#[test]
fn the_message_of_a_choice_is_typed_only_once() {
    let mut runner = start(
        r#"
nodes:
  main:
  - choice: [Talk]
    options:
      message: { texts: What is it? }
      call: talk
  talk:
  - message: Hi
"#,
    );
    assert!(runner.view().is_typing());
    skip(&mut runner);
    select(&mut runner, "0");
    accept(&mut runner, Action::Cancel);
    assert_eq!(runner.view().message(), Some("What is it?"));
    assert!(runner.view().has_available_choice());

    select(&mut runner, "0");
    skip(&mut runner);
    accept(&mut runner, Action::Advance);
    assert!(runner.view().has_available_choice());
}

#[test]
fn items_from_an_expression_may_call_nothing() {
    let dialogue = |later: &str| {
        format!(
            r#"
nodes:
  main:
  - choice: '[{{ key: "a", text: "A" }}, {{ key: "later", text: "Later", call: {later} }}]'
    options:
      call: '${{self.selected === "a" ? "open" : "nowhere"}}'
  - exit: 3
  open:
  - message: '${{lines[0].id}}'
"#
        )
    };
    let mut runner = start(&dialogue("false"));
    select(&mut runner, "a");
    assert_eq!(layers(&runner), ["a"]);
    accept(&mut runner, Action::Cancel);
    select(&mut runner, "later");
    assert_eq!(runner.exit_code(), Some(3));

    let mut runner = start(&dialogue("true"));
    let error = runner
        .dispatch(Action::Select("later".parse().unwrap()))
        .unwrap_err();
    assert_eq!(error.to_string(), "call target 'nowhere' is not a node");

    let wrong: Dialogue = dialogue("1").parse().unwrap();
    let error = Runner::new(Engine::default(), wrong, DialogueCtx::default())
        .err()
        .unwrap();
    assert!(
        error.to_string().contains("call must be a boolean"),
        "{error}"
    );
}

#[test]
fn an_item_may_call_nothing_or_another_node() {
    let dialogue = r#"
nodes:
  main:
  - choice: { a: A, b: B, c: C }
    options:
      call: open
      args: { n: self.entered_count }
      items:
        b: { call: other }
        c: { call: false }
  - exit: 3
  open:
    params: { n: integer }
    lines:
    - message: 'open ${params.n}'
  other:
  - message: other
"#;
    let mut runner = start(dialogue);
    for (key, message) in [("a", "open 1"), ("b", "other"), ("a", "open 3")] {
        select(&mut runner, key);
        skip(&mut runner);
        assert_eq!(runner.view().message(), Some(message));
        accept(&mut runner, Action::Cancel);
    }
    select(&mut runner, "c");
    assert_eq!(runner.exit_code(), Some(3));
}

#[test]
fn an_awaited_event_is_not_cancelled_but_a_wait_is() {
    let mut runner = start(
        r#"
events: { battle: {} }
nodes:
  main:
  - choice: [Fight]
    options: { call: fight }
  fight:
  - await: battle
  - wait: 1
  - exit: 5
"#,
    );
    select(&mut runner, "0");
    reject_cancel(&mut runner, Rejection::Awaiting);
    let id = match runner.take_outputs().as_slice() {
        [Output::Event(event)] => event.id,
        other => panic!("{other:?}"),
    };
    accept(&mut runner, Action::Complete { id, result: None });
    assert!(runner.view().is_wait());

    accept(&mut runner, Action::Cancel);
    // The wait does not go on behind the choice.
    runner.advance_time(Duration::from_secs(5)).unwrap();
    assert_eq!(items(&runner), ["0"]);
    assert_eq!(runner.exit_code(), None);
}

#[test]
fn a_menu_may_open_itself() {
    let mut runner = start(
        r#"
nodes:
  main:
  - call: menu
  - exit: 2
  menu:
  - id: menu
    choice: { deeper: Deeper, leave: Leave }
    options:
      items:
        deeper: { call: menu }
"#,
    );
    let action = Action::Select("deeper".parse().unwrap());
    assert!(runner.dispatch(action).unwrap().is_accepted());
    // What is shown looks the same, but over another choice.
    assert!(runner.update_view().is_some());
    select(&mut runner, "deeper");
    assert_eq!(layers(&runner), ["deeper", "deeper"]);

    accept(&mut runner, Action::Cancel);
    assert_eq!(layers(&runner), ["deeper"]);
    // The innermost node reaches its end, and so goes back to the choice below.
    select(&mut runner, "leave");
    assert_eq!(items(&runner), ["deeper", "leave"]);
    assert!(runner.layers().is_empty());
    select(&mut runner, "leave");
    assert_eq!(runner.exit_code(), Some(2));
}

#[test]
fn a_choice_of_an_imported_file_calls_nodes_of_that_file() {
    let dialogue =
        Dialogue::load("main.yml", |path| {
            Ok::<_, String>(match path {
            "main.yml" => "imports: { shop: ./shop.yml }\nnodes:\n  main:\n  - choice: [Shop]\n    \
                           options: { call: shop.menu }\n",
            _ => "nodes:\n  main: []\n  menu:\n  - choice: [Buy]\n    options: { call: buy }\n  \
                  buy:\n  - choice: { herb: Herb }\n",
        }
        .to_owned())
        })
        .unwrap();
    let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
    runner.update_view();
    select(&mut runner, "0");
    select(&mut runner, "0");
    assert_eq!(items(&runner), ["herb"]);
    accept(&mut runner, Action::Cancel);
    accept(&mut runner, Action::Cancel);
    assert_eq!(runner.view().as_choice().unwrap().items()[0].text(), "Shop");
}

#[test]
fn fast_forward_goes_on_across_layers() {
    let mut runner = shop();
    accept(&mut runner, Action::ToggleFastForward);
    select(&mut runner, "talk");
    runner.advance_time(Duration::from_millis(100)).unwrap();
    accept(&mut runner, Action::Cancel);
    assert_eq!(items(&runner), ["buy", "talk", "leave"]);
    accept(&mut runner, Action::ToggleFastForward);
    select(&mut runner, "talk");
    assert!(runner.view().is_typing());
}

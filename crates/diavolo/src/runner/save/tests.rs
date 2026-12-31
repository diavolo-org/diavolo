use super::*;
use crate::{Action, Dispatched, Output, View};

use serde_json::{Value, json};
use std::time::Duration;

/// Stops at every type of line that waits, with what a save has to keep.
const TOUR: &str = r#"
types: { Player: { name: string, hp: integer } }
params: { gold: mut integer, player: mut Player, rates: list<number> }
events:
  sound: { params: { name: string } }
  battle: { params: { player: Player }, result: string }
nodes:
  main:
  - set: { gold: gold + 1, player.hp: player.hp - 1 }
  - id: kept
    compute: >-
      ((list) => ({ list, again: list, at: Temporal.Now.instant(),
      day: Temporal.PlainDate.from("2020-01-02"), zoned: Temporal.Now.zonedDateTimeISO("UTC"),
      length: new Temporal.Duration(1, 2) }))([1n, NaN, -0, Infinity, undefined, null, "\ud800"])
  - emit: sound
    args: { name: '"bell"' }
  - call: helper
  - message: '<em>Hi</em> ${player.name}<pause seconds=0.5>, <ruby reading=y>x</ruby>'
  - id: sure
    confirm: { en: Sure?, ja: Hontou? }
    options: { response: { "yes": Y, "no": N } }
  - id: menu
    choice: { talk: Talk, leave: Leave, closed: Closed }
    options:
      message: { texts: Pick one. }
      items: { talk: { call: talk, args: { to: player } }, closed: { enabled: gold > 100 } }
  - choice: { quick: Quick, slow: Slow }
    options: { timeout: 3, default: slow }
  - id: cart
    selection: { potion: Potion, ether: Ether }
    options: { min: 1, message: { texts: Buy? }, quantity: { max: 5 }, initial: { potion: 2 } }
  - id: name
    input: Name?
    options: { initial: Bob, hint: { en: h, ja: j }, suggestions: [Al, Cy], valid: 'self.value !== "Al"' }
  - wait: 2
  - id: fight
    await: battle
    args: { player: player }
  - id: roll
    compute: Math.random()
  - message: >-
      ${lines.kept.value.list[0] + 1n} ${lines.kept.value.list.slice(1).map((v) => Object.is(v, -0) ? "-0" : String(v)).join()}
      ${lines.kept.value.list === lines.kept.value.again} ${lines.kept.value.at} ${lines.kept.value.day}
      ${lines.kept.value.zoned} ${lines.kept.value.length} ${lines.sure.approved} ${lines.menu.selected}
      ${JSON.stringify(lines.cart.quantities)} ${lines.name.value} ${lines.fight.result} ${gold} ${player.hp}
      ${lines.roll.value} ${Date.now()}
  - exit: 3
  helper:
  - emit: sound
    args: { name: '"step"' }
  - return: '[1, "a"]'
  talk:
    params: { to: Player }
    lines:
    - message: 'Hello ${params.to.name}, ${self.visited_count}'
    - await: battle
      args: { player: params.to }
"#;

const TOUR_ARGS: &str = r#"{"gold": 1, "player": {"name": "Ann", "hp": 9}, "rates": [0.1, 2]}"#;

fn parse(dialogue: &str) -> Dialogue {
    dialogue.parse().unwrap_or_else(|e| panic!("{e}"))
}

fn with_args(args: &str) -> DialogueCtx {
    DialogueCtx::builder().args(Some(args)).unwrap().build()
}

fn start(dialogue: &str) -> Runner {
    start_with(dialogue, "{}")
}

fn start_with(dialogue: &str, args: &str) -> Runner {
    Runner::new(Engine::default(), parse(dialogue), with_args(args))
        .unwrap_or_else(|e| panic!("{e}"))
}

/// What `runner` is saved as, once a file has it.
fn saved(runner: &mut Runner) -> SavedDialogue {
    runner.take_outputs();
    let saved = runner.save().unwrap();
    let text = serde_json::to_string(&saved).unwrap();
    let read = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert_eq!(read, saved);
    read
}

fn resume(dialogue: &str, saved: &SavedDialogue) -> Result<Runner, ResumeError> {
    let ctx = DialogueCtx::default();
    Runner::resume(Engine::default(), parse(dialogue), ctx, saved)
}

#[track_caller]
fn accept(runner: &mut Runner, action: Action) {
    assert_eq!(runner.dispatch(action), Ok(Dispatched::Accepted));
}

/// The text of the message shown, with the view updated.
#[track_caller]
fn text(runner: &mut Runner) -> String {
    runner.update_view();
    let message = runner.view().as_message().expect("a message is shown");
    message.text().to_owned()
}

/// Shows the next message, past the current one.
#[track_caller]
fn next(runner: &mut Runner) -> String {
    accept(runner, Action::Skip);
    accept(runner, Action::Advance);
    text(runner)
}

/// The dialogue goes on exactly as if it had not been saved, whenever it is. Its random numbers
/// also tell that nothing of it is evaluated again.
#[test]
fn a_resumed_dialogue_goes_on_as_it_would_have() {
    let ctx = || {
        DialogueCtx::builder()
            .args(Some(TOUR_ARGS))
            .unwrap()
            .seed(Some(7))
            .build()
    };
    let mut original = Runner::new(Engine::default(), parse(TOUR), ctx()).unwrap();
    let mut resumed = resume(TOUR, &{
        // At the same date, as each runner reads the clock when it starts.
        original.take_outputs();
        saved(&mut original)
    })
    .unwrap();

    let key = |key: &str| key.parse::<ItemKey>().unwrap();
    let complete_last = |runner: &mut Runner| {
        let id = runner.pending_events().last().unwrap().id;
        accept(
            runner,
            Action::Complete {
                id,
                result: Some("win".into()),
            },
        );
    };
    let act = |action: fn() -> Action| move |runner: &mut Runner| accept(runner, action());
    let tick = |millis| {
        move |runner: &mut Runner| {
            runner.advance_time(Duration::from_millis(millis)).unwrap();
        }
    };
    let select = |name| move |runner: &mut Runner| accept(runner, Action::Select(key(name)));

    type Step<'a> = Box<dyn Fn(&mut Runner) + 'a>;
    let steps: Vec<Step> = vec![
        Box::new(tick(300)),
        // Saved once it is released, as a save does not say that it is held.
        Box::new(|runner| {
            accept(runner, Action::ToggleFastForward);
            tick(100)(runner);
            accept(runner, Action::ToggleFastForward);
        }),
        Box::new(tick(9000)),
        Box::new(act(|| Action::Advance)),
        Box::new(act(|| Action::Skip)),
        Box::new(act(|| Action::Confirm(true))),
        Box::new(act(|| Action::Skip)),
        Box::new(select("talk")),
        Box::new(act(|| Action::Skip)),
        Box::new(act(|| Action::Cancel)),
        Box::new(select("talk")),
        Box::new(act(|| Action::Skip)),
        Box::new(act(|| Action::Advance)),
        Box::new(complete_last),
        Box::new(select("leave")),
        Box::new(tick(2000)),
        Box::new(tick(1500)),
        Box::new(act(|| Action::Advance)),
        Box::new(act(|| Action::Skip)),
        Box::new(|runner| accept(runner, Action::SetQuantity(key("ether"), 4))),
        Box::new(act(|| Action::Commit)),
        Box::new(act(|| Action::Skip)),
        Box::new(act(|| Action::Submit("Al".into()))),
        Box::new(act(|| Action::Submit("Di".into()))),
        Box::new(tick(500)),
        Box::new(tick(1600)),
        Box::new(complete_last),
        Box::new(act(|| Action::Skip)),
        Box::new(act(|| Action::Advance)),
    ];
    let state = |runner: &mut Runner| {
        runner.update_view();
        let (view, layers) = (runner.view().clone(), runner.layers().to_vec());
        (view, layers, runner.args_json(), runner.pending_events())
    };
    for (index, step) in steps.iter().enumerate() {
        step(&mut original);
        step(&mut resumed);
        assert_eq!(resumed.take_outputs(), original.take_outputs(), "{index}");
        resumed = resume(TOUR, &saved(&mut resumed)).unwrap_or_else(|e| panic!("{index}: {e}"));
        assert_eq!(state(&mut resumed), state(&mut original), "step {index}");
    }
    assert_eq!(resumed.exit_code(), Some(3));
}

/// A host may keep a save on another thread, to write it.
#[test]
fn a_saved_dialogue_can_be_sent_to_another_thread() {
    fn assert_send<T: Send + Sync + 'static>() {}
    assert_send::<SavedDialogue>();
}

#[test]
fn outputs_must_be_taken_before_saving() {
    let mut runner = start_with(
        "params: { gold: mut integer }\nnodes:\n  main:\n  - set: { gold: 2 }\n  - message: a\n",
        r#"{"gold": 1}"#,
    );
    assert_eq!(runner.save().unwrap_err(), SaveError::OutputsNotTaken);
    runner.take_outputs();
    assert!(runner.save().is_ok());

    let mut runner = start("events: { fx: {} }\nnodes:\n  main:\n  - emit: fx\n  - message: a\n");
    assert_eq!(runner.save().unwrap_err(), SaveError::OutputsNotTaken);
    runner.take_outputs();
    assert!(runner.save().is_ok());
}

#[test]
fn a_failed_dialogue_cannot_be_saved() {
    let mut runner = start("nodes:\n  main:\n  - message: a\n  - message: '${nowhere}'\n");
    accept(&mut runner, Action::Skip);
    assert!(runner.dispatch(Action::Advance).is_err());
    assert_eq!(runner.save().unwrap_err(), SaveError::Failed);
}

/// Saving does not change how the dialogue goes on, nor that fast forward is held.
#[test]
fn saving_in_fast_forward_keeps_what_it_has_typed() {
    let dialogue = "nodes:\n  main:\n  - message: 0123456789012345678901234567890123456789\n";
    let typed = |runner: &mut Runner| {
        runner.update_view();
        runner.view().as_message().unwrap().visible_str().len()
    };
    let mut runner = start(dialogue);
    accept(&mut runner, Action::ToggleFastForward);
    runner.advance_time(Duration::from_millis(500)).unwrap();
    let before = typed(&mut runner);
    assert!((1..40).contains(&before));

    let mut resumed = resume(dialogue, &saved(&mut runner)).unwrap();
    assert_eq!(typed(&mut runner), before);
    assert_eq!(typed(&mut resumed), before);

    // It is still held in the one saved, and released in the one resumed.
    let step = Duration::from_millis(100);
    runner.advance_time(step).unwrap();
    resumed.advance_time(step).unwrap();
    assert!(typed(&mut runner) > typed(&mut resumed));
}

const EVENTS: &str = r#"
events: { sound: { params: { name: string } }, battle: { result: string } }
nodes:
  main:
  - call: play
  - id: bell
    emit: sound
    args: { name: '"bell"' }
  - await: battle
  - message: '${prev.result} ${lines.bell.completed}'
  play:
  - emit: sound
    args: { name: '"step"' }
"#;

#[test]
fn events_not_completed_are_given_again_and_can_be_completed() {
    let mut runner = start(EVENTS);
    let sent: Vec<SentEvent> = (runner.take_outputs().into_iter())
        .map(|output| match output {
            Output::Event(event) => event,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(runner.pending_events(), sent);

    // Twice, as nothing may be lost by the first.
    let mut resumed = resume(EVENTS, &saved(&mut runner)).unwrap();
    let mut resumed = resume(EVENTS, &saved(&mut resumed)).unwrap();
    assert_eq!(resumed.take_outputs(), []);
    assert_eq!(resumed.pending_events(), sent);

    for event in &sent {
        let result = event.result.as_ref().map(|_| "win".into());
        accept(
            &mut resumed,
            Action::Complete {
                id: event.id,
                result,
            },
        );
    }
    assert_eq!(resumed.pending_events(), []);
    assert_eq!(text(&mut resumed), "win true");
}

/// What a dialogue no longer has is not there to be completed.
#[test]
fn an_event_that_is_gone_is_dropped() {
    let mut runner = start(EVENTS);
    let saved = saved(&mut runner);
    let changed = EVENTS.replace("events: {", "events: { step: {},").replace(
        "  play:\n  - emit: sound\n    args: { name: '\"step\"' }\n",
        "  play:\n  - emit: step\n",
    );
    // `sound` is still declared, so the event can still be completed.
    assert_eq!(resume(&changed, &saved).unwrap().pending_events().len(), 3);

    let renamed = changed.replace("sound", "noise");
    let error = resume(&renamed, &saved).map(|_| ()).unwrap_err();
    assert!(matches!(error, ResumeError::Changed { .. }), "{error}");
}

const SHOP: &str = r#"
params: { gold: integer }
nodes:
  main:
  - call: shop
  - id: first
    message: 'first'
  - id: second
    message: 'second ${gold}'
  - call: shop
  - id: third
    message: 'third ${lines.first.visited_count}'
  shop:
  - id: enter
    compute: self.visited_count
"#;

#[test]
fn a_dialogue_may_change_where_it_was_not_running() {
    let dialogue = r#"
nodes:
  main:
  - call: shop
  - id: menu
    message: Before
  - call: shop
  - message: After
  shop:
  - id: count
    compute: self.visited_count
  - id: say
    message: 'shop ${lines.count.value} ${self.visited_count}'
"#;
    let mut runner = start(dialogue);
    assert_eq!(text(&mut runner), "shop 0 0");
    assert_eq!(next(&mut runner), "Before");
    let saved = saved(&mut runner);

    let changed = dialogue
        .replace("Before", "Changed")
        .replace("  shop:\n", "  shop:\n  - wait: 0.5\n")
        .replace("'shop ", "'new shop ");
    let mut resumed = resume(&changed, &saved).unwrap();
    // As it was shown, until the line is visited again.
    assert_eq!(text(&mut resumed), "Before");
    accept(&mut resumed, Action::Skip);
    accept(&mut resumed, Action::Advance);
    resumed.advance_time(Duration::from_secs(1)).unwrap();
    assert_eq!(text(&mut resumed), "new shop 1 1");

    // A node that is gone, and one that is new.
    let without = dialogue
        .replace("call: shop", "call: bank")
        .replace("  shop:", "  bank:");
    let mut resumed = resume(&without, &saved).unwrap();
    assert_eq!(next(&mut resumed), "shop 0 0");
}

#[test]
fn a_node_that_was_running_must_have_the_same_lines() {
    let dialogue = r#"
nodes:
  main:
  - id: open
    call: shop
    args: { size: 2 }
  shop:
    params: { size: integer }
    lines:
    - message: a
    - id: b
      message: b
"#;
    let mut runner = start(dialogue);
    let saved = saved(&mut runner);
    assert!(resume(dialogue, &saved).is_ok());

    for (from, to, node) in [
        ("    - message: a\n", "", "shop"),
        ("    - message: a\n", "    - wait: 1\n", "shop"),
        ("    - id: b\n", "    - id: c\n", "shop"),
        ("integer", "string", "shop"),
        ("size: ", "width: ", "shop"),
        ("  - id: open\n    call", "  - call", "main"),
    ] {
        let mut changed = dialogue.replace(from, to);
        if to == "string" {
            changed = changed.replace("{ size: 2 }", "{ size: '\"2\"' }");
        }
        match resume(&changed, &saved).map(|_| ()).unwrap_err() {
            ResumeError::Changed {
                node: changed,
                file,
            } => {
                assert_eq!((changed.as_str(), file), (node, None), "{from:?} -> {to:?}");
            }
            error => panic!("{from:?} -> {to:?}: {error}"),
        }
    }
}

#[test]
fn the_host_may_give_args_when_it_resumes() {
    let args = r#"{"gold": 5}"#;
    let mut runner = start_with(SHOP, args);
    let saved = saved(&mut runner);
    assert_eq!(saved.args_json().unwrap(), r#"{"gold":5}"#);
    let resume_with = |dialogue: &str, args| {
        Runner::resume(Engine::default(), parse(dialogue), with_args(args), &saved)
    };

    assert_eq!(next(&mut resume_with(SHOP, "{}").unwrap()), "second 5");
    let mut given = resume_with(SHOP, r#"{"gold": 70}"#).unwrap();
    assert_eq!(next(&mut given), "second 70");
    // The host knows what it gave.
    assert_eq!(given.take_outputs(), []);

    // A param that is new has no saved value, and one that is gone needs none.
    let added = SHOP.replace("{ gold: integer }", "{ gold: integer, fame: integer }");
    assert!(matches!(
        resume_with(&added, "{}"),
        Err(ResumeError::Start(StartError::Args(_)))
    ));
    assert!(resume_with(&added, r#"{"fame": 1}"#).is_ok());
    let removed = (SHOP.replace("params: { gold: integer }\n", "")).replace("${gold}", "-");
    assert!(resume_with(&removed, "{}").is_ok());
    assert!(resume_with(SHOP, r#"{"gold": "x"}"#).is_err());
}

#[test]
fn random_numbers_go_on_unless_a_seed_is_given() {
    let dialogue = "nodes:\n  main:\n  - message: a\n  - id: roll\n    compute: Math.random()\n  \
                    - message: ${lines.roll.value}\n";
    let mut runner = start(dialogue);
    let saved = saved(&mut runner);
    let seed = runner.seed();
    let expected = next(&mut runner);

    let mut resumed = resume(dialogue, &saved).unwrap();
    assert_eq!(resumed.seed(), seed);
    assert_eq!(next(&mut resumed), expected);

    let ctx = DialogueCtx::builder().seed(Some(seed ^ 1)).build();
    let mut other = Runner::resume(Engine::default(), parse(dialogue), ctx, &saved).unwrap();
    assert_eq!(other.seed(), seed ^ 1);
    assert_ne!(next(&mut other), expected);
}

/// Nodes are told by the paths of their files, whichever the dialogue imports first.
#[test]
fn a_dialogue_goes_on_in_an_imported_file() {
    let main = "imports: { shop: shop.yaml }\nnodes:\n  main:\n  - call: shop.open\n";
    let more = "imports: { bank: bank.yaml, shop: shop.yaml }\nnodes:\n  main:\n  \
                - call: shop.open\n  other:\n  - call: bank.open\n";
    let load = |main: &str| {
        Dialogue::load("main.yaml", |path| {
            Ok::<_, std::io::Error>(match path {
                "main.yaml" => main.to_owned(),
                "bank.yaml" => "nodes:\n  main: []\n  open:\n  - message: bank\n".to_owned(),
                _ => "nodes:\n  main: []\n  open:\n  - message: a\n  - call: next\n  next:\n  - message: b\n"
                    .to_owned(),
            })
        })
        .unwrap_or_else(|e| panic!("{e}"))
    };
    let ctx = DialogueCtx::default;
    let mut runner = Runner::new(Engine::default(), load(main), ctx()).unwrap();
    let saved = saved(&mut runner);

    let mut resumed = Runner::resume(Engine::default(), load(more), ctx(), &saved).unwrap();
    assert_eq!(text(&mut resumed), "a");
    assert_eq!(next(&mut resumed), "b");
}

#[test]
fn an_ended_dialogue_can_be_resumed() {
    let mut runner = start("nodes:\n  main:\n  - exit: 4\n");
    let saved = saved(&mut runner);
    let mut resumed = resume("nodes:\n  main:\n  - message: a\n", &saved).unwrap();
    resumed.update_view();
    assert_eq!(resumed.view(), &View::Terminated(4));
}

#[test]
fn another_format_is_refused() {
    let mut runner = start("nodes:\n  main:\n  - message: a\n");
    let mut value = serde_json::to_value(saved(&mut runner)).unwrap();
    assert_eq!(value["format"], json!(1));
    // Whatever else is in it.
    value["format"] = json!(2);
    value["state"] = json!("something new");
    let error = serde_json::from_value::<SavedDialogue>(value).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the dialogue was saved in format 2, but this diavolo reads format 1"
    );
}

/// No save, however it was made, may make the runner panic, now or later: each of these breaks
/// something that it takes for granted.
#[test]
fn a_broken_save_is_refused() {
    let mut runner = start_with(TOUR, TOUR_ARGS);
    let at_message = serde_json::to_value(saved(&mut runner)).unwrap();
    accept(&mut runner, Action::Skip);
    accept(&mut runner, Action::Advance);
    accept(&mut runner, Action::Skip);
    accept(&mut runner, Action::Confirm(false));
    let at_choice = serde_json::to_value(saved(&mut runner)).unwrap();
    accept(&mut runner, Action::Skip);
    accept(&mut runner, Action::Select("talk".parse().unwrap()));
    let in_node = serde_json::to_value(saved(&mut runner)).unwrap();
    for value in [&at_message, &at_choice, &in_node] {
        let read = serde_json::from_value(value.clone()).unwrap();
        assert!(resume(TOUR, &read).is_ok());
    }

    let late = json!({"secs": 1u64 << 40, "nanos": 0});
    // The visits by `main`: to the `set`, `compute`, `emit`, `call` and `message`, then more.
    let visit = |index: usize, rest: &str| format!("/calls/0/visits/{index}/latest/{rest}");
    let object = |rest: &str| visit(1, &format!("compute/value/{rest}"));
    let cases: Vec<(&Value, String, Value)> = vec![
        (&at_message, "/now".into(), late.clone()),
        (
            &at_message,
            "/started_at/from_epoch/secs".into(),
            json!(u64::MAX),
        ),
        (&at_message, "/exit_code".into(), json!(0)),
        (&at_message, "/calls".into(), json!([])),
        (&at_message, "/calls/0/node".into(), json!(9)),
        (&at_message, "/calls/0/node".into(), json!(0)),
        (&at_message, "/calls/0/line".into(), json!(99)),
        (&at_message, "/calls/0/line".into(), json!(0)),
        (&at_message, "/calls/0/line".into(), json!(5)),
        (&at_message, "/calls/0/visits/4/count".into(), json!(0)),
        (&at_message, "/calls/0/visits/4/count".into(), json!(2)),
        (&at_message, "/calls/0/visits/4/line".into(), json!(6)),
        (&at_message, "/calls/0/visits/4/line".into(), json!(99)),
        (
            &at_message,
            "/nodes/1/lines/4/visits".into(),
            json!(1u64 << 40),
        ),
        (
            &at_message,
            "/nodes/0".into(),
            at_message["state"]["nodes"][1].clone(),
        ),
        (&at_message, visit(4, "message/shown_at"), late),
        (
            &at_message,
            visit(4, "message/texts/universal/spans/0/end"),
            json!(999),
        ),
        (
            &at_message,
            visit(4, "message/texts/universal/pauses/0/after_chars"),
            json!(999),
        ),
        (&at_message, object("root"), json!({"object": 99})),
        (
            &at_message,
            object("objects/0/list/0"),
            json!({"object": 0}),
        ),
        (
            &at_message,
            object("objects/0/list/0"),
            json!({"bigint": "1x"}),
        ),
        (
            &at_message,
            object("objects/1/temporal/instant"),
            json!("9".repeat(99)),
        ),
        (&at_message, "/args/0/1/root".into(), json!("undefined")),
        (&at_message, "/events/0/id".into(), json!(1)),
        (&at_message, "/events/0/id".into(), json!(99)),
        (&at_message, "/events/0/sender/line".into(), json!(4)),
        (&at_choice, visit(6, "choice/items"), json!([])),
        (&at_choice, visit(6, "choice/items/1/key"), json!("talk")),
        (
            &at_choice,
            visit(6, "choice/selected"),
            json!({"key": "talk", "at": {"secs": 0, "nanos": 0}}),
        ),
        (&in_node, visit(6, "choice/selected"), json!(null)),
        (&in_node, "/calls/0/line".into(), json!(5)),
    ];
    for (value, path, broken) in cases {
        let mut value = value.clone();
        let place = (value.pointer_mut(&format!("/state{path}")))
            .unwrap_or_else(|| panic!("there is no {path}"));
        *place = broken.clone();
        // Reading it may find it already.
        if let Ok(read) = serde_json::from_value::<SavedDialogue>(value) {
            match resume(TOUR, &read).map(|_| ()) {
                Err(ResumeError::Broken(_)) => {}
                other => panic!("{path} = {broken}: {other:?}"),
            }
        }
    }
}

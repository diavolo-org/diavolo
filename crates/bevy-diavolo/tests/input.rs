//! Integration tests of the feature `input`. Key presses are simulated by changing
//! `ButtonInput<KeyCode>` directly.
#![cfg(feature = "input")]

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_diavolo::prelude::*;
use bevy_diavolo::{DiavoloSystems, FastForwardMode};
use std::time::Duration;

const MESSAGE: &str = r#"
nodes:
  main:
  - message: The quick brown fox jumps over the lazy dog, again and again and again.
  - exit: 3
"#;

const CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

const CONFIRM: &str = r#"
nodes:
  main:
  - confirm: OK?
  - if: prev.approved
    exit: 1
  - exit: 2
"#;

const SHOP: &str = r#"
nodes:
  main:
  - selection:
      potion: Potion
      ether: Ether
    options:
      quantity:
        max: 9
  - exit: '(prev.quantities.potion ?? 0) * 10 + (prev.quantities.ether ?? 0)'
"#;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        DiavoloPlugin::default(),
        DiavoloInputPlugin::default(),
    ))
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<Sent>()
    .add_systems(Update, record.after(DiavoloSystems::Update))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.update();
    app
}

fn play(app: &mut App, source: &str) {
    app.world_mut()
        .write_message(DialogueCommand::Play(RawDialogueData::new(source)));
    app.update();
}

fn keys(app: &mut App) -> Mut<'_, ButtonInput<KeyCode>> {
    app.world_mut().resource_mut::<ButtonInput<KeyCode>>()
}

/// The commands the plugin sent, and the exit codes of the dialogues that ended.
#[derive(Resource, Default)]
struct Sent {
    /// Every command, of any kind.
    commands: usize,
    fast_forward_toggles: usize,
    exit_codes: Vec<u8>,
}

fn record(
    mut sent: ResMut<Sent>,
    mut commands: MessageReader<DialogueCommand>,
    mut ended: MessageReader<DialogueEnded>,
) {
    let commands: Vec<_> = commands.read().collect();
    sent.commands += commands.len();
    sent.fast_forward_toggles += (commands.iter())
        .filter(|c| matches!(c, DialogueCommand::Input(Input::ToggleFastForward)))
        .count();
    for ended in ended.read() {
        if let EndReason::Finished { exit_code } = ended.reason {
            sent.exit_codes.push(exit_code);
        }
    }
}

/// Runs a frame and clears just_pressed / just_released after it, as `InputPlugin` does.
fn frame(app: &mut App) {
    app.update();
    keys(app).clear();
}

/// Presses the key for a single frame, then releases it.
fn tap(app: &mut App, key: KeyCode) {
    keys(app).press(key);
    frame(app);
    keys(app).release(key);
    frame(app);
}

fn exit_code(app: &mut App) -> Option<u8> {
    app.world_mut().resource_mut::<Sent>().exit_codes.pop()
}

fn fast_forward_toggles(app: &mut App) -> usize {
    std::mem::take(&mut app.world_mut().resource_mut::<Sent>().fast_forward_toggles)
}

#[test]
fn accept_skips_typing_then_advances() {
    let mut app = app();
    play(&mut app, MESSAGE);
    let typing = |app: &App| {
        let view = app.world().resource::<DialogueView>();
        view.view.as_ref().and_then(View::message).map(str::len)
    };
    assert!(
        typing(&app).unwrap() < MESSAGE.len() / 2,
        "the message must be typing"
    );

    // The first press shows all of the message, the second goes on and ends the dialogue.
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), None);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), Some(3));
}

#[test]
fn arrows_move_the_cursor_and_accept_confirms() {
    let mut app = app();
    play(&mut app, CHOICE);
    tap(&mut app, KeyCode::ArrowDown);
    let view = app.world().resource::<DialogueView>();
    assert_eq!(view.selectable_list.as_ref().unwrap().selected(), Some(1));

    tap(&mut app, KeyCode::Space);
    assert_eq!(exit_code(&mut app), Some(1));
}

#[test]
fn selection_is_toggled_adjusted_with_left_and_right_and_committed() {
    let mut app = app();
    play(&mut app, SHOP);
    tap(&mut app, KeyCode::Enter); // potion to 1
    tap(&mut app, KeyCode::ArrowRight); // to 2, without moving the cursor
    tap(&mut app, KeyCode::ArrowRight);
    tap(&mut app, KeyCode::ArrowLeft);
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::ArrowRight); // ether to 1
    tap(&mut app, KeyCode::ArrowRight);
    let view = app.world().resource::<DialogueView>();
    assert!(view.is_selecting());
    assert_eq!(view.selectable_list.as_ref().unwrap().selected(), Some(1));
    assert_eq!(exit_code(&mut app), None);

    tap(&mut app, KeyCode::Tab);
    assert_eq!(exit_code(&mut app), Some(22));
}

#[test]
fn confirm_is_answered_after_its_message() {
    let mut app = app();
    play(&mut app, CONFIRM);
    tap(&mut app, KeyCode::Enter); // skip the typing
    tap(&mut app, KeyCode::ArrowRight); // "No"
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), Some(2));
}

#[test]
fn holding_fast_forward_toggles_on_press_and_release() {
    let mut app = app();
    play(&mut app, MESSAGE);
    fast_forward_toggles(&mut app);

    keys(&mut app).press(KeyCode::ControlLeft);
    for _ in 0..3 {
        frame(&mut app);
    }
    assert_eq!(fast_forward_toggles(&mut app), 1);

    keys(&mut app).release(KeyCode::ControlLeft);
    frame(&mut app);
    assert_eq!(fast_forward_toggles(&mut app), 1);
}

#[test]
fn toggle_mode_toggles_on_each_press() {
    let mut app = app();
    app.world_mut()
        .resource_mut::<DialogueBindings>()
        .fast_forward_mode = FastForwardMode::Toggle;
    play(&mut app, MESSAGE);
    fast_forward_toggles(&mut app);

    tap(&mut app, KeyCode::ControlLeft);
    tap(&mut app, KeyCode::ControlLeft);
    assert_eq!(fast_forward_toggles(&mut app), 2);
}

#[test]
fn nothing_is_sent_when_disabled_or_without_dialogue() {
    let mut app = app();
    // Without a dialogue.
    tap(&mut app, KeyCode::Enter);
    tap(&mut app, KeyCode::ControlLeft);
    assert_eq!(fast_forward_toggles(&mut app), 0);
    assert_eq!(exit_code(&mut app), None);

    // With the bindings disabled.
    play(&mut app, CHOICE);
    app.world_mut().resource_mut::<DialogueBindings>().enabled = false;
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), None);
    let view = app.world().resource::<DialogueView>();
    assert_eq!(view.selectable_list.as_ref().unwrap().selected(), Some(0));
}

/// The keys are for the game's text field while the dialogue asks for a text.
#[test]
fn keys_are_left_to_the_field_while_a_text_is_asked_for() {
    let mut app = app();
    play(
        &mut app,
        "nodes:\n  main:\n  - input: Name?\n  - exit: prev.value.length\n",
    );
    // Fast-forward is held from before the field is shown.
    keys(&mut app).press(KeyCode::ControlLeft);
    frame(&mut app);
    tap(&mut app, KeyCode::Space);
    assert!(app.world().resource::<DialogueView>().takes_text());
    let sent = |app: &App| app.world().resource::<Sent>().commands;

    keys(&mut app).release(KeyCode::ControlLeft);
    frame(&mut app);
    assert_eq!(fast_forward_toggles(&mut app), 2);

    let before = sent(&app);
    for key in [
        KeyCode::Space,
        KeyCode::Enter,
        KeyCode::ArrowLeft,
        KeyCode::ControlLeft,
        KeyCode::Tab,
    ] {
        tap(&mut app, key);
    }
    assert_eq!(sent(&app), before);

    app.world_mut()
        .write_message(DialogueCommand::Input(Input::Submit("Ann".into())));
    frame(&mut app);
    assert_eq!(exit_code(&mut app), Some(3));
}

#[test]
fn cancel_goes_back_to_the_choice_below() {
    let mut app = app();
    play(
        &mut app,
        r#"
nodes:
  main:
  - choice: { buy: Buy, leave: Leave }
    options:
      items:
        buy: { call: goods }
  - exit: 4
  goods:
  - choice: { herb: Herb, ring: Ring }
"#,
    );
    let sent = app.world().resource::<Sent>().commands;
    tap(&mut app, KeyCode::Escape);
    assert_eq!(
        app.world().resource::<Sent>().commands,
        sent,
        "there is nothing to go back to, so the button is left to the game"
    );

    tap(&mut app, KeyCode::Enter);
    let view = app.world().resource::<DialogueView>();
    assert!(view.can_cancel);
    assert_eq!(view.layers.len(), 1);
    assert_eq!(view.selectable_list.as_ref().unwrap().texts()[0], "Herb");

    tap(&mut app, KeyCode::Escape);
    let view = app.world().resource::<DialogueView>();
    assert!(!view.can_cancel);
    assert!(view.layers.is_empty());
    assert_eq!(view.selectable_list.as_ref().unwrap().texts()[0], "Buy");

    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), Some(4));
}

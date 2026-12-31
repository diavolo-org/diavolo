//! Integration tests of the feature `asset`, which load the dialogue files in `tests/assets`.
#![cfg(feature = "asset")]

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_diavolo::prelude::*;
use std::time::Duration;

const CHOICE: &str = include_str!("assets/choice.dialogue.yml");

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets").into(),
            ..default()
        },
        DiavoloPlugin::default(),
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.update();
    app
}

fn send(app: &mut App, command: impl Into<DialogueCommand>) {
    app.world_mut().write_message(command.into());
}

/// Loading happens on another thread, so this runs frames until `done` returns true.
fn update_until(app: &mut App, mut done: impl FnMut(&mut App) -> bool) {
    for _ in 0..1000 {
        app.update();
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timed out");
}

fn drain<M: Message + Clone>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

fn load(app: &App, path: &str) -> Handle<DialogueAsset> {
    app.world().resource::<AssetServer>().load(path.to_owned())
}

#[test]
fn added_asset_plays_immediately() {
    let mut app = app();
    let handle = app
        .world_mut()
        .resource_mut::<Assets<DialogueAsset>>()
        .add(DialogueAsset::parse(CHOICE).unwrap());
    send(
        &mut app,
        DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
    );
    app.update();

    assert_eq!(drain::<DialogueStarted>(&mut app).len(), 1);
    let view = app.world().resource::<DialogueView>();
    assert_eq!(view.selectable_list.as_ref().unwrap().texts(), ["A", "B"]);
}

#[test]
fn loaded_file_plays_and_later_commands_wait_for_it() {
    let mut app = app();
    let handle = load(&app, "choice.dialogue.yml");
    send(
        &mut app,
        DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
    );
    // A Stop sent while loading has to wait until the dialogue starts.
    send(&mut app, DialogueCommand::Stop);

    let mut started = Vec::new();
    update_until(&mut app, |app| {
        started.extend(drain::<DialogueStarted>(app));
        !started.is_empty()
    });
    let [DialogueStarted { id }] = started[..] else {
        panic!("exactly one dialogue must start");
    };
    let ended = drain::<DialogueEnded>(&mut app);
    assert_eq!(
        ended,
        [DialogueEnded {
            id,
            reason: EndReason::Stopped
        }]
    );
}

#[test]
fn args_are_passed_with_the_asset() {
    let mut app = app();
    let source =
        "params:\n  hp: integer\nnodes:\n  main:\n  - if: hp === 7\n    exit: 1\n  - exit: 2";
    let handle = app
        .world_mut()
        .resource_mut::<Assets<DialogueAsset>>()
        .add(DialogueAsset::parse(source).unwrap());
    let data = AssetDialogueData::new(handle).args(r#"{"hp": 7}"#);
    send(&mut app, DialogueCommand::PlayAsset(data));
    app.update();

    let [DialogueEnded { ref reason, .. }] = drain::<DialogueEnded>(&mut app)[..] else {
        panic!("the dialogue must finish");
    };
    assert_eq!(*reason, EndReason::Finished { exit_code: 1 });
}

#[test]
fn load_failures_are_reported_and_the_queue_moves_on() {
    for path in ["missing.dialogue.yml", "broken.dialogue.yml"] {
        let mut app = app();
        let handle = load(&app, path);
        send(
            &mut app,
            DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
        );
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );

        let mut errors = Vec::new();
        update_until(&mut app, |app| {
            errors.extend(drain::<DialogueError>(app));
            !errors.is_empty()
        });
        assert_eq!(errors.len(), 1, "{path}: {errors:?}");
        // Commands after the failed one are processed.
        assert_eq!(drain::<DialogueStarted>(&mut app).len(), 1, "{path}");
    }
}

#[test]
fn parse_rejects_invalid_dialogues() {
    assert!(DialogueAsset::parse("nodes: [").is_err());
    assert!(DialogueAsset::parse(CHOICE).is_ok());
}

#[test]
fn asset_plugin_added_later_is_registered_on_finish() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        DiavoloPlugin::default(),
        AssetPlugin::default(),
    ));
    assert!(!app.world().contains_resource::<Assets<DialogueAsset>>());
    app.finish();
    assert!(app.world().contains_resource::<Assets<DialogueAsset>>());
}

/// Plays the dialogue of `examples/ui.rs` to the end: buys a potion, tries to buy ethers in bulk,
/// cannot afford them, buys one instead, and leaves.
#[test]
fn example_shop_dialogue_plays() {
    let mut app = app();
    let source = include_str!("../assets/dialogues/shop.dialogue.yml");
    let data = RawDialogueData::new(source).args(r#"{"player_name": "Alex", "gold": 100}"#);
    let data = RawDialogueData {
        actors: Some(r#"[{"name": "Alex"}, {"name": "Shopkeeper"}]"#.into()),
        ..data
    };
    send(&mut app, DialogueCommand::Play(data));
    app.update();

    // Leave what to do to the view, and go on with accepting and selecting alone.
    let mut gold = Vec::new();
    let mut steps = vec![
        Input::Select(0), // Potion
        Input::Select(0), // Buy
        Input::Select(2), // Buy in bulk
        Input::Select(1), // One ether
        Input::Increase,  // Two (100 gold)
        Input::Commit,    // are refused: not enough gold
        Input::Decrease,
        Input::Commit,
        Input::Select(3), // Leave
    ]
    .into_iter();
    for _ in 0..100 {
        let view = app.world().resource::<DialogueView>().clone();
        if !view.is_playing() {
            break;
        }
        let input = match view.selectable_list {
            Some(_) => steps.next().expect("no more steps"),
            None => view.accept_input().expect("something to accept"),
        };
        send(&mut app, input);
        app.update();
        for changed in drain::<DialogueArgsChanged>(&mut app) {
            gold.extend(changed.changes.iter().map(|c| c.new.clone()));
        }
    }
    let [DialogueEnded { ref reason, .. }] = drain::<DialogueEnded>(&mut app)[..] else {
        panic!("the dialogue must finish");
    };
    assert_eq!(*reason, EndReason::Finished { exit_code: 0 });
    assert_eq!(gold, [ArgValue::Integer(70), ArgValue::Integer(20)]);
}

/// The files a dialogue imports are read with it: a node of another dialogue, and events of a
/// declaration file both import.
#[test]
fn a_loaded_file_plays_with_the_files_it_imports() {
    let mut app = app();
    let handle = load(&app, "imports/intro.dialogue.yml");
    send(
        &mut app,
        DialogueCommand::PlayAsset(AssetDialogueData::new(handle.clone())),
    );
    let mut ended = Vec::new();
    update_until(&mut app, |app| {
        ended.extend(drain::<DialogueEnded>(app));
        !ended.is_empty()
    });
    assert_eq!(ended[0].reason, EndReason::Finished { exit_code: 7 });
    let events = drain::<DialogueEvent>(&mut app);
    assert_eq!(events.len(), 2, "{events:?}");

    let assets = app.world().resource::<Assets<DialogueAsset>>();
    let files: Vec<&String> = assets.get(&handle).unwrap().imported_files.keys().collect();
    assert_eq!(
        files,
        ["game.dialogue.d.yml", "imports/common/shop.dialogue.yml"]
    );
}

#[test]
fn a_file_that_cannot_be_imported_fails_the_load() {
    for (path, expected) in [
        (
            "imports/missing.dialogue.yml",
            "failed to read the imported file imports/nowhere.dialogue.yml",
        ),
        (
            "imports/wrong.dialogue.yml",
            "'game.nothing' is not declared in 'game.dialogue.d.yml'",
        ),
        ("game.dialogue.d.yml", "extension"),
    ] {
        let mut app = app();
        let handle = load(&app, path);
        send(
            &mut app,
            DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
        );
        let mut errors = Vec::new();
        update_until(&mut app, |app| {
            errors.extend(drain::<DialogueError>(app));
            !errors.is_empty()
        });
        let error = format!("{:?}", errors[0]);
        assert!(error.contains(expected), "{path}: {error}");
    }
}

/// Files with an extension other than `.dialogue.yml` fail to load, even when loaded by type.
#[test]
fn only_dialogue_yml_files_are_loaded() {
    let mut app = app();
    // Its content is the same as that of choice.dialogue.yml.
    let handle = load(&app, "choice.dialogue.yaml");
    let mut error = None;
    update_until(&mut app, |app| {
        let server = app.world().resource::<AssetServer>();
        if let Some(bevy::asset::LoadState::Failed(e)) = server.get_load_state(&handle) {
            error = Some(e.to_string());
        }
        error.is_some()
    });
    let error = error.unwrap();
    assert!(error.contains("`.dialogue.yml`"), "{error}");
}

#[test]
fn a_saved_dialogue_of_an_asset_goes_on_once_it_is_loaded() {
    let mut app = app();
    let data = AssetDialogueData::new(load(&app, "choice.dialogue.yml"));
    send(&mut app, DialogueCommand::PlayAsset(data));
    send(&mut app, DialogueCommand::Save);
    let mut saved = Vec::new();
    update_until(&mut app, |app| {
        saved.extend(drain::<DialogueSaved>(app));
        !saved.is_empty()
    });
    let saved = saved.remove(0).saved;

    let mut app = self::app();
    let data = AssetDialogueData::new(load(&app, "choice.dialogue.yml"));
    send(&mut app, DialogueCommand::ResumeAsset { data, saved });
    // It waits for the asset too.
    send(&mut app, Input::Tick(Duration::ZERO));
    update_until(&mut app, |app| {
        app.world().resource::<DialogueView>().is_playing()
    });
    assert!(drain::<DialogueError>(&mut app).is_empty());
    let view = app.world().resource::<DialogueView>();
    assert!(view.selectable_list.is_some());
}

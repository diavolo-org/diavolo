# bevy-diavolo

A [Bevy](https://bevyengine.org/) plugin that plays [diavolo](https://github.com/diavolo-org/diavolo) dialogues: YAML files with messages, choices and JavaScript expressions. The plugin runs the dialogue, and your systems draw it.

How dialogues are written is described in [`diavolo-dialogue`](https://github.com/diavolo-org/diavolo/tree/main/crates/dialogue).

## Bevy versions

| `bevy-diavolo` | `bevy` |
|---|---|
| 0.0.1 | 0.20 |

## Example

With this in `assets/dialogues/hello.dialogue.yml`:

```yaml
nodes:
  main:
  - message: Hello!
  - confirm: Shall we go?
```

```rust,no_run
use bevy::prelude::*;
use bevy_diavolo::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            DiavoloPlugin::default(),
            // Keyboard and gamepad. Leave it out to send every input yourself.
            DiavoloInputPlugin::default(),
        ))
        .add_systems(Startup, start)
        .add_systems(Update, draw.after(DiavoloSystems::Update))
        .run();
}

fn start(assets: Res<AssetServer>, mut commands: MessageWriter<DialogueCommand>) {
    let dialogue = assets.load("dialogues/hello.dialogue.yml");
    commands.write(DialogueCommand::PlayAsset(AssetDialogueData::new(dialogue)));
}

fn draw(
    mut changed: MessageReader<DialogueViewChanged>,
    mut errors: MessageReader<DialogueError>,
    dialogue: Res<DialogueView>,
) {
    for error in errors.read() {
        eprintln!("{}", error.message);
    }
    if changed.read().count() == 0 {
        return;
    }
    // Update your UI here. This prints instead.
    if let Some(message) = dialogue.view.as_ref().and_then(|view| view.as_message()) {
        println!("{}", message.visible_str());
    }
    if let Some(list) = &dialogue.selectable_list {
        println!("{:?}, cursor at {:?}", list.texts(), list.selected());
    }
}
```

[`examples/ui.rs`](https://github.com/diavolo-org/diavolo/blob/main/crates/bevy-diavolo/examples/ui.rs) is a whole one with `bevy_ui`: a message box, clickable choices, and gold shared between the game and the dialogue. In a clone of the repository:

```sh
cargo run -p bevy-diavolo --example ui --features examples
```

## How it works

- **Control** the dialogue by writing `DialogueCommand` messages: `Play`, `PlayAsset`, `Save`, `Resume`, `ResumeAsset`, `Restart`, `Stop`, `SetArgs`, `CompleteEvent` and `Input`.
- **Draw** what the `DialogueView` resource holds, whenever `DialogueViewChanged` comes.
- **Do** what the dialogue asks for with its `emit` and `await` lines: each sends a `DialogueEvent`, such as `start_battle` with its args. Write `DialogueCommand::CompleteEvent` with its id, and its result if it has one, once it is done.
- **Ask** for a text while `DialogueView::takes_text` is `true` (an `input` line): show a text field of your own, and write `Input::Submit` with the whole text. `InputView` in `DialogueView::view` has its hint and says why an answer was refused. `DiavoloInputPlugin` leaves the keys to the field meanwhile.
- **Go back** with `Input::Cancel` to a choice that stays under what is shown ([menus](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#menus)), while `DialogueView::can_cancel` is `true`. `DialogueView::layers` has those choices, to draw behind it. `DiavoloInputPlugin` binds it to `Esc` and the gamepad's east button, and sends nothing while there is none to go back to. A text field has the keys to itself, so its UI sends it.
- **Save** the dialogue with `DialogueCommand::Save`, also while the game is paused. `DialogueSaved` then has a `SavedDialogue`, for the game to write with `serde` in its own save file, beside which dialogue it was. `Resume` and `ResumeAsset` go on from it, with the same data as `Play` and `PlayAsset`: the args are those saved, and the events not completed yet are sent again. A `DialogueError` says when it cannot go on, e.g. as the dialogue has changed too much. See [Saving](https://github.com/diavolo-org/diavolo/tree/main/crates/player#saving) of `diavolo-player`.
- **React** to the other messages: `DialogueStarted`, `DialogueArgsChanged` (the dialogue changed values of the game's), `DialogueChoiceTimedOut`, `DialogueEnded` and `DialogueError`.
- **Pause** with `Time<Virtual>`: the dialogue follows the game's time.

## Features

| Feature | Default | What it adds |
|---|---|---|
| `asset` | yes | `DialogueAsset`: loads files named `*.dialogue.yml`, with the files they import (`*.dialogue.d.yml` included). Needs `AssetPlugin`. |
| `input` | yes | `DiavoloInputPlugin`: bindings for keyboard and gamepad, changed with `DialogueBindings`. |
| `examples` | no | Only for the examples of this crate. |

For the web, see [WebAssembly](https://github.com/diavolo-org/diavolo/tree/main/crates/diavolo#webassembly).

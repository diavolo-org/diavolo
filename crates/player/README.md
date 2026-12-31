# diavolo-player

Plays [diavolo](https://github.com/diavolo-org/diavolo) dialogues in a game or app. A `Player` plays one dialogue at a time: the host sends it inputs, and draws the view it gives back. For Bevy, use [`bevy-diavolo`](https://github.com/diavolo-org/diavolo/tree/main/crates/bevy-diavolo), which is built on this crate.

How dialogues are written is described in [`diavolo-dialogue`](https://github.com/diavolo-org/diavolo/tree/main/crates/dialogue).

## Example

```rust
use diavolo_player::{EndReason, Input, Player, PlayerEvent, RawDialogueData, View};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (mut player, session) = Player::new();
    let dialogue = r#"
params:
  gold: mut integer
nodes:
  main:
  - message: You have ${gold}G.
  - confirm: Buy a potion for 30G?
  - if: prev.approved
    set: { gold: gold - 30 }
"#;
    player.play(RawDialogueData::new(dialogue).args(r#"{"gold": 100}"#))?;

    // The host's loop, e.g. once per frame.
    loop {
        // The time since the last frame.
        player.dispatch(Input::Tick(Duration::from_millis(16)));

        // This host answers at once. A real one sends inputs when the user presses a key.
        if player.selectable_list().is_some() {
            player.dispatch(Input::Confirm); // The item at the cursor: at first, yes.
        } else if player.view().is_some_and(View::is_typing) {
            player.dispatch(Input::Skip);
        } else {
            player.dispatch(Input::Advance);
        }

        while let Some(event) = session.try_recv() {
            match event {
                PlayerEvent::ViewChanged => {
                    // Draw `player.view()` and `player.selectable_list()` here.
                }
                PlayerEvent::ArgsChanged(changes) => println!("{changes:?}"),
                PlayerEvent::Ended { reason, .. } => {
                    assert_eq!(reason, EndReason::Finished { exit_code: 0 });
                    assert_eq!(player.args().unwrap()[0].1.to_string(), "70");
                    return Ok(());
                }
                _ => {}
            }
        }
    }
}
```

## Inputs

| `Input` | What it does |
|---|---|
| `Tick(duration)` | Advances the dialogue's time. Send it every frame; stop to pause. |
| `Advance` | Goes on from a message that is all shown. |
| `Skip` | Shows all of a message that is typing. |
| `ToggleFastForward` | Turns fast-forward on or off. |
| `MoveCursor(direction)`, `Hover(index)` | Move the cursor of the list. |
| `Confirm`, `Select(index)` | Pick the item at the cursor, or at an index. In a selection, they select or unselect it. |
| `Increase`, `Decrease`, `Commit` | In a selection, change the quantity of the item at the cursor, and commit. |
| `Cancel` | Goes back to the choice that what is shown was opened from. See [below](#menus). |
| `Submit(text)` | Answers an `input` line with the whole text. See [below](#text-answers). |

An input that does not apply now does nothing.

A choice may have items that are shown but cannot be selected: `SelectableList::is_enabled(index)` is `false` for them, to gray them out. The cursor passes over them, and `Select` and `Hover` ignore them.

### Menus

A choice can stay while one of its items opens something over it, as [menus](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#menus) do. `Player::layers` gives the choices under what `Player::view` shows, the lowest first, each with the item it was opened by selected: draw them behind it, or leave them out. `Cancel` goes back to the last one, with the cursor on that item. `Player::can_cancel` says whether there is one to go back to, e.g. to show a "back" button.

## Dialogues of several files

A dialogue that [imports](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#imports) others is played with their content. The player reads no files itself:

```rust
use diavolo_player::RawDialogueData;

let data = RawDialogueData::new("imports: { shop: ./common/shop.dialogue.yml }\nnodes: { main: [{ call: shop.main }] }")
    .path("dialogues/intro.dialogue.yml")
    .imported_file("dialogues/common/shop.dialogue.yml", "nodes: { main: [{ message: Hello }] }");
assert!(data.load().is_ok());
```

`imported_paths` gives the paths of the files a file imports. The imported files can import others, so go on with each until there is no new one. If you do not trust the dialogue, check the paths before you read them: they can lead out of its directory (`../`).

## Events

`Player::new` gives the player's one `Session`. Call `Session::try_recv` until it returns `None`, e.g. once per frame.

| `PlayerEvent` | When |
|---|---|
| `Started` | A dialogue started, or goes on from a save: the first event of each. |
| `ViewChanged` | There is something to redraw. |
| `ArgsChanged` | The dialogue changed values of the host's (its `mut` params). |
| `Event` | The dialogue sent an event, for the host to do something. See [below](#events-of-the-dialogue). |
| `ChoiceTimedOut` | A choice's time ran out. The player waits for `Advance` before it goes on. |
| `Ended` | The dialogue ended, and why: the last event of each, sent exactly once. |

### Text answers

While `View::Input` is available (`View::has_available_input`), show a text field: `InputView` has its first text, its hint and the keyboard to offer. The host keeps the text while it is typed, may check it with `InputView::check`, and sends the whole with `Input::Submit`. An answer that is refused leaves the question open, and `InputView::refusal` says why.

### Events of the dialogue

An `emit` or an `await` line of a dialogue sends an event, such as `start_battle`, which comes as `PlayerEvent::Event` with its name and args. Once the host has done what it asks, it calls `Player::complete_event` with the event's `id`, and with its result if it declares one:

```rust,ignore
PlayerEvent::Event(event) if event.name == "start_battle" => {
    let result = fight(event.arg("enemy"));
    player.complete_event(event.id, Some(result.into()))?;
}
```

After an `await`, the dialogue goes on only then (`View::Await` is the view until it does). Complete the events of `emit` lines too: a dialogue may look at whether they are. An event of a dialogue that has ended since, or that its line has sent again, is not one to complete any more: `complete_event` then returns `false`, and nothing changes.

## Saving

`Player::save` gives the dialogue being played as a `SavedDialogue`, for the game to put in its own save file: it is written and read with [`serde`](https://serde.rs), in any format. `Player::resume` goes on from it, with the same `RawDialogueData` as `Player::play`:

```rust
use diavolo_player::{Player, RawDialogueData, SavedDialogue, serde_json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = RawDialogueData::new("nodes: { main: [{ message: Hello }] }");
    let (mut player, _session) = Player::new();
    player.play(data.clone())?;
    let file = serde_json::to_string(&player.save()?)?;

    let saved: SavedDialogue = serde_json::from_str(&file)?;
    let (mut player, _session) = Player::new();
    player.resume(data, &saved)?;
    Ok(())
}
```

- The dialogue is shown as it was, at any line, and nothing before it runs again. The cursor of a list is on its first item, and fast-forward is off.
- The args are those saved. `RawDialogueData::args` only gives those of params that are new. For what the game has changed since, call `Player::set_args` after `resume`.
- Every event not completed yet comes again as `PlayerEvent::Event`, after `Started`, with a new id. So does one that asked the game to save, if it saved before completing it: saving again then does no harm.
- Which dialogue it was is not saved: keep that beside it.
- A dialogue may be changed after it was saved, by an update of the game, but not everywhere. When `resume` fails, `SavedDialogue::args_json` still gives the args, to play it from the beginning. See [Saving](https://github.com/diavolo-org/diavolo/tree/main/crates/diavolo#saving) of `diavolo`.

## Notes

- `Player` is `!Send`, since it owns a JavaScript context: keep it on one thread. `Session` is `Send`.
- `Player::with_engine` takes an `Engine` with a `Config` of your own: the language of the texts and the typing speed.
- For the web (`wasm32-unknown-unknown`), see [WebAssembly](https://github.com/diavolo-org/diavolo/tree/main/crates/diavolo#webassembly).

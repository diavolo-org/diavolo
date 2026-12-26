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
    eval: gold -= 30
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

An input that does not apply now does nothing.

## Events

`Player::new` gives the player's one `Session`. Call `Session::try_recv` until it returns `None`, e.g. once per frame.

| `PlayerEvent` | When |
|---|---|
| `Started` | A dialogue started: the first event of each. |
| `ViewChanged` | There is something to redraw. |
| `ArgsChanged` | The dialogue changed values of the host's (its `mut` params). |
| `ChoiceTimedOut` | A choice's time ran out. The player waits for `Advance` before it goes on. |
| `Ended` | The dialogue ended, and why: the last event of each, sent exactly once. |

## Notes

- `Player` is `!Send`, since it owns a JavaScript context: keep it on one thread. `Session` is `Send`.
- `Player::with_engine` takes an `Engine` with a `Config` of your own: the language of the texts and the typing speed.
- For the web (`wasm32-unknown-unknown`), see [WebAssembly](https://github.com/diavolo-org/diavolo/tree/main/crates/diavolo#webassembly).

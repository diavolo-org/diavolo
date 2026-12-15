# diavolo

Runtime for diavolo dialogue scripts. It runs a [`Dialogue`](../dialogue/README.md) line by line and evaluates its JavaScript (texts, `if:`, `eval:`, `call:` …) with [Boa](https://github.com/boa-dev/boa).

## Stability

This crate is the low-level engine, and its API is expected to change. To play dialogues in an app or game, use `diavolo-player` (sessions, events, selectable lists) or `bevy-diavolo`, which are built on it: they are the crates meant for hosts, and they re-export the types of this crate that a host needs. Depend on this crate directly only to build a player of your own.

## Example

```rust
use diavolo::{Action, Data, Dialogue, DialogueCtx, Engine, Runner, Store, View};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dialogue: Dialogue = r#"
args:
  name: string
nodes:
  main:
  - message: Hello ${name}.
  - confirm: Ready?
  - exit: 'prev.approved ? 0 : 1'
"#
    .parse()?;

    let ctx = DialogueCtx::builder()
        .args(Some(r#"{"name": "Alice"}"#))?
        .build();
    let store = Store::new(Engine::default(), Data::with_ctx(ctx));
    let mut runner = Runner::instantiate(store, dialogue)?;

    // The host's loop, e.g. once per frame.
    while runner.exit_code().is_none() {
        runner.advance_time(Duration::from_millis(16));
        if let Some(view) = runner.update_view() {
            // Render the view here.
            println!("{view:?}");
        }
        match runner.view() {
            View::Message(message) if message.is_completed() => {
                runner.dispatch(Action::Advance);
            }
            View::Confirm(confirm) if confirm.is_available() => {
                runner.dispatch(Action::Confirm(true));
            }
            _ => {}
        }
    }
    assert_eq!(runner.exit_code(), Some(0));
    Ok(())
}
```

## Concepts

| Type | Description |
|---|---|
| `Engine` | Shared settings (`Config`): the language of the texts and the typing speed. Cheap to clone; one engine can run many dialogues. |
| `DialogueCtx` | What the host gives one run of a dialogue: its actors and its args, as JSON (`DialogueCtx::builder()`). |
| `Data` | The state of one run: the context, the position in the dialogue, the visited lines, the args and the clock. |
| `Store` | An `Engine` and the `Data` of one run, given to `Runner::instantiate`. |
| `Runner` | Runs one dialogue. It owns the JS context, so it is `!Send`. |
| `View` | What to show now: `Message`, `Confirm`, `Choice`, `Terminated(exit_code)` or `None`. |
| `Action` | The player's input: `Advance`, `Select(key)`, `Confirm(bool)`, `Skip` and `ToggleFastForward`. |

## Running a dialogue

1. **Instantiate.** `Runner::instantiate` checks the context against the dialogue (actor count, args), then runs from the start of `main` until the first line that waits for the player.
2. **Advance time.** The dialogue never reads the wall clock: typing, fast-forward and choice timeouts only progress by `Runner::advance_time`, e.g. by each frame's delta. Stop calling it to pause, and tests are deterministic.
3. **Update the view.** `Runner::update_view` applies the elapsed time and returns the new `View` if it changed, or `None` if not. `Runner::view` returns the current one.
4. **Dispatch actions.** `Runner::dispatch` returns `false` (and logs a warning) when the action does not fit the current view, e.g. `Select` on a message.
5. **Finish.** `Runner::exit_code` is `Some(code)` once the dialogue ends, by `exit:` or by reaching the end of `main` (`0`).

### Messages

A message types its text over time; `MessageView::visible_str` is the part shown so far and `MessageView::text` the whole text. `MessageView::lifecycle` goes `Typing` → `Finished` → `Completed`: `update_view` completes a finished message, and `Advance` moves on from a completed one. `Skip` shows the whole text at once.

### Choices and confirms

`ChoiceView::choices` lists the choice keys with their texts, and `Action::Select(key)` picks one and moves on. A choice with a timeout picks its default when `ChoiceView::remaining_time` runs out, and then waits for `Advance`. `ConfirmView::responses` gives the yes and no texts, and `Action::Confirm(approved)` answers and moves on. Both accept the action only once their message is completed (`is_available`).

## Args

Args declared by the dialogue are given as a JSON object when it starts. The dialogue can change `mut` args from JavaScript, and the host can change any arg:

| Method | Description |
|---|---|
| `Runner::args` | Current values, in declaration order, as `ArgValue`s. |
| `Runner::args_json` | Current values as a JSON object, e.g. to start the dialogue again with them. |
| `Runner::take_arg_changes` | `ArgChange`s made by the dialogue since the last call, one per arg (`old` → `new`). |
| `Runner::set_args` | Sets some args from a JSON object (`{"gold": 70}`). Type-checked; all or nothing. |

## Configuration

Build the `Config` first, then make the `Engine` with it; an engine's config does not change afterwards. The language is a `LanguageTag` of the `language_tags` crate, which this crate re-exports:

```rust
use diavolo::language_tags::LanguageTag;
use diavolo::{Config, Engine};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::default();
    config.language = LanguageTag::parse("ja")?;
    let engine = Engine::with_config(config);
    assert_eq!(engine.config().language.as_str(), "ja");
    Ok(())
}
```

`Config::language` picks the texts of that language from multi-language texts. `Config::typing` sets the typing speed: characters per second per language, a speed factor, the fast-forward factor, the delay before typing starts, and whether to adjust the speed to the kind of characters (`auto_adjust`).

## WebAssembly

For `wasm32-unknown-unknown`, `getrandom` needs the `wasm_js` backend. This crate's `.cargo/config.toml` sets it when building inside the crate; when building from elsewhere, set it in your own config:

```toml
[target.wasm32-unknown-unknown]
rustflags = ['--cfg', 'getrandom_backend="wasm_js"']
```

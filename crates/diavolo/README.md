# diavolo

Runtime for diavolo dialogue scripts. It runs a [`Dialogue`](https://github.com/diavolo-org/diavolo/tree/main/crates/dialogue) line by line and evaluates its JavaScript (texts, `if:`, `set:`, `call:` …) with [Boa](https://github.com/boa-dev/boa).

## Stability

This crate is the low-level engine, and its API is expected to change. To play dialogues in an app or game, use `diavolo-player` (sessions, events, selectable lists) or `bevy-diavolo`, which are built on it: they are the crates meant for hosts, and they re-export the types of this crate that a host needs. Depend on this crate directly only to build a player of your own.

## Example

```rust
use diavolo::{Action, Dialogue, DialogueCtx, Engine, Runner, View};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dialogue: Dialogue = r#"
params:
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
    let mut runner = Runner::new(Engine::default(), dialogue, ctx)?;

    // The host's loop, e.g. once per frame.
    while runner.exit_code().is_none() {
        runner.advance_time(Duration::from_millis(16))?;
        if let Some(view) = runner.update_view() {
            // Render the view here.
            println!("{view:?}");
        }
        match runner.view() {
            // A rejected action changes nothing; an error means the dialogue failed.
            View::Message(message) if message.is_completed() => {
                runner.dispatch(Action::Advance)?;
            }
            View::Confirm(confirm) if confirm.can_answer() => {
                runner.dispatch(Action::Confirm(true))?;
            }
            _ => {}
        }
    }
    assert_eq!(runner.exit_code(), Some(0));
    Ok(())
}
```

## Concepts

<!-- allow-non-english: shows a name per language -->
| Type | Description |
|---|---|
| `Engine` | Shared settings (`Config`): the language of the texts and the typing speed; and the `WallClock` dialogues read the real time from. Cheap to clone and `Send + Sync`; one engine can run many dialogues, each runner taking a clone. |
| `DialogueCtx` | What the host gives one run of a dialogue: its actors and its args, as JSON, and whether it may show system messages (`DialogueCtx::builder()`). |
| `Actor` | One of the actors the host gives, as `{"name": "Alice"}` or with a name per language, `{"name": {"en": "Guide", "ja": "ガイド"}}`. The first is actor 0. A name per language is picked as a message's text is (`en-US` finds `en`); failing that it is the English one (`en`, or English of any region), and without English the first by language tag. A name must not be blank, have whitespace around it, or hold a character that cannot be seen. `data` holds the host's own data about the actor (any JSON, e.g. `{"portrait": "guide.png"}`), which `Actor::data` and `ViewActor::data` give back and the dialogue's JavaScript reads as `actors[id].data`; any other key is an error. `DialogueCtxBuilder::actors` fails with an `ActorsError`: `InvalidJson`, `NotAnArray`, `TooMany`, or `Actor { id, source }`, which says which actor is wrong and why. `DialogueCtx::actors` gives them back: `Actors::get(owner)`, `Actors::iter` and `Actors::count` (an `ActorCount`, as the dialogue's `actor.count`). |
| `Runner` | Runs one dialogue: made by `Runner::new` from an engine, a dialogue and a context, it owns the state of the run and its JS context, so it is `!Send`. |
| `View` | What to show now: `Message`, `Confirm`, `Choice`, `Selection`, `Input`, `Await` (the dialogue waits for the host to complete an event), `Wait` (it waits for time to pass, and goes on by itself), `Terminated(exit_code)` or `None`. |
| `Action` | The player's input, such as `Advance`, `Select(key)`, `Confirm(bool)`, `Submit(text)`, `Skip`, `Cancel` and `ToggleFastForward`, or the host's `Complete` of an event. |
| `Output` | What the dialogue tells the host: `ArgsChanged(changes)` or `Event(event)`. |

## Running a dialogue

1. **Start.** `Runner::new` checks the context against the dialogue (actor count, args, and system messages if the context refuses them), then runs from the start of `main` until the first line that waits for the player or the host.
2. **Advance time.** The dialogue never reads the wall clock: typing, fast-forward, choice timeouts and `wait` lines only progress by `Runner::advance_time`, e.g. by each frame's delta. Stop calling it to pause, and tests are deterministic. Its JavaScript reads the same time: `Date.now()`, `new Date()` and `Temporal.Now` give the dialogue's time as a date (the real time it started at, plus the time advanced since), on the same time as the instants the runner gives, such as `lines.<id>.selected_at`. The time does not move while a script runs, so a loop waiting for `Date.now()` to pass a time never ends: wait with a `wait` line instead. When a `wait` line ends, `advance_time` runs the lines after it, as of the time it ended even if more time has passed, so it can fail as `dispatch` does.
3. **Update the view.** `Runner::update_view` applies the elapsed time and returns the new `View` if it changed, or `None` if not. `Runner::view` returns the current one.
4. **Dispatch actions.** `Runner::dispatch` returns `Ok(Dispatched::Accepted)` when it carries the action out, and `Ok(Dispatched::Rejected(rejection))` when the action does not apply now, e.g. `Select` on a message, or `Advance` while the message is typing: a `Rejection` says why, and changes nothing, so a host may ignore it. It returns `Err(RunError)` when the dialogue fails to run on from the action, e.g. its JavaScript throws or a `goto` names no line: the dialogue cannot go on, `Runner::failure` keeps the error, and every later action is rejected with `Rejection::Failed`. `Runner::new` fails with a `StartError`: the context does not fit the dialogue (`ActorCount`, `SystemMessagesRefused`, `Args`), or a `RunError` before the first line that waits.
5. **Take the outputs.** `Runner::take_outputs`, after `Runner::new`, each dispatch and each `Runner::advance_time`, returns the [events](#events) the dialogue sent and the changes it made to its [args](#args), in the order they happened.
6. **Finish.** `Runner::exit_code` is `Some(code)` once the dialogue ends, by `exit:` or by reaching the end of `main` (`0`).

### Messages

A message types its text over time; `MessageView::visible_str` is the part shown so far and `MessageView::text` the whole text. `MessageView::lifecycle` goes `Typing` → `Completed`, with the time the whole text was shown: when it typed out, however long after that the view is updated. `Advance` moves on from a completed message. `Skip` shows the whole text at once.

`MessageView::marked_text` is the whole text with what the dialogue's tags say about its parts: `MarkedText::spans` lists each part by its range of bytes and what it is, `Emphasis` with its kind, if it has one, or `Ruby` with its reading. `Dialogue::all_emphases` lists every kind the dialogue and the files it imports declare, e.g. to check that the host has a look for each. The texts themselves never have the tags in them, so a host that does not show the parts apart need not care. The items of a choice or a selection and the responses of a confirm have a `marked_text` too. A pause (`<pause seconds=0.5>`) only shows in the typing: the message stays `Typing`, with as many characters shown, until it is over.

`MessageView::data` is the host's own data about the message, as the dialogue writes it (`options.data`), e.g. the voice to play: `data.get("voice")`.

`View::actor` is the speaker of the message shown, or `None` when no actor speaks it: a `ViewActor` with the actor ID its `owner` names (`ViewActor::id`, to tell actors apart even when they share a name, e.g. to pick a portrait) and its name in `Config::language` (`ViewActor::name`). `View::face_tag` is the speaker's facial expression, by which to pick a picture of them; `FaceTag::fallbacks` gives the closest ones when there is none for it. `View::message_kind` tells a story message (`Speech`: an actor's line, or narration without an actor) from a system message (`System`: one from the game itself, such as "Save the game?"), which a host may show apart. A host that runs dialogues it did not write itself, such as dialogues generated by an AI agent, can refuse system messages with `DialogueCtxBuilder::allow_system_messages(Some(false))`.

### Choices and confirms

`ChoiceView::items` lists the items shown (`ChoiceItem::key` and `ChoiceItem::text`), and `Action::Select(key)` picks one and moves on. Show an item whose `ChoiceItem::is_enabled` is `false` as one that cannot be picked, e.g. grayed out: selecting it is rejected (`Rejection::DisabledChoice`). A choice with a timeout picks its default when `ChoiceView::remaining_time` runs out, and then waits for `Advance`: `ChoiceView::can_select` turns false, and `View::selectable` offers nothing to select from it. The time counts from when the choice's message is completed (typed out or skipped), or from when the line is reached if it has no message; it does not run while the message is typing. `ConfirmView::responses` gives the yes and no texts (`ConfirmResponses::yes` and `ConfirmResponses::no`), or `None` when the confirm does not write them and the host shows its own, and `Action::Confirm(approved)` answers and moves on. Both accept the action only once their message is completed (`is_available`); a confirm also only until it is answered (`ConfirmView::can_answer`).

### Menus

An item of a choice can call a node, over which the choice stays (`options.call`). `Runner::view` is what that node shows, which is all the player can act on, and `Runner::layers` the choices under it, the lowest first, each a `ChoiceView` with the item it was opened by `selected`, for a host that keeps them on screen. Both are updated by `Runner::update_view`.

`Action::Cancel` goes back to the last of them, wherever the dialogue is since, also while a message is typing: send it when the player presses "back". It undoes nothing the dialogue did, such as changes to args. It is rejected when there is no choice to go back to (`Rejection::NothingToCancel`) and while an event is awaited (`Rejection::Awaiting`); `Runner::can_cancel` says so beforehand, e.g. to hide the button.

### Inputs

`InputView` has what a host needs for a text field: `initial`, `hint`, `suggestions` and `keyboard`. The host keeps the text while the player types, and submits the whole with `Action::Submit(text)` once the message is completed (`is_available`).

- An answer the line's options refuse is no rejected action: the question stays open, and `InputView::refusal` says why, until the next submission (`InputRefusal`: `Characters`, `TooShort`, `TooLong`, `Pattern` or `Valid`). The host words that itself, or shows `hint`.
- `InputView::check(text)` checks a text without submitting it, e.g. to disable a button while the player types. It runs no script, so it does not check the line's `valid`. Do not stop the player from typing what fails: an input method's unfinished text often does.
- A field's own limit, such as HTML's `maxlength`, often counts in another unit than `InputView::max_length`, so use `check` rather than hand the number on.
- `Keyboard::as_str` is the value of HTML's `inputmode`.
- Turn off a field's automatic capitals and corrections: names and passwords of a story are often no words of the language.

## Events

A dialogue's `emit` and `await` lines send events for the host to do something: a `SentEvent`, with the event's `name` and `args`. Once it is done, the host completes it with `Action::Complete`, by its `id` and with its result, if it declares one (`SentEvent::result` is its type):

```rust
use diavolo::{Action, Dialogue, DialogueCtx, Engine, Output, Runner};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dialogue: Dialogue = r#"
events:
  start_battle:
    params:
      enemy: string
    result: string
nodes:
  main:
  - await: start_battle
    args:
      enemy: '"slime"'
  - exit: 'prev.result === "win" ? 0 : 1'
"#
    .parse()?;
    let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default())?;
    for output in runner.take_outputs() {
        if let Output::Event(event) = output {
            assert_eq!(event.name, "start_battle");
            assert_eq!(event.arg("enemy").unwrap().as_str(), Some("slime"));
            // The host fights here, for as long as it takes.
            runner.dispatch(Action::Complete {
                id: event.id,
                result: Some("win".into()),
            })?;
        }
    }
    assert_eq!(runner.exit_code(), Some(0));
    Ok(())
}
```

- `SentEvent::awaited` tells an `await` from an `emit`. While an `await` waits, the view is `View::Await`, and the player's actions are rejected with `Rejection::Awaiting` or as they are without what they need; only `ToggleFastForward` is accepted, so that a host does not miss its release.
- Complete emitted events too: the dialogue may look at whether they are (`lines.<id>.completed`). Nothing else changes when one is.
- A completion is rejected, and changes nothing, when the event is not one to complete any more (`Rejection::UnknownEvent`: it is completed already, or its line has sent another one), or when the result does not fit the declaration (`Rejection::EventResult`). In the latter case the event can still be completed.
- An event of an imported file comes by the name it is declared with there, without the import's.
- `Dialogue::all_events` lists the events a dialogue and the files it imports may send, e.g. to check that the host handles them all.

## Args

The values of the params a dialogue declares (`params`), its args, are given as a JSON object when it starts. The dialogue can change the args of `mut` params with `set` lines, and the host can change any arg:

| Method | Description |
|---|---|
| `Runner::args` | Current values, in declaration order, as `ArgValue`s. |
| `Runner::args_json` | Current values as a JSON object, e.g. to start the dialogue again with them. |
| `Runner::take_outputs` | `Output::ArgsChanged` has the `ArgChange`s made by the dialogue since the last one, one per arg (`old` → `new`). |
| `Runner::set_args` | Sets some args from a JSON object (`{"gold": 70}`). Type-checked; all or nothing. |

Args that do not match the declaration are rejected with an `ArgsError`, by `Runner::new` (where `DialogueCtx` giving no args is the same as `{}`) and by `Runner::set_args`. It lists every rejected arg as an `ArgError`: not defined, not given, or not of the declared type.

## Saving

`Runner::save` gives a dialogue that is running as data, a `SavedDialogue`, for the game to put in its own save file: it is written and read with [`serde`](https://serde.rs), in any format. `Runner::resume` goes on from it, with the dialogue and the `DialogueCtx` given again:

```rust
use diavolo::{Action, Dialogue, DialogueCtx, Engine, Runner, SavedDialogue};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dialogue: Dialogue = "
nodes:
  main:
  - message: Hello!
  - message: Goodbye!
"
    .parse()?;
    let mut runner = Runner::new(Engine::default(), dialogue.clone(), DialogueCtx::default())?;
    runner.dispatch(Action::Skip)?;
    runner.dispatch(Action::Advance)?;
    runner.take_outputs();
    let file = serde_json::to_string(&runner.save()?)?;

    let saved: SavedDialogue = serde_json::from_str(&file)?;
    let mut runner = Runner::resume(Engine::default(), dialogue, DialogueCtx::default(), &saved)?;
    runner.update_view();
    assert_eq!(runner.view().as_message().unwrap().text(), "Goodbye!");
    Ok(())
}
```

- A dialogue can be saved whenever the host has the runner, also while a message is typing. Take its outputs first (`SaveError::OutputsNotTaken`). One that has failed cannot be saved.
- The lines before do not run again: the args, the player's answers, the visits, the random numbers and the dialogue's time are as they were, and the time in between does not count. Fast forward is released.
- Not saved are the settings of the `Engine`, the actors, and which dialogue it was: a game with several saves that too.
- `Runner::pending_events` lists the events not completed yet, with the ids they had. `take_outputs` does not give them again after resuming, so do them again, or go on with them, and complete them. An event that asks the host to save is one of them if the host saves before completing it: after resuming, complete it, and do not save again.
- Args that the `DialogueCtx` gives replace the saved ones; it need not give any. A seed it gives starts new random numbers.
- The dialogue may have changed since, with an update of the game. The nodes that were running must have the same lines, by their types and `id`s, and the same params; their texts and expressions may be others. Of any other changed node, the visits of the lines with an `id` are kept. Otherwise `Runner::resume` fails with `ResumeError::Changed`, and the game can start the dialogue again with the args of `SavedDialogue::args_json`.
- A save that is broken or was tampered with gives an error, and never a panic. During `0.0.x`, a new version of diavolo may not read the saves of an older one: reading one then fails too.

## Configuration

Build the `Config` first, then make the `Engine` with it; an engine's config does not change afterwards. `Engine::new` reads the real time from the system (`SystemClock`, which also works on the web); give your own `WallClock`, or any `Fn() -> SystemTime`, with `Engine::with_wall_clock`, e.g. a fixed time so that tests see the same dates every run. A dialogue reads it once, when it starts: that is the date its time starts at. Its JavaScript reads it again on each `realtime.now()`. The dialogue's random numbers come from a seed: give one with `DialogueCtxBuilder::seed` to play a dialogue the same way again, or read the one it took with `Runner::seed`. The language is a `LanguageTag` of the `language_tags` crate, which this crate re-exports. Setters that take a number check it and return an `InvalidConfigValue` for a value out of range:

```rust
use diavolo::language_tags::LanguageTag;
use diavolo::{CharsPerSecond, Config, Engine};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new(LanguageTag::parse("ja")?);
    let typing = config.typing_mut();
    typing.set_speed_factor(1.5)?;
    typing.set_language_speed(LanguageTag::parse("ja")?, CharsPerSecond::new(18.0)?);
    let engine = Engine::new(config);

    assert_eq!(engine.config().language().as_str(), "ja");
    // `ja-JP` has no speed of its own, so it uses the speed of `ja`.
    let ja_jp = LanguageTag::parse("ja-JP")?;
    assert_eq!(engine.config().typing().speed_for(&ja_jp).get(), 18.0);
    Ok(())
}
```

`Config::language` picks the texts of that language from multi-language texts. `Config::typing` sets how fast messages are typed. A message is typed at the speed of its language, adjusted to the kind of characters in it, times the speed factor and the line's own `speed` option:

| Setting | Default | Description |
|---|---|---|
| `language_speed` | `en` 30, `ja` 20, … | Characters per second of a language. A language without one uses that of the language with its last subtag removed (`ja-JP` → `ja`). |
| `default_speed` | 25 | Characters per second of a language without any speed. |
| `speed_factor` | 1.0 | The factor every speed is multiplied by, e.g. for a text speed setting. |
| `fast_forward_factor` | 2.0 | How many times faster messages are typed while fast-forwarding. At least 1. |
| `start_delay` | 300 ms | How long a message waits before it starts typing. |
| `auto_adjust` | on | Whether kana and kanji are typed slower than ASCII letters. |

## WebAssembly

For `wasm32-unknown-unknown`, `getrandom` needs the `wasm_js` backend. This crate's `.cargo/config.toml` sets it when building inside the crate; when building from elsewhere, set it in your own config:

```toml
[target.wasm32-unknown-unknown]
rustflags = ['--cfg', 'getrandom_backend="wasm_js"']
```

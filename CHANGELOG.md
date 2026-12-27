# Changelog

What changes for users of the diavolo crates, which share one version. The format is
[Keep a Changelog](https://keepachangelog.com/). How entries are written, and what must have
one, is in [CONTRIBUTING.md](CONTRIBUTING.md#changelog).

## Unreleased

### Added

- `diavolo-dialogue`: `emit` and `await` lines, which send an event to the game and go on, or
  wait until it is done and gives its result. The events are declared under the new top-level
  key `events`. See
  [Events](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#events).
- `diavolo-dialogue`: `input` lines, which ask the player for a text and can limit it by
  length, a regular expression and an expression. See
  [`input`](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#input).
- `diavolo`: `View::Input` and `Action::Submit`, for these lines.
- `diavolo-player`: `Input::Submit`.
- `bevy-diavolo`: `DialogueView::takes_text`. The key bindings do nothing while it is `true`.
- `diavolo-cli`: `diavolo play` takes the answers to `input` lines.
- `diavolo`: `Output::Event`, `Action::Complete` and `View::Await`, for these events.
- `diavolo-player`: `PlayerEvent::Event` and `Player::complete_event`.
- `bevy-diavolo`: the `DialogueEvent` message and `DialogueCommand::CompleteEvent`.
- `diavolo-cli`: `diavolo play` shows events in its log, and lets you complete the ones a
  dialogue waits for. `Esc` quits, as `q` does.

### Changed

- `diavolo`: breaking: `Runner::take_outputs` replaces `Runner::take_arg_changes`. It returns
  the changes to args as `Output::ArgsChanged`, in order with the events.
- Breaking for code that matches every variant: `LineType`, `LineKind`, `DialogueLocation` and
  `ValidationErrorKind` of `diavolo-dialogue`, `View` and `Action` of `diavolo`, `PlayerEvent`,
  `Input` and `Error` of `diavolo-player`, and `DialogueCommand` of `bevy-diavolo` have new ones.
  `DialogueParts` has a new field, `events`.
- `diavolo-player`: a dialogue that fails sends the changes to args made before the failing
  line, before `Ended`.

### Fixed

- `diavolo-dialogue`: a line's `options` may be written before its `message` or `confirm` also
  when they hold `kind`, which was an error.

## 0.0.1 - 2026-12-27

The first release, for trying diavolo out. Any 0.0.x may break the Rust API and the dialogue
format.

### Added

- `diavolo-dialogue`: reads and checks dialogue files, and has their JSON Schema. The
  [format version](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#format-version)
  is `0.0`, a draft that changes without a new number.
- `diavolo`: the low-level engine, which runs dialogues and evaluates their JavaScript.
- `diavolo-player`: plays dialogues in a game or app.
- `bevy-diavolo`: a plugin that plays dialogues in Bevy 0.20.
- `diavolo-cli`: the `diavolo` command, which plays dialogue files in a terminal and prints
  their JSON Schema.
- `diavolo-tester`: the terminal UI of `diavolo-cli`.

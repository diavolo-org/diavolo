# Changelog

What changes for users of the diavolo crates, which share one version. The format is
[Keep a Changelog](https://keepachangelog.com/). How entries are written, and what must have
one, is in [CONTRIBUTING.md](CONTRIBUTING.md#changelog).

## Unreleased

## 0.0.1 - 2026-12-26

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

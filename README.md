# diavolo

A dialogue engine for games and apps, in Rust. Dialogues are written as YAML files, with JavaScript expressions for whatever depends on the state of the game, and diavolo plays them: it types messages, offers choices and tells the host what to show. How it looks is up to the host.

```yaml
params:
  gold: mut integer
nodes:
  main:
  - message: Welcome! You have ${gold}G.
  - id: menu
    choice:
      potion: A potion (30G)
      leave: Nothing today
  - if: lines.menu.selected === "potion" && gold >= 30
    call: buy
  - message: See you!
  buy:
    mutates: [gold]
    lines:
    - set: { gold: gold - 30 }
    - message: Here you are. ${gold}G left.
```

- **Lines** for messages, choices, confirms and selections with quantities, and for moving between nodes (`goto`, `call`, `return`, `exit`).
- **Typed params**: the host gives a dialogue its values, and is told when the dialogue changes them.
- **Few side effects**: only a `set` line changes anything, a node says which params it changes, and a seed decides the random numbers.
- **Checked when loaded**: mistakes are reported with their line and column, and a JSON Schema gives completion in editors.
- **Texts in several languages** in one file.
- **Time given by the host**: a dialogue pauses, slows down and is tested the way the game is.

The whole format is described in [diavolo-dialogue](crates/dialogue/README.md).

## Status

Early development: both the Rust API and the dialogue format may change in any way with each release before 0.1. What changed is in the [changelog](CHANGELOG.md).

## Installation

In a Bevy game:

```sh
cargo add bevy-diavolo
```

In any other game or app:

```sh
cargo add diavolo-player
```

## Try it

With [rustup](https://rustup.rs/) installed, in a clone of this repository, play a dialogue in the terminal:

```sh
cargo run -p diavolo-cli -- play crates/tester/examples/dialogues/example.dialogue.yml
```

Or in a window, with Bevy (on Linux this needs the system packages listed in [`ci.yml`](.github/workflows/ci.yml)):

```sh
cargo run -p bevy-diavolo --example ui --features examples
```

## Crates

| Crate | Use it to |
|---|---|
| [`bevy-diavolo`](crates/bevy-diavolo/README.md) | Play dialogues in a Bevy game |
| [`diavolo-player`](crates/player/README.md) | Play dialogues in any other game or app |
| [`diavolo-cli`](crates/cli/README.md) | Play dialogue files in a terminal, and print their JSON Schema |
| [`diavolo-dialogue`](crates/dialogue/README.md) | Read and check dialogue files; it also documents the format |
| [`diavolo`](crates/diavolo/README.md) | Build a player of your own: the low-level engine |
| [`diavolo-tester`](crates/tester/README.md) | Nothing directly: the terminal UI of `diavolo-cli` |
| [`face-tag`](crates/face-tag/README.md) | Name the facial expressions of characters; the names a message's `face_tag` takes. It does not depend on diavolo |

They share one version. What changes in each is in the [changelog](CHANGELOG.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

# diavolo-tester

The terminal UI in which `diavolo play` plays [diavolo](https://github.com/diavolo-org/diavolo) dialogue files.

This crate is a part of [`diavolo-cli`](https://github.com/diavolo-org/diavolo/tree/main/crates/cli), published because that one depends on it. To play dialogue files, use `diavolo-cli`; to play them in a UI of your own, use [`diavolo-player`](https://github.com/diavolo-org/diavolo/tree/main/crates/player). Its API follows what the command needs, and is expected to change.

- `App` draws a dialogue that a `Player` has started, and handles the keys.
- `CollectorLayer` is a `tracing` layer that keeps the logs in `LOG_COLLECTOR`, from which `App` shows them, since printing them would break the display.

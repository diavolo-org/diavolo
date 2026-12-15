#![doc = include_str!("../README.md")]

mod arg_value;
mod args_state;
mod boa_ctx;
mod clock;
mod data;
mod dialogue_ctx;
mod engine;
mod line_state;
mod runner;
mod state_machine;
mod store;
mod view;
mod visiting_states;

pub extern crate dialogue;
/// The crate of [`Config::language`]'s type, so that a host sets it without depending on the
/// same version of `language_tags` itself.
pub extern crate language_tags;

pub use arg_value::ArgValue;
pub use args_state::ArgChange;
pub use clock::Timestamp;
pub use dialogue::Dialogue;
pub use dialogue_ctx::DialogueCtx;
pub use engine::Engine;
pub use engine::config::{CharsPerSecond, Config, InvalidConfigValue, TypingConfig};
pub use runner::{Action, Runner};
pub use view::{Selectable, View};

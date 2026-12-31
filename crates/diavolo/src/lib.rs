#![doc = include_str!("../README.md")]

mod arg_value;
mod args_state;
mod boa_ctx;
mod call_stack;
mod clock;
mod data;
mod dialogue_ctx;
mod engine;
mod events;
mod files;
mod input_rules;
mod kept_value;
mod marked_text;
mod playback;
mod random;
mod runner;
mod saved;
mod store;
mod view;
mod visit;
mod visit_log;
mod wall_clock;

pub extern crate dialogue;
/// The crate of [`Config::language`]'s type, so that a host sets it without depending on the
/// same version of `language_tags` itself.
pub extern crate language_tags;
/// The crate of [`Actor::data`]'s type and of the errors in [`ActorsError`], so that a host
/// reads them without depending on the same version of `serde_json` itself.
pub extern crate serde_json;

pub use arg_value::{ArgValue, PathError, ValueError};
pub use args_state::{ArgChange, ArgError, ArgsError};
pub use call_stack::CallStackOverflow;
pub use clock::Timestamp;
pub use dialogue::Dialogue;
pub use dialogue_ctx::{
    Actor, ActorError, Actors, ActorsError, DialogueCtx, DialogueCtxBuilder, ViewActor,
};
pub use engine::Engine;
pub use engine::config::{CharsPerSecond, Config, InvalidConfigValue, TypingConfig};
pub use events::{EventId, EventResultError, Output, SentEvent};
pub use input_rules::InputRefusal;
pub use marked_text::{MarkedText, SpanKind, TextSpan};
pub use runner::{Action, Dispatched, Rejection, RunError, Runner, StartError};
pub use saved::{ResumeError, SaveError, SavedDialogue};
pub use view::{
    ChoiceItem, ChoiceView, ConfirmResponses, ConfirmView, InputView, Selectable, SelectionItem,
    SelectionView, View,
};
pub use visit::{SelectionError, TotalRange};
pub use wall_clock::{SystemClock, WallClock};

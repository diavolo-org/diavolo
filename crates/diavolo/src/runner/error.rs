//! What can go wrong when a dialogue starts, and when the player acts on it.
//!
//! Two kinds of failure are told apart:
//!
//! - A [`Rejection`] is an action that does not apply now, such as advancing while a message
//!   is still typing. It is part of normal play: nothing changes, and the host may ignore it.
//! - A [`RunError`] is the dialogue failing to run, such as a JavaScript exception or a `goto`
//!   to a line that does not exist. The dialogue cannot go on: the runner keeps the error and
//!   rejects every later action with [`Rejection::Failed`].

use super::MAX_LINES_WITHOUT_WAITING;
use crate::arg_value::PathError;
use crate::args_state::ArgsError;
use crate::boa_ctx::ScriptError;
use crate::call_stack::CallStackOverflow;
use crate::events::EventResultError;
use crate::visit::selection::SelectionError;
use dialogue::{
    ActorCount, EventName, GotoTarget, ItemKey, NodeKey, NodesError, ParamName, ParamPath,
    Qualified,
};

/// Why [`Runner::new`](super::Runner::new) could not start a dialogue.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StartError {
    /// The dialogue declares a number of actors other than the context gives.
    #[error("Dialogue expects {expected} actors, but DialogueCtx has {given} actors")]
    ActorCount {
        expected: ActorCount,
        given: ActorCount,
    },
    /// The dialogue has system messages, but the context does not allow them.
    #[error("Dialogue has system messages, but DialogueCtx does not allow them")]
    SystemMessagesRefused,
    /// The args of the context do not fit the dialogue's params.
    #[error(transparent)]
    Args(#[from] ArgsError),
    /// The dialogue's nodes cannot be started, e.g. `main` takes params.
    #[error(transparent)]
    Nodes(#[from] NodesError),
    /// The dialogue failed while running to the first line that waits for the player.
    #[error(transparent)]
    Run(#[from] RunError),
}

/// The dialogue failed to run: it cannot go on.
///
/// Holds only owned, thread-safe data: a JavaScript exception is kept as its message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RunError {
    /// JavaScript threw, e.g. a `ReferenceError`, or an `if` that is
    /// not a boolean.
    #[error("{0}")]
    Js(String),
    /// Too many lines ran without one waiting for the player: the dialogue may loop forever.
    #[error(
        "{MAX_LINES_WITHOUT_WAITING} lines ran without waiting for the player \
         (the last at {node}[{index}]{}): the dialogue may loop forever",
        in_file(file)
    )]
    NeverWaits {
        node: NodeKey,
        index: usize,
        /// The path of the imported file the node is in, `None` for the dialogue's own.
        file: Option<String>,
    },
    /// A `goto` target is not a line of the node it is in.
    #[error(
        "goto target '{target}' is not a line of node '{node}'{}",
        in_file(file)
    )]
    GotoTarget {
        target: GotoTarget,
        node: NodeKey,
        /// The path of the imported file the node is in, `None` for the dialogue's own.
        file: Option<String>,
    },
    /// A `call` target is not a node, of the file it is in or of one that file imports.
    #[error("call target '{0}' is not a node")]
    CallTarget(Qualified<NodeKey>),
    /// A `call` gives an arg that the called node has no param for.
    #[error("call of '{node}' gives arg '{arg}', which is not one of its params")]
    UnknownCallArg {
        node: Qualified<NodeKey>,
        arg: String,
    },
    /// A `call` gives no arg for a param of the called node.
    #[error("call of '{node}' gives no arg for its param '{param}'")]
    MissingCallArg {
        node: Qualified<NodeKey>,
        param: String,
    },
    /// A `call` names, by a template, a node that may change a param its caller does not have in
    /// its `mutates`. One that names it as it is was checked when the dialogue was parsed.
    #[error(
        "node '{caller}' calls '{node}', which may change '{param}', without saying so: \
         add it to the `mutates` of '{caller}' too"
    )]
    CallNotInMutates {
        node: Qualified<NodeKey>,
        caller: NodeKey,
        param: ParamName,
    },
    /// An arg of a `call` is not of its param's type.
    #[error("arg '{arg}' of the call of '{node}' {error}")]
    CallArgType {
        node: Qualified<NodeKey>,
        arg: String,
        error: Box<PathError>,
    },
    /// An arg of an `emit` or an `await` is not of its param's type.
    #[error("arg '{arg}' of event '{event}' {error}")]
    EventArgType {
        event: Qualified<EventName>,
        arg: String,
        error: Box<PathError>,
    },
    /// A `set` gives a param, or a value in one, a value that is not of its type.
    #[error("set of '{target}' {error}")]
    SetType {
        target: ParamPath,
        error: Box<PathError>,
    },
    /// A `set` names a value in something that is not there, such as `bag.potion.count` while
    /// `bag` has no `potion`.
    #[error("set of '{target}': there is no '{missing}' to set it in")]
    SetInMissing {
        target: ParamPath,
        missing: ParamPath,
    },
    /// Calls nested too deep, e.g. by a node calling itself endlessly.
    #[error(transparent)]
    CallStackOverflow(#[from] CallStackOverflow),
    /// An `exit` expression did not give an integer from 0 to 255.
    #[error(
        "an exit code must be an integer from 0 to 255, but '{expression}' evaluated to {value}"
    )]
    ExitCode { expression: String, value: String },
    /// An expression gave a value its line cannot use, e.g. choice items that are not an
    /// array, or a template that names no line or node.
    #[error("{0}")]
    InvalidValue(String),
}

/// ` in <path>`, for an error in an imported file.
pub(crate) fn in_file(file: &Option<String>) -> String {
    file.as_ref()
        .map_or_else(String::new, |path| format!(" in {path}"))
}

impl From<ScriptError> for RunError {
    fn from(error: ScriptError) -> Self {
        Self::Js(error.to_string())
    }
}

/// What [`Runner::dispatch`](super::Runner::dispatch) did with an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dispatched {
    /// The action was carried out.
    Accepted,
    /// The action does not apply now, and nothing changed.
    Rejected(Rejection),
}

impl Dispatched {
    pub fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted)
    }

    /// Why the action was rejected, `None` if it was accepted.
    pub fn rejection(&self) -> Option<&Rejection> {
        match self {
            Self::Accepted => None,
            Self::Rejected(rejection) => Some(rejection),
        }
    }
}

/// Why an action does not apply now. Nothing changed: the host may ignore it, or tell the
/// player (e.g. with a sound).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Rejection {
    /// The dialogue has ended.
    #[error("the dialogue has already ended with exit code {0}")]
    Terminated(u8),
    /// The dialogue failed earlier: see [`Runner::failure`](super::Runner::failure).
    #[error("the dialogue has failed")]
    Failed,
    /// No line is shown yet.
    #[error("no line is shown")]
    NothingShown,
    /// The action needs a message, but the line shown has none.
    #[error("no message is shown")]
    NoMessage,
    /// The action needs a confirm, but another line is shown.
    #[error("no confirm is shown")]
    NoConfirm,
    /// The action needs a choice, but another line is shown.
    #[error("no choice is shown")]
    NoChoice,
    /// The action needs a selection, but another line is shown.
    #[error("no selection is shown")]
    NoSelection,
    /// The action needs an input, but another line is shown.
    #[error("no input is shown")]
    NoInput,
    /// The line's message is still typing.
    #[error("the message is still typing")]
    Typing,
    /// The message has already been shown in full, so it cannot be skipped.
    #[error("the message has already been shown in full")]
    AlreadyCompleted,
    /// The confirm has not been answered, so the dialogue cannot advance.
    #[error("the confirm is not answered yet")]
    NotAnswered,
    /// The confirm has already been answered.
    #[error("the confirm is already answered")]
    AlreadyAnswered,
    /// No choice has been selected, so the dialogue cannot advance.
    #[error("no choice is selected yet")]
    NotSelected,
    /// A choice has already been selected.
    #[error("a choice is already selected")]
    AlreadySelected,
    /// The key is not one of the choice's items, or of one that is not shown.
    #[error("'{0}' is not one of the choice's items")]
    UnknownChoice(ItemKey),
    /// The item is shown, but cannot be selected.
    #[error("the choice's item '{0}' is not enabled")]
    DisabledChoice(ItemKey),
    /// The choice's time ran out, and its default was picked.
    #[error("the choice has expired")]
    Expired,
    /// The selection has not been committed, so the dialogue cannot advance.
    #[error("the selection is not committed yet")]
    NotCommitted,
    /// The input has not been answered, so the dialogue cannot advance.
    #[error("the input is not answered yet")]
    NotSubmitted,
    /// The selection refused the change or the commit.
    #[error(transparent)]
    Selection(#[from] SelectionError),
    /// The dialogue waits for the host to complete an event (an `await` line), not for the
    /// player.
    #[error("the dialogue is waiting for an event to be completed")]
    Awaiting,
    /// The dialogue waits for time to pass (a `wait` line), not for the player.
    #[error("the dialogue is waiting for time to pass")]
    Waiting,
    /// No node is open over a choice, so there is none to go back to.
    #[error("there is no choice to go back to")]
    NothingToCancel,
    /// The event has already been completed, or its line has sent another one since.
    #[error("the event is not one to complete any more")]
    UnknownEvent,
    /// The result an event is completed with is not the one it declares.
    #[error(transparent)]
    EventResult(#[from] EventResultError),
}

/// How an action handler ends without being carried out.
#[derive(Debug)]
pub(super) enum ActionError {
    Rejected(Rejection),
    Failed(RunError),
}

impl From<Rejection> for ActionError {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

impl From<SelectionError> for ActionError {
    fn from(error: SelectionError) -> Self {
        Self::Rejected(error.into())
    }
}

impl From<EventResultError> for ActionError {
    fn from(error: EventResultError) -> Self {
        Self::Rejected(error.into())
    }
}

impl From<RunError> for ActionError {
    fn from(error: RunError) -> Self {
        Self::Failed(error)
    }
}

impl From<ScriptError> for ActionError {
    fn from(error: ScriptError) -> Self {
        Self::Failed(error.into())
    }
}

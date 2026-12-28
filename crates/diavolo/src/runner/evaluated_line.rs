use crate::boa_ctx::{
    EvaluatedChoiceItem, EvaluatedChoiceTexts, EvaluatedResponse, EvaluatedTexts,
};
use crate::call_stack::CallParams;
use crate::events::EvaluatedEvent;
use crate::files::NodeId;
use crate::kept_value::KeptValue;
use crate::visit::EvaluatedInput;
use crate::visit::selection::SelectionBounds;
use dialogue::{GotoTarget, NodeKey, Qualified, Wait};

pub(crate) enum EvaluatedLine {
    Message(EvaluatedTexts),
    /// A choice's items that are shown, and its message.
    Choice(Vec<EvaluatedChoiceItem>, Option<EvaluatedTexts>),
    /// A selection's items and message, and its bounds as written.
    Selection(
        EvaluatedChoiceTexts,
        Option<EvaluatedTexts>,
        SelectionBounds,
    ),
    Confirm(EvaluatedTexts, Option<EvaluatedResponse>),
    Input(Box<EvaluatedInput>),
    /// The args are set already.
    Set,
    Compute(KeptValue),
    /// The target after evaluation, and the index it resolved to in the current node.
    Goto(GotoTarget, usize),
    /// The node to call, as written and as found, and the value each of its params gets.
    Call(Qualified<NodeKey>, NodeId, CallParams),
    /// The event to send, by an `emit` or an `await` line.
    Event(EvaluatedEvent),
    Wait(Wait),
    Return(KeptValue),
}

/// What the runner does after visiting a line.
pub(crate) enum Next {
    /// Waits for the player (a message, confirm, choice, selection or input), or for time to
    /// pass (a wait).
    Wait,
    /// Runs on to the next line: a set or a compute.
    RunOn,
    /// Jumps to this line of the current node, and runs it.
    Goto(usize),
    /// Calls the node with the params.
    Call(NodeId, CallParams),
    /// Sends the event, and waits for the host to complete it if it is awaited.
    Send(EvaluatedEvent),
    /// Ends the current call, returning the value.
    Return(KeptValue),
}

impl EvaluatedLine {
    /// What the runner does after visiting this line.
    pub(crate) fn next(&self) -> Next {
        match self {
            Self::Message(_)
            | Self::Choice(..)
            | Self::Selection(..)
            | Self::Confirm(..)
            | Self::Input(_)
            | Self::Wait(_) => Next::Wait,
            Self::Set | Self::Compute(_) => Next::RunOn,
            Self::Goto(_, line_index) => Next::Goto(*line_index),
            // The visit keeps the params as `args`, so the call gets its own copy.
            Self::Call(_, node, params) => Next::Call(node.clone(), params.clone()),
            // The visit keeps the args, so the host gets its own copy.
            Self::Event(event) => Next::Send(event.clone()),
            Self::Return(value) => Next::Return(value.clone()),
        }
    }

    pub(crate) fn into_message_or_panic(self) -> EvaluatedTexts {
        match self {
            EvaluatedLine::Message(texts) => texts,
            _ => panic!("Called into_message on non-Message EvaluatedLine"),
        }
    }

    pub(crate) fn into_choice_or_panic(self) -> (Vec<EvaluatedChoiceItem>, Option<EvaluatedTexts>) {
        match self {
            EvaluatedLine::Choice(items, texts) => (items, texts),
            _ => panic!("Called into_choice on non-Choice EvaluatedLine"),
        }
    }

    pub(crate) fn into_selection_or_panic(
        self,
    ) -> (
        EvaluatedChoiceTexts,
        Option<EvaluatedTexts>,
        SelectionBounds,
    ) {
        match self {
            EvaluatedLine::Selection(texts, message, bounds) => (texts, message, bounds),
            _ => panic!("Called into_selection on non-Selection EvaluatedLine"),
        }
    }

    pub(crate) fn into_confirm_or_panic(self) -> (EvaluatedTexts, Option<EvaluatedResponse>) {
        match self {
            EvaluatedLine::Confirm(texts, response_texts) => (texts, response_texts),
            _ => panic!("Called into_confirm on non-Confirm EvaluatedLine"),
        }
    }

    pub(crate) fn into_input_or_panic(self) -> EvaluatedInput {
        match self {
            EvaluatedLine::Input(input) => *input,
            _ => panic!("Called into_input on non-Input EvaluatedLine"),
        }
    }

    pub(crate) fn into_set_or_panic(self) {
        match self {
            EvaluatedLine::Set => {}
            _ => panic!("Called into_set on non-Set EvaluatedLine"),
        }
    }

    pub(crate) fn into_compute_or_panic(self) -> KeptValue {
        match self {
            EvaluatedLine::Compute(value) => value,
            _ => panic!("Called into_compute on non-Compute EvaluatedLine"),
        }
    }

    pub(crate) fn into_goto_or_panic(self) -> (GotoTarget, usize) {
        match self {
            EvaluatedLine::Goto(target, line_index) => (target, line_index),
            _ => panic!("Called into_goto on non-Goto EvaluatedLine"),
        }
    }

    pub(crate) fn into_call_or_panic(self) -> (Qualified<NodeKey>, CallParams) {
        match self {
            EvaluatedLine::Call(target, _, args) => (target, args),
            _ => panic!("Called into_call on non-Call EvaluatedLine"),
        }
    }

    pub(crate) fn into_event_or_panic(self) -> EvaluatedEvent {
        match self {
            EvaluatedLine::Event(event) => event,
            _ => panic!("Called into_event on non-Event EvaluatedLine"),
        }
    }

    pub(crate) fn into_wait_or_panic(self) -> Wait {
        match self {
            EvaluatedLine::Wait(wait) => wait,
            _ => panic!("Called into_wait on non-Wait EvaluatedLine"),
        }
    }

    pub(crate) fn into_return_or_panic(self) -> KeptValue {
        match self {
            EvaluatedLine::Return(value) => value,
            _ => panic!("Called into_return on non-Return EvaluatedLine"),
        }
    }
}

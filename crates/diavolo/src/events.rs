//! What the dialogue tells the host while it runs, in the order it happens: the events its
//! `emit` and `await` lines send, and the changes to its `mut` args.
//!
//! As with the args' changes, this is pull-based: lines only run inside `Runner` calls, so the
//! host collects what they sent afterwards, with [`Runner::take_outputs`](crate::Runner::take_outputs).

use super::arg_value::{ArgValue, PathError};
use super::args_state::ArgChange;
use super::call_stack::cursor::Cursor;
use super::call_stack::{CallParams, FrameId};
use super::files::FileId;
use dialogue::{Event, EventName, ParamType, Qualified, TypeScope};

/// Identifies one event sent by a runner. Each event it sends gets a new one, also when the
/// same line sends again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventId(u64);

impl EventId {
    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

/// What the dialogue tells the host, from [`Runner::take_outputs`](crate::Runner::take_outputs).
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// The dialogue changed `mut` args. Never empty, with at most one change per arg, in the
    /// order they were first changed: several changes with no event between them come as one.
    ArgsChanged(Vec<ArgChange>),
    /// An `emit` or an `await` line sent an event.
    Event(SentEvent),
}

/// An event an `emit` or an `await` line sent to the host.
///
/// The host completes it, once it has done what was asked, with
/// [`Action::Complete`](crate::Action::Complete).
#[derive(Debug, Clone, PartialEq)]
pub struct SentEvent {
    pub id: EventId,
    pub name: EventName,
    /// The value each param of the event got, in the order it declares them.
    pub args: Vec<(String, ArgValue)>,
    /// Whether the dialogue waits until the event is completed (sent by an `await` line).
    pub awaited: bool,
    /// The type of the result the event is completed with, `None` for one without a result. A
    /// record type has the name the file that declares the event gives it.
    pub result: Option<ParamType>,
}

impl SentEvent {
    /// The value of the param named `name`.
    pub fn arg(&self, name: &str) -> Option<&ArgValue> {
        self.args
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }
}

/// Why an event cannot be completed with a result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EventResultError {
    /// The event declares a result, but none is given.
    #[error("event '{event}' has a result of type {expected}, but none is given")]
    Missing {
        event: EventName,
        expected: ParamType,
    },
    /// A result is given, but the event declares none.
    #[error("event '{0}' has no result, but one is given")]
    Undeclared(EventName),
    /// The result is not of the type the event declares.
    #[error("result of event '{event}' {error}")]
    Type {
        event: EventName,
        error: Box<PathError>,
    },
}

/// An event not completed yet.
#[derive(Debug, Clone)]
pub(crate) struct PendingEvent {
    pub(crate) sent: SentEvent,
    /// The file of the line that sent it.
    pub(crate) file: FileId,
    /// What the line calls it.
    pub(crate) name: Qualified<EventName>,
    /// What the type of the result names.
    types: TypeScope,
    /// `None` only for one of a resumed dialogue, whose call had ended when it was saved.
    pub(crate) sender: Option<Sender>,
}

/// The visit that sent an event.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sender {
    pub cursor: Cursor,
    /// The call that made the visit, whose latest to the line it is while the event is pending.
    pub frame: FrameId,
}

impl PendingEvent {
    /// The event `id` of a dialogue that goes on, declared as `event` in a file whose types are
    /// `types`.
    pub(crate) fn resumed(
        id: u64,
        file: FileId,
        name: Qualified<EventName>,
        (event, types): (&Event, &TypeScope),
        args: Vec<(String, ArgValue)>,
        sender: Option<Sender>,
        awaited: bool,
    ) -> Self {
        Self {
            sent: SentEvent {
                id: EventId(id),
                name: name.name.clone(),
                args,
                awaited,
                result: event.result().cloned(),
            },
            file,
            name,
            types: types.clone(),
            sender,
        }
    }

    /// Checks the result the host gives against the one the event declares.
    pub(crate) fn check_result(
        &self,
        result: Option<&serde_json::Value>,
    ) -> Result<Option<ArgValue>, EventResultError> {
        match (&self.sent.result, result) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err(EventResultError::Undeclared(self.sent.name.clone())),
            (Some(expected), None) => Err(EventResultError::Missing {
                event: self.sent.name.clone(),
                expected: expected.clone(),
            }),
            (Some(ty), Some(value)) => ArgValue::from_json(value, ty, &self.types)
                .map(Some)
                .map_err(|error| EventResultError::Type {
                    event: self.sent.name.clone(),
                    error: Box::new(error),
                }),
        }
    }
}

/// An `emit` or an `await` line, evaluated: the event it sends.
#[derive(Debug, Clone)]
pub(crate) struct EvaluatedEvent {
    pub name: Qualified<EventName>,
    pub args: CallParams,
    pub awaited: bool,
    pub result: Option<ParamType>,
    /// What the type of the result names.
    pub types: TypeScope,
}

/// The events sent, until the host has taken and completed them.
#[derive(Debug, Default)]
pub(crate) struct EventsState {
    /// The id the next event gets.
    next_id: u64,
    pending: Vec<PendingEvent>,
    /// What the host has not taken yet, but for the args' changes since the last event, which
    /// the args keep.
    outputs: Vec<Output>,
}

impl EventsState {
    /// Sends `event`, of the latest visit to the line at `cursor` by `frame`, after `changes`,
    /// which the args made before it.
    ///
    /// The event the line sent before in the same call is no longer pending: no line can see
    /// its visit any more. One it sent in another call can still be seen there, when a node
    /// calls itself.
    pub(crate) fn send(
        &mut self,
        event: EvaluatedEvent,
        cursor: Cursor,
        frame: FrameId,
        changes: Vec<ArgChange>,
    ) {
        let id = EventId(self.next_id);
        self.next_id += 1;
        let EvaluatedEvent {
            name,
            args,
            awaited,
            result,
            types,
        } = event;

        let sent = SentEvent {
            id,
            // The host does not see what the import is called in the file.
            name: name.name.clone(),
            args: (args.into_iter())
                .map(|(name, value)| (name.into(), value))
                .collect(),
            awaited,
            result,
        };
        let file = cursor.node.file;
        let sender = Some(Sender { cursor, frame });

        self.pending.retain(|pending| pending.sender != sender);
        self.pending.push(PendingEvent {
            sent: sent.clone(),
            file,
            name,
            types,
            sender,
        });

        if !changes.is_empty() {
            self.outputs.push(Output::ArgsChanged(changes));
        }
        self.outputs.push(Output::Event(sent));
    }

    /// The events not completed yet, in the order they were sent.
    pub(crate) fn all_pending(&self) -> &[PendingEvent] {
        &self.pending
    }

    /// Whether the host has not taken all the events sent, and the changes before them.
    pub(crate) fn has_outputs(&self) -> bool {
        !self.outputs.is_empty()
    }

    /// The id the next event gets, as a number.
    pub(crate) fn next_id(&self) -> u64 {
        self.next_id
    }

    /// The events of a dialogue that goes on: `pending`, in the order they were sent.
    pub(crate) fn resumed(next_id: u64, pending: Vec<PendingEvent>) -> Self {
        Self {
            next_id,
            pending,
            outputs: Vec::new(),
        }
    }

    pub(crate) fn pending(&self, id: EventId) -> Option<&PendingEvent> {
        self.pending.iter().find(|pending| pending.sent.id == id)
    }

    /// Removes the event `id`, once it is completed.
    pub(crate) fn remove(&mut self, id: EventId) {
        self.pending.retain(|pending| pending.sent.id != id);
    }

    /// Returns the outputs since the last call, followed by `changes`, made after them.
    pub(crate) fn take_outputs(&mut self, changes: Vec<ArgChange>) -> Vec<Output> {
        let mut outputs = std::mem::take(&mut self.outputs);
        if !changes.is_empty() {
            outputs.push(Output::ArgsChanged(changes));
        }
        outputs
    }

    /// Drops the changes of the args in `values` that the host has not taken yet: it has just
    /// set them itself, so it must not take an older value for a new one.
    pub(crate) fn forget_changes(&mut self, values: &serde_json::Value) {
        self.outputs.retain_mut(|output| match output {
            Output::ArgsChanged(changes) => {
                changes.retain(|change| values.get(&change.key).is_none());
                !changes.is_empty()
            }
            Output::Event(_) => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Dialogue, DialogueCtx, Dispatched, Engine, Rejection, RunError, Runner};
    use crate::{StartError, View};
    use serde_json::{Value, json};
    use std::time::Duration;

    fn try_start(dialogue: &str, args: &str) -> Result<Runner, StartError> {
        let dialogue: Dialogue = dialogue.parse().unwrap_or_else(|e| panic!("{e}"));
        let ctx = DialogueCtx::builder().args(Some(args)).unwrap().build();
        Runner::new(Engine::default(), dialogue, ctx)
    }

    /// Starts a dialogue of `lines` (without indentation) in `main`, with some events.
    #[track_caller]
    fn start(lines: &str) -> Runner {
        let lines: String = lines.trim().lines().map(|l| format!("  {l}\n")).collect();
        let dialogue = format!(
            "types:\n  Loot: {{ gold: integer }}\n\
             params:\n  gold: mut integer\n\
             events:\n  walk: {{ params: {{ to: string, speed: number }} }}\n  \
             fade: {{}}\n  \
             battle: {{ result: string }}\n  \
             loot: {{ result: Loot }}\n\
             nodes:\n  main:\n{lines}"
        );
        try_start(&dialogue, r#"{"gold": 0}"#).unwrap_or_else(|e| panic!("{e}"))
    }

    fn events(runner: &mut Runner) -> Vec<SentEvent> {
        let only_event = |output| match output {
            Output::Event(event) => Some(event),
            Output::ArgsChanged(_) => None,
        };
        runner
            .take_outputs()
            .into_iter()
            .filter_map(only_event)
            .collect()
    }

    /// The only event sent since the last outputs were taken.
    #[track_caller]
    fn event(runner: &mut Runner) -> SentEvent {
        let [event] = <[_; 1]>::try_from(events(runner)).expect("one event");
        event
    }

    fn complete(runner: &mut Runner, id: EventId, result: Option<Value>) -> Dispatched {
        runner
            .dispatch(Action::Complete { id, result })
            .unwrap_or_else(|e| panic!("{e}"))
    }

    #[track_caller]
    fn assert_message(runner: &mut Runner, expected: &str) {
        runner.update_view();
        runner.dispatch(Action::Skip).unwrap();
        runner.update_view();
        assert_eq!(runner.view().message(), Some(expected));
    }

    fn advance(runner: &mut Runner) {
        runner.dispatch(Action::Skip).unwrap();
        runner.dispatch(Action::Advance).unwrap();
    }

    #[test]
    fn emit_goes_on_at_once() {
        let mut runner = start(
            "- emit: walk\n  args:\n    speed: 1 + 1\n    to: '\"door\"'\n- emit: fade\n- message: hi",
        );
        let [walk, fade] = <[_; 2]>::try_from(events(&mut runner)).unwrap();
        assert_eq!(walk.name, "walk");
        assert!(!walk.awaited);
        assert_eq!(walk.result, None);
        // In the order the event declares its params, and of their types.
        assert_eq!(
            walk.args,
            [
                ("to".to_owned(), ArgValue::from("door")),
                ("speed".to_owned(), ArgValue::from(2.0)),
            ]
        );
        assert_eq!(walk.arg("to"), Some(&ArgValue::from("door")));
        assert_eq!(walk.arg("from"), None);
        assert_eq!(fade.name, "fade");
        assert_ne!(walk.id, fade.id);
        assert_message(&mut runner, "hi");
        assert!(runner.take_outputs().is_empty());
    }

    #[test]
    fn await_waits_for_the_result() {
        let mut runner = start(
            "- id: fight\n  await: battle\n- message: '${lines.fight.result} ${prev.completed} ${Temporal.Now.instant().epochMilliseconds - prev.completed_at.epochMilliseconds}'",
        );
        let sent = event(&mut runner);
        assert!(sent.awaited);
        assert_eq!(sent.result, Some(ParamType::String));

        runner.update_view();
        let waiting = View::Await {
            event: "battle".parse().unwrap(),
        };
        assert_eq!(runner.view(), &waiting);
        assert!(!runner.is_terminated());

        // The player cannot get past it, but can hold or release fast forward.
        for (action, expected) in [
            (Action::Advance, Rejection::Awaiting),
            (Action::Skip, Rejection::NoMessage),
            (Action::Confirm(true), Rejection::NoConfirm),
            (Action::Commit, Rejection::NoSelection),
        ] {
            let rejected = runner.dispatch(action).unwrap();
            assert_eq!(rejected, Dispatched::Rejected(expected));
        }
        for _ in 0..2 {
            let toggled = runner.dispatch(Action::ToggleFastForward).unwrap();
            assert!(toggled.is_accepted());
        }

        // The dialogue's time goes on.
        runner.advance_time(Duration::from_secs(3)).unwrap();
        runner.update_view();
        assert_eq!(runner.view(), &waiting);

        assert!(complete(&mut runner, sent.id, Some(json!("win"))).is_accepted());
        assert_message(&mut runner, "win true 0");
    }

    #[test]
    fn a_result_must_be_the_declared_one() {
        let mut runner = start("- await: loot\n- message: '${prev.result.gold}'\n- await: fade");
        let loot = event(&mut runner);
        for (result, expected) in [
            (
                None,
                "event 'loot' has a result of type Loot, but none is given",
            ),
            (
                Some(json!({"gold": "1"})),
                "result of event 'loot' at .gold expects a safe integer, got \"1\"",
            ),
            (
                Some(Value::Null),
                "result of event 'loot' expects an object, got null",
            ),
        ] {
            let rejected = complete(&mut runner, loot.id, result);
            let rejection = rejected.rejection().expect("rejected").to_string();
            assert_eq!(rejection, expected);
        }
        // It still waits, and can be completed.
        assert!(complete(&mut runner, loot.id, Some(json!({"gold": 5}))).is_accepted());
        assert_message(&mut runner, "5");

        advance(&mut runner);
        let fade = event(&mut runner);
        let rejected = complete(&mut runner, fade.id, Some(json!(1)));
        assert_eq!(
            rejected.rejection().unwrap().to_string(),
            "event 'fade' has no result, but one is given"
        );
        assert!(complete(&mut runner, fade.id, None).is_accepted());
        assert!(runner.is_terminated());
        assert_eq!(
            complete(&mut runner, fade.id, None),
            Dispatched::Rejected(Rejection::Terminated(0))
        );
    }

    #[test]
    fn an_emitted_event_can_be_looked_at_later() {
        let show = "'${lines.fight.completed} ${lines.fight.completed_at === undefined} ${lines.fight.completed ? lines.fight.result : \"?\"}'";
        let mut runner = start(&format!(
            "- message: {show}\n- id: fight\n  emit: battle\n- message: {show}\n- message: {show}"
        ));
        // Before the line has sent anything, there is no result to wait for.
        assert_message(&mut runner, "false true ?");
        advance(&mut runner);
        let sent = event(&mut runner);
        assert_message(&mut runner, "false true ?");

        // Completing it changes neither the line nor the message shown.
        assert!(complete(&mut runner, sent.id, Some(json!("win"))).is_accepted());
        assert_eq!(
            complete(&mut runner, sent.id, Some(json!("lose"))),
            Dispatched::Rejected(Rejection::UnknownEvent)
        );
        assert_message(&mut runner, "false true ?");
        advance(&mut runner);
        assert_message(&mut runner, "true false win");
    }

    #[test]
    fn a_result_is_an_error_before_it_is_there() {
        let mut runner =
            start("- emit: battle\n- message: hi\n- id: x\n  compute: lines[0].result");
        runner.update_view();
        runner.dispatch(Action::Skip).unwrap();
        let error = runner.dispatch(Action::Advance).unwrap_err();
        assert!(matches!(&error, RunError::Js(_)), "{error:?}");
        assert!(
            error
                .to_string()
                .contains("result of event 'battle' is not available before"),
            "{error}"
        );

        // Not before the line has sent one, nor for an event that has none once completed.
        let mut runner = start(
            "- if: lines[1].result !== undefined\n  exit: 1\n- await: fade\n- exit: 'prev.result === undefined ? 0 : 2'",
        );
        let sent = event(&mut runner);
        complete(&mut runner, sent.id, None);
        assert_eq!(runner.exit_code(), Some(0));
    }

    #[test]
    fn only_the_last_event_of_a_line_is_completed() {
        let mut runner = start(
            "- id: fight\n  emit: battle\n- message: '${self.entered_count} ${lines.fight.completed}'\n- if: lines[1].visited_count < 3\n  goto: 0",
        );
        let first = event(&mut runner);
        assert!(complete(&mut runner, first.id, Some(json!("win"))).is_accepted());
        advance(&mut runner);
        let second = event(&mut runner);
        // Sent again, so it is not completed any more.
        assert_message(&mut runner, "2 false");
        advance(&mut runner);
        let third = event(&mut runner);
        assert_eq!(
            complete(&mut runner, second.id, Some(json!("win"))),
            Dispatched::Rejected(Rejection::UnknownEvent)
        );
        assert!(complete(&mut runner, third.id, Some(json!("win"))).is_accepted());
    }

    /// A node that calls itself sends from the same line in a nested call: each call sees its
    /// own event.
    #[test]
    fn calls_of_one_node_have_their_own_events() {
        let mut runner = try_start(
            "events:\n  ask: { result: integer }\n\
             nodes:\n  main:\n  - call: f\n    args: { n: 1 }\n  - message: '${prev.returned}'\n  \
             f:\n    params: { n: integer }\n    lines:\n    - id: asked\n      emit: ask\n    \
             - if: params.n > 0\n      call: f\n      args: { n: params.n - 1 }\n    \
             - message: '${lines.asked.completed ? lines.asked.result : \"?\"}'\n    - return: lines.asked.result\n",
            "{}",
        )
        .unwrap();
        let [outer, inner] = <[_; 2]>::try_from(events(&mut runner)).unwrap();
        assert!(complete(&mut runner, outer.id, Some(json!(1))).is_accepted());
        assert_message(&mut runner, "?");
        assert!(complete(&mut runner, inner.id, Some(json!(2))).is_accepted());
        advance(&mut runner);
        assert_message(&mut runner, "1");
    }

    /// The host sees the args as they were when an event was sent.
    #[test]
    fn changes_and_events_come_in_order() {
        let mut runner = start(
            "- set: { gold: 1 }\n- set: { gold: 2 }\n- emit: fade\n- set: { gold: 3 }\n- await: battle\n- set: { gold: 4 }\n- message: hi",
        );
        let outputs = runner.take_outputs();
        let summary: Vec<String> = outputs
            .iter()
            .map(|output| match output {
                Output::ArgsChanged(changes) => changes
                    .iter()
                    .map(|c| format!("{} {}->{}", c.key, c.old, c.new))
                    .collect(),
                Output::Event(event) => event.name.to_string(),
            })
            .collect();
        assert_eq!(summary, ["gold 0->2", "fade", "gold 2->3", "battle"]);
        assert!(runner.take_outputs().is_empty());

        let Some(Output::Event(battle)) = outputs.last() else {
            unreachable!()
        };
        complete(&mut runner, battle.id, Some(json!("win")));
        assert!(matches!(
            runner.take_outputs().as_slice(),
            [Output::ArgsChanged(changes)] if changes.len() == 1
        ));
    }

    /// A value the host sets overrides the changes it has not taken yet, before an event too.
    #[test]
    fn args_the_host_sets_are_not_reported() {
        let mut runner = start("- set: { gold: 1 }\n- emit: fade\n- message: hi");
        runner.set_args(r#"{"gold": 9}"#).unwrap();
        assert!(matches!(
            runner.take_outputs().as_slice(),
            [Output::Event(_)]
        ));
    }

    #[test]
    fn args_of_an_event_are_checked_when_it_is_sent() {
        let dialogue = "events:\n  walk: { params: { to: string } }\n\
             nodes:\n  main:\n  - emit: walk\n    args: { to: 1 }\n";
        let error = try_start(dialogue, "{}").err().unwrap();
        assert_eq!(
            error.to_string(),
            "arg 'to' of event 'walk' expects a string, got number"
        );
    }

    /// Waiting for the host counts as waiting, but looking at `completed` in a loop does not.
    #[test]
    fn a_loop_until_completed_is_stopped() {
        let error = try_start(
            "events:\n  fade: {}\nnodes:\n  main:\n  - emit: fade\n  - if: '!lines[0].completed'\n    goto: 1\n",
            "{}",
        )
        .err()
        .unwrap();
        assert!(matches!(
            error,
            StartError::Run(RunError::NeverWaits { .. })
        ));
    }
}

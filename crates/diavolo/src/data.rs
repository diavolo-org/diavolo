use super::args_state::ArgsState;
use super::clock::Clock;
use super::dialogue_ctx::DialogueCtx;
use super::line_state::*;
use super::runner::EvaluatedLine;
use super::state_machine::StateMachine;
use super::view::View;
use super::visiting_states::{LineVisits, VisitingStates};

use dialogue::{NodeKey, Nodes};

#[derive(Debug, Default)]
pub(crate) struct Data {
    pub(crate) dialogue_ctx: DialogueCtx,
    pub(crate) state_machine: StateMachine,
    pub(crate) visiting_states: VisitingStates,
    pub(crate) exit_code: Option<u8>,
    pub(crate) args: ArgsState,
    pub(crate) clock: Clock,
}

impl Data {
    pub(crate) fn with_ctx(dialogue_ctx: DialogueCtx) -> Self {
        Self {
            dialogue_ctx,
            ..Default::default()
        }
    }

    /// Jumps to the line the last visited `goto` resolved to.
    pub(crate) fn goto(&mut self) {
        let line_index = self.visiting_state_or_panic::<GotoState>().line_index;
        self.state_machine.goto(line_index);
    }

    /// Starts `main`, or the node the current `call` line's last visit evaluated to.
    pub(crate) fn call(&mut self, nodes: &Nodes) {
        let (node_key, caller_visit) = if self.state_machine.call_stack.is_empty() {
            (NodeKey::main(), None)
        } else {
            let visits = self
                .visiting_states
                .line_states::<CallState>(self.state_machine.cursor())
                .expect("The current line should be a call line");
            let caller = visits.last().expect("The call line should have been visited");
            (caller.target().clone(), Some(visits.len() - 1))
        };
        let node = nodes
            .get(&node_key)
            .expect(format!("Node {:?} does not exist", node_key).as_str());
        self.state_machine.call(node_key.clone(), caller_visit);
        self.visiting_states.ensure_node(node_key, node);
    }

    pub(crate) fn ret(&mut self) {
        let value = self
            .visiting_state::<ReturnState>()
            .map(|r| &r.value)
            .cloned()
            .unwrap_or_default();
        let frame = self
            .state_machine
            .call_stack
            .pop()
            .expect("A node should be running to return from");
        // Not the call line's last visit: a node calling itself visits it again before the
        // outer call returns.
        if let Some(caller_visit) = frame.caller_visit {
            let now = self.clock.now();
            self.visiting_states
                .line_states_mut::<CallState>(self.state_machine.cursor())
                .and_then(|visits| visits.get_mut(caller_visit))
                .expect("The caller's call visit should exist")
                .ret(value, now);
        }
    }

    pub(crate) fn exit(&mut self, code: u8) {
        self.exit_code = Some(code);
        self.state_machine.call_stack.clear();
    }

    pub(crate) fn visit_line(&mut self, evaluated_line: EvaluatedLine) {
        self.visiting_states.visit_line(
            self.state_machine.cursor(),
            self.state_machine.is_fast_forward(),
            evaluated_line,
            self.clock.now(),
        )
    }

    pub(crate) fn line_visits_or_panic(&self) -> &LineVisits {
        self.visiting_states
            .line_visits(self.state_machine.current_node_key())
            .expect("Line visits should exist for the current node key")
    }

    pub(crate) fn complete_message_or_panic(&mut self, view: &View) {
        use super::line_state::{ChoiceState, MessageState};
        let now = self.clock.now();
        match view {
            View::Message(_) => {
                self.visiting_state_mut_or_panic::<MessageState>()
                    .complete(now);
            }
            View::Confirm(_) => {
                self.visiting_state_mut_or_panic::<ConfirmState>()
                    .message_state
                    .complete(now);
            }
            View::Choice(_) => {
                self.visiting_state_mut_or_panic::<ChoiceState>()
                    .complete_message_or_panic(now);
            }
            _ => panic!("No message to complete in the current view"),
        }
    }

    pub(crate) fn visiting_state<T: LineState>(&self) -> Option<&T> {
        self.visiting_states
            .visiting_state::<T>(self.state_machine.cursor())
    }

    pub(crate) fn visiting_state_or_panic<T: LineState>(&self) -> &T {
        self.visiting_state::<T>().unwrap()
    }

    pub(crate) fn visiting_state_mut<T: LineState>(&mut self) -> Option<&mut T> {
        self.visiting_states
            .visiting_state_mut::<T>(self.state_machine.cursor())
    }

    pub(crate) fn visiting_state_mut_or_panic<T: LineState>(&mut self) -> &mut T {
        self.visiting_state_mut::<T>().unwrap()
    }
}

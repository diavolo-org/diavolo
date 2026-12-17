use super::args_state::ArgsState;
use super::clock::Clock;
use super::dialogue_ctx::DialogueCtx;
use super::line_state::*;
use super::runner::EvaluatedLine;
use super::state_machine::StateMachine;
use super::state_machine::call_stack::{CallParams, CallSite};
use super::view::View;
use super::visiting_states::{LineVisits, VisitingStates};

use boa_engine::JsValue;
use dialogue::{NodeKey, Nodes};

#[derive(Debug, Default)]
pub(crate) struct Data {
    pub(crate) dialogue_ctx: DialogueCtx,
    pub(crate) state_machine: StateMachine,
    pub(crate) visiting_states: VisitingStates,
    pub(crate) exit_code: Option<u8>,
    pub(crate) args: ArgsState,
    pub(crate) clock: Clock,
    /// Whether a line's `if` is being evaluated: the line has not been entered yet.
    pub(crate) evaluating_if: bool,
}

impl Data {
    pub(crate) fn with_ctx(dialogue_ctx: DialogueCtx) -> Self {
        Self {
            dialogue_ctx,
            ..Default::default()
        }
    }

    /// Jumps to `line_index` in the current node.
    pub(crate) fn goto(&mut self, line_index: usize) {
        self.state_machine.call_stack.goto(line_index);
    }

    /// Starts `main`, before any node is running.
    pub(crate) fn start_main(&mut self, nodes: &Nodes) -> Result<(), Box<dyn std::error::Error>> {
        debug_assert!(
            self.state_machine.call_stack.is_empty(),
            "main is already running"
        );
        // Parsing refuses it, but nodes changed by hand may not have been checked again.
        if !nodes.main().params().is_empty() {
            return Err(dialogue::NodesError::MainHasParams.into());
        }
        self.enter(NodeKey::main(), None, CallParams::new(), nodes)
    }

    /// Calls `target` with `params` from the current `call` line, whose visit has index
    /// `visit_index`.
    pub(crate) fn call(
        &mut self,
        target: NodeKey,
        params: CallParams,
        visit_index: usize,
        nodes: &Nodes,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let call_site = CallSite {
            cursor: self.state_machine.call_stack.cursor().clone(),
            visit_index,
        };
        self.enter(target, Some(call_site), params, nodes)
    }

    fn enter(
        &mut self,
        node_key: NodeKey,
        call_site: Option<CallSite>,
        params: CallParams,
        nodes: &Nodes,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let node = nodes
            .get(&node_key)
            .ok_or_else(|| format!("node '{node_key}' does not exist"))?;
        self.state_machine
            .call_stack
            .call(node_key.clone(), call_site, params)?;
        self.visiting_states.ensure_node(node_key, node);
        Ok(())
    }

    /// Ends the current call, giving `value` to the `call` visit that made it.
    pub(crate) fn ret(&mut self, value: JsValue) {
        let frame = self
            .state_machine
            .call_stack
            .pop()
            .expect("A node should be running to return from");
        // `main` started by the runner has no caller to return to.
        let Some(call_site) = frame.call_site else {
            return;
        };
        let now = self.clock.now();
        self.visiting_states
            .line_states_mut::<CallState>(&call_site.cursor)
            .and_then(|states| states.get_mut(call_site.visit_index))
            .expect("The call site should be a visit of a call line")
            .ret(value, now);
    }

    pub(crate) fn exit(&mut self, code: u8) {
        self.exit_code = Some(code);
        self.state_machine.call_stack.clear();
    }

    /// Records the current line's visit, returning its index among the line's visits.
    pub(crate) fn visit_line(&mut self, evaluated_line: EvaluatedLine) -> Option<usize> {
        self.visiting_states.visit_line(
            self.state_machine.call_stack.cursor(),
            self.state_machine.call_stack.current_frame_id(),
            self.state_machine.is_fast_forward(),
            evaluated_line,
            self.clock.now(),
        )
    }

    pub(crate) fn line_visits_or_panic(&self) -> &LineVisits {
        self.visiting_states
            .line_visits(self.state_machine.call_stack.current_node_key())
            .expect("Line visits should exist for the current node key")
    }

    pub(crate) fn complete_message_or_panic(&mut self, view: &View) {
        use super::line_state::{ChoiceState, MessageState, SelectionState};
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
                    .message_mut()
                    .try_complete(now)
                    .expect("The choice should have a message to complete");
            }
            View::Selection(_) => {
                self.visiting_state_mut_or_panic::<SelectionState>()
                    .message_mut()
                    .try_complete(now)
                    .expect("The selection should have a message to complete");
            }
            _ => panic!("No message to complete in the current view"),
        }
    }

    /// The current line's visit by the current frame (or, if it has made none, the latest
    /// one before it was called).
    pub(crate) fn visiting_state<T: LineState>(&self) -> Option<&T> {
        self.visiting_states.visiting_state::<T>(
            self.state_machine.call_stack.cursor(),
            self.state_machine.call_stack.current_frame_id(),
        )
    }

    pub(crate) fn visiting_state_or_panic<T: LineState>(&self) -> &T {
        self.visiting_state::<T>().unwrap()
    }

    /// See [`visiting_state`](Self::visiting_state).
    pub(crate) fn visiting_state_mut<T: LineState>(&mut self) -> Option<&mut T> {
        let frame = self.state_machine.call_stack.current_frame_id();
        self.visiting_states
            .visiting_state_mut::<T>(self.state_machine.call_stack.cursor(), frame)
    }

    pub(crate) fn visiting_state_mut_or_panic<T: LineState>(&mut self) -> &mut T {
        self.visiting_state_mut::<T>().unwrap()
    }
}

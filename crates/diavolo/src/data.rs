use super::args_state::ArgsState;
use super::call_stack::{CallParams, CallSite, CallStack, Caller};
use super::clock::Clock;
use super::dialogue_ctx::DialogueCtx;
use super::events::{EvaluatedEvent, EventsState, Output};
use super::files::{Files, NodeId};
use super::kept_value::KeptValue;
use super::playback::Playback;
use super::runner::{EvaluatedLine, RunError, StartError};
use super::visit::*;
use super::visit_log::{NodeVisits, ShownVisit, VisitLog};

use dialogue::{Line, LineIf, LineType, Node};

#[derive(Debug)]
pub(crate) struct Data {
    pub(crate) dialogue_ctx: DialogueCtx,
    /// Where the dialogue is: the called nodes, each with the line it runs.
    pub(crate) call_stack: CallStack,
    pub(crate) playback: Playback,
    pub(crate) visit_log: VisitLog,
    pub(crate) exit_code: Option<u8>,
    pub(crate) args: ArgsState,
    pub(crate) events: EventsState,
    pub(crate) clock: Clock,
    /// What of the current line JavaScript is evaluated for.
    pub(crate) evaluating: Evaluating,
}

/// What of the current line is evaluated, which tells whether the line has been entered and
/// whether its visit is recorded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Evaluating {
    /// Its `if`: the line has not been entered yet.
    If,
    /// The line itself: it is being entered, and its visit is recorded afterwards.
    #[default]
    Line,
    /// What is evaluated on the player's answer, its `valid` or the args a choice's item calls
    /// a node with: its visit is recorded already.
    Answered,
}

/// A dialogue with no actor nor arg, started at the Unix epoch.
#[cfg(test)]
impl Default for Data {
    fn default() -> Self {
        Self::new(DialogueCtx::default(), Clock::default())
    }
}

impl Data {
    pub(crate) fn new(dialogue_ctx: DialogueCtx, clock: Clock) -> Self {
        Self {
            dialogue_ctx,
            call_stack: CallStack::default(),
            playback: Playback::default(),
            visit_log: VisitLog::default(),
            exit_code: None,
            args: ArgsState::default(),
            events: EventsState::default(),
            clock,
            evaluating: Evaluating::default(),
        }
    }

    /// Jumps to `line_index` in the current node.
    pub(crate) fn goto(&mut self, line_index: usize) {
        self.call_stack.goto(line_index);
    }

    /// Starts `main`, before any node is running.
    pub(crate) fn start_main(&mut self, files: &Files) -> Result<(), StartError> {
        debug_assert!(self.call_stack.is_empty(), "main is already running");
        // Parsing refuses it, but nodes changed by hand may not have been checked again.
        if !files.main().nodes().main().params().is_empty() {
            return Err(dialogue::NodesError::MainHasParams.into());
        }
        Ok(self.enter(NodeId::main(), None, CallParams::new(), files)?)
    }

    /// Calls `target` with `params` from the current line, a `caller` that has been visited.
    pub(crate) fn call(
        &mut self,
        caller: Caller,
        target: NodeId,
        params: CallParams,
        files: &Files,
    ) -> Result<(), RunError> {
        let call_site = CallSite {
            caller,
            cursor: self.call_stack.cursor().clone(),
            frame: self.call_stack.current_frame_id(),
        };
        self.enter(target, Some(call_site), params, files)
    }

    fn enter(
        &mut self,
        node_id: NodeId,
        call_site: Option<CallSite>,
        params: CallParams,
        files: &Files,
    ) -> Result<(), RunError> {
        let node = files.node(&node_id).expect("a node is found to be called");
        self.call_stack.call(node_id.clone(), call_site, params)?;
        self.visit_log.ensure_node(node_id, node);
        Ok(())
    }

    /// Ends the current call, giving `value` to the visit that made it if that is to a `call`
    /// line. Returns what kind of line made it, `None` for `main` started by the runner.
    pub(crate) fn ret(&mut self, value: KeptValue) -> Option<Caller> {
        let frame = self
            .call_stack
            .pop()
            .expect("A node should be running to return from");
        self.visit_log.end_call(&frame.cursor.node, frame.id);
        // `main` started by the runner has no caller to return to.
        let call_site = frame.call_site?;
        if call_site.caller == Caller::Choice {
            return Some(Caller::Choice);
        }
        let now = self.clock.now();
        self.visit_log
            .latest_visit_mut::<CallVisit>(&call_site.cursor, call_site.frame)
            .expect("The call site should be a visit of a call line")
            .ret(value, now);
        Some(Caller::Call)
    }

    pub(crate) fn exit(&mut self, code: u8) {
        self.exit_code = Some(code);
        for frame in self.call_stack.clear() {
            self.visit_log.end_call(&frame.cursor.node, frame.id);
        }
    }

    /// Closes the node open over the latest choice, with those it called, so that the choice is
    /// the current line again. Nothing changes if there is none.
    pub(crate) fn cancel_to_choice(&mut self) {
        for frame in self.call_stack.pop_to_choice() {
            self.visit_log.end_call(&frame.cursor.node, frame.id);
        }
    }

    /// Whether the current node has no line after the current position, so advancing would
    /// leave it. True also before the start of a node with no lines. False while no node runs.
    pub(crate) fn has_no_next_line(&self, files: &Files) -> bool {
        let Some(cursor) = self.call_stack.try_cursor() else {
            return false;
        };
        files.node(&cursor.node).is_some_and(|node| {
            cursor
                .line_position
                .next()
                .index()
                .is_some_and(|next| next >= node.len())
        })
    }

    /// The type of the current line, `None` before a node's first line or while no node runs.
    pub(crate) fn current_line_type<'d>(&self, files: &'d Files) -> Option<&'d LineType> {
        self.current_line(files).map(|line| &line.r#type)
    }

    /// The `if` of the current line, `None` if it has none or there is no current line.
    pub(crate) fn current_line_if<'d>(&self, files: &'d Files) -> Option<&'d LineIf> {
        self.current_line(files).and_then(|line| line.r#if.as_ref())
    }

    fn current_line<'d>(&self, files: &'d Files) -> Option<&'d Line> {
        let index = self.call_stack.try_cursor()?.line_position.index()?;
        self.current_node(files)?.get(index)
    }

    fn current_node<'d>(&self, files: &'d Files) -> Option<&'d Node> {
        files.node(&self.call_stack.try_cursor()?.node)
    }

    /// Records the current line's visit.
    pub(crate) fn visit_line(&mut self, evaluated_line: EvaluatedLine) {
        self.visit_log.visit_line(
            self.call_stack.cursor(),
            self.call_stack.current_frame_id(),
            self.playback.is_fast_forward(),
            evaluated_line,
            self.clock.now(),
        );
    }

    /// Sends `event` to the host, from the latest visit to the current line.
    pub(crate) fn send_event(&mut self, event: EvaluatedEvent) {
        // The host is to see the args as they were when the event was sent.
        let changes = self.args.take_changes();
        self.events.send(
            event,
            self.call_stack.cursor().clone(),
            self.call_stack.current_frame_id(),
            changes,
        );
    }

    /// What the dialogue has told the host since the last call.
    pub(crate) fn take_outputs(&mut self) -> Vec<Output> {
        let changes = self.args.take_changes();
        self.events.take_outputs(changes)
    }

    pub(crate) fn node_visits_or_panic(&self) -> &NodeVisits {
        self.visit_log
            .node_visits(self.call_stack.current_node())
            .expect("Line visits should exist for the current node key")
    }

    /// The current line's message, if it shows one: a message's, a confirm's, an input's, or
    /// a choice's or a selection's `options.message`.
    pub(crate) fn current_message_mut(&mut self, files: &Files) -> Option<&mut ShownMessage> {
        match self.current_line_type(files)? {
            LineType::Message(_) => self
                .latest_visit_mut::<MessageVisit>()
                .map(MessageVisit::message_mut),
            LineType::Confirm(_) => self
                .latest_visit_mut::<ConfirmVisit>()
                .map(|cs| &mut cs.message),
            LineType::Input(_) => self
                .latest_visit_mut::<InputVisit>()
                .map(|visit| &mut visit.message),
            LineType::Choice(_) => self
                .latest_visit_mut::<ChoiceVisit>()?
                .message_mut()
                .shown_mut(),
            LineType::Selection(_) => self
                .latest_visit_mut::<SelectionVisit>()?
                .message_mut()
                .shown_mut(),
            _ => None,
        }
    }

    /// The current line's latest visit by the current frame, if the line is one that is shown: the
    /// visit of its line type, to make a view from.
    pub(crate) fn shown_visit(&self) -> Option<ShownVisit<'_>> {
        self.visit_log
            .shown_visit(self.call_stack.cursor(), self.call_stack.current_frame_id())
    }

    /// The current line's latest visit by the current frame, if it is a `T` line.
    pub(crate) fn latest_visit_mut<T: Visit>(&mut self) -> Option<&mut T> {
        let frame = self.call_stack.current_frame_id();
        self.visit_log
            .latest_visit_mut::<T>(self.call_stack.cursor(), frame)
    }

    pub(crate) fn latest_visit_mut_or_panic<T: Visit>(&mut self) -> &mut T {
        self.latest_visit_mut::<T>().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(yaml: &str) -> Files {
        Files::new(yaml.parse().unwrap())
    }

    fn started() -> Data {
        let mut data = Data::default();
        data.call_stack
            .call(NodeId::main(), None, CallParams::new())
            .unwrap();
        data
    }

    #[test]
    fn no_line_while_no_node_runs() {
        let files = files("nodes:\n  main:\n  - message: hi\n");
        let data = Data::default();
        assert!(data.current_line_type(&files).is_none());
        assert!(data.current_line_if(&files).is_none());
        assert!(!data.has_no_next_line(&files));
    }

    #[test]
    fn the_current_line_follows_the_cursor() {
        let files = files("nodes:\n  main:\n  - message: hi\n  - choice: [a]\n    if: 'true'\n");
        let mut data = started();
        assert!(
            data.current_line_type(&files).is_none(),
            "before the first line"
        );

        data.call_stack.advance();
        assert!(matches!(
            data.current_line_type(&files),
            Some(LineType::Message(_))
        ));
        assert!(data.current_line_if(&files).is_none());

        data.call_stack.advance();
        assert!(matches!(
            data.current_line_type(&files),
            Some(LineType::Choice(_))
        ));
        assert!(data.current_line_if(&files).is_some());
    }

    #[test]
    fn has_no_next_line_on_the_last_line() {
        let files = files("nodes:\n  main:\n  - message: a\n  - message: b\n");
        let mut data = started();
        assert!(!data.has_no_next_line(&files), "before the start");
        data.call_stack.advance();
        assert!(!data.has_no_next_line(&files), "on the first line");
        data.call_stack.advance();
        assert!(data.has_no_next_line(&files), "on the last line");
        data.call_stack.goto(5);
        assert!(data.has_no_next_line(&files), "past the end");
    }

    #[test]
    fn a_node_without_lines_has_no_next_line_from_the_start() {
        let files = files("nodes:\n  main: []\n");
        assert!(started().has_no_next_line(&files));
    }
}

//! Saving a dialogue that runs, and going on with it.

use super::{RunError, Runner, StartError};
use crate::arg_value::ArgValue;
use crate::call_stack::cursor::Cursor;
use crate::call_stack::{CallParams, CallStack, Caller};
use crate::clock::Clock;
use crate::data::Data;
use crate::dialogue_ctx::DialogueCtx;
use crate::engine::Engine;
use crate::events::{EventsState, PendingEvent, Sender, SentEvent};
use crate::files::{FileId, NodeId};
use crate::kept_value::KeptValue;
use crate::random::Random;
use crate::saved::{
    Broken, ResumeError, SaveError, SavedCall, SavedDialogue, SavedEvent, SavedLine, SavedNode,
    SavedRandom, SavedSender, SavedState, SavedVisit, Times, restore_params, save_params,
};
use crate::store::Store;
use dialogue::{Dialogue, ItemKey, LineKind, LineType, Node};

impl Runner {
    /// The dialogue as it is now, as data for the host to save. The dialogue itself goes on
    /// unchanged. [`Runner::resume`] goes on from what is saved.
    ///
    /// Whether the player holds fast forward is not saved.
    ///
    /// Fails if the dialogue has failed, or if the host has not called [`Runner::take_outputs`]
    /// since it ran last.
    pub fn save(&self) -> Result<SavedDialogue, SaveError> {
        if self.failure.is_some() {
            return Err(SaveError::Failed);
        }
        let mut data = self.store.data.borrow_mut();
        if data.events.has_outputs() || data.args.has_changes() {
            return Err(SaveError::OutputsNotTaken);
        }
        // What fast forward has done so far is in the visits from now on, so that it need not be
        // saved that it is on.
        Self::commit_fast_forward(&self.store.engine, &mut data, &self.files, true);
        Ok(SavedDialogue::new(self.to_saved(&data)))
    }

    fn to_saved(&self, data: &Data) -> SavedState {
        // Always in the same order, so that the same dialogue is saved the same way.
        let mut node_ids: Vec<&NodeId> = data.visit_log.keys().collect();
        node_ids.sort_by(|a, b| (a.file, a.key.as_str()).cmp(&(b.file, b.key.as_str())));

        let frames = data.call_stack.frames();
        let calls = frames.iter().map(|frame| {
            let node = &frame.cursor.node;
            let lines = data.visit_log[node].iter().enumerate();
            SavedCall {
                node: (node_ids.iter())
                    .position(|id| *id == node)
                    .expect("a node is entered when it is called"),
                line: (frame.cursor.line_position.index())
                    .expect("a dialogue only stops at a line"),
                params: save_params(&frame.params),
                visits: lines
                    .filter_map(|(line, (_, visits))| visits.save(line, frame.id))
                    .collect(),
            }
        });
        let events = data.events.all_pending().iter().map(|event| SavedEvent {
            id: event.sent.id.number(),
            file: self.path_of(event.file),
            event: event.name.clone(),
            args: (event.sent.args.iter())
                .map(|(name, value)| (name.clone(), value.into()))
                .collect(),
            sender: event.sender.as_ref().and_then(|sender| {
                Some(SavedSender {
                    call: frames.iter().position(|frame| frame.id == sender.frame)?,
                    line: sender.cursor.line_position.index()?,
                })
            }),
        });
        let random = self.boa_ctx.random();

        SavedState {
            started_at: data.clock.started_at().into(),
            now: data.clock.now().since_start(),
            random: SavedRandom {
                seed: random.seed(),
                state: random.state(),
            },
            args: (data.args.iter())
                .map(|(name, value)| (name.to_owned(), value.into()))
                .collect(),
            nodes: node_ids.iter().map(|id| self.save_node(data, id)).collect(),
            calls: calls.collect(),
            events: events.collect(),
            next_event: data.events.next_id(),
            exit_code: (frames.is_empty()).then(|| data.exit_code.unwrap_or_default()),
        }
    }

    fn save_node(&self, data: &Data, id: &NodeId) -> SavedNode {
        let node = self.files.node(id).expect("a node that was called exists");
        let visits = data.visit_log[id].iter();
        SavedNode {
            file: self.path_of(id.file),
            node: id.key.clone(),
            lines: (node.iter().zip(visits))
                .map(|(line, (_, visits))| SavedLine {
                    id: line.id.clone(),
                    kind: line.r#type.kind().key().to_owned(),
                    visits: visits.visited_count(),
                })
                .collect(),
        }
    }

    /// The events sent that the host has not completed yet, in the order they were sent: those
    /// [`Action::Complete`](crate::Action::Complete) can complete. After [`Runner::resume`], these
    /// are what the host has to do again, or go on doing, as [`Runner::take_outputs`] does not
    /// give them again.
    pub fn pending_events(&self) -> Vec<SentEvent> {
        let data = self.store.data.borrow();
        if data.call_stack.is_empty() {
            return Vec::new();
        }
        let pending = data.events.all_pending().iter();
        pending.map(|event| event.sent.clone()).collect()
    }

    /// Goes on with a dialogue as it was when it was [saved](Runner::save), on the settings of
    /// `engine`. No line runs until the host acts, and the dialogue's time goes on from where it
    /// was.
    ///
    /// `dialogue` may have been changed since, e.g. by an update of the game: its texts and
    /// expressions in any way, but each node that was running must have the same lines, by their
    /// types and ids, and the same params. What is shown now stays as it was saved.
    ///
    /// The args have the values they were saved with. Any that `ctx` gives has that value
    /// instead, as with [`Runner::set_args`], e.g. for what the game changed since, or for a new
    /// param of the dialogue. A seed of `ctx` starts new random numbers; without one they go on as
    /// they would have.
    pub fn resume(
        engine: Engine,
        dialogue: Dialogue,
        ctx: DialogueCtx,
        saved: &SavedDialogue,
    ) -> Result<Runner, ResumeError> {
        let saved = &saved.state;
        let times = Times::until(saved.now)?;
        let clock = (saved.started_at.to_system_time())
            .and_then(|started_at| Clock::resumed(started_at, times.timestamp(saved.now).ok()?))
            .ok_or(Broken("its date is out of range"))?;
        let random = match ctx.seed() {
            Some(seed) => Random::new(seed),
            None => Random::resumed(saved.random.seed, saved.random.state),
        };

        let store = Store::new(engine, Data::new(ctx, clock));
        let mut runner = Self::instantiate(store, dialogue, Some(random))?;
        let args = {
            let data = runner.store.data.borrow();
            let types = runner.files.file(FileId::MAIN).types().clone();
            let params = runner.files.main().params();
            (data.dialogue_ctx)
                .resumed_args_state(params, types, saved.args_to_json()?)
                .map_err(StartError::from)?
        };
        runner.define_globals(args).map_err(StartError::from)?;
        runner.restore(saved, times)?;
        Ok(runner)
    }

    /// Goes to where the dialogue was. Checks all that the runner takes for granted elsewhere.
    fn restore(&mut self, saved: &SavedState, times: Times) -> Result<(), ResumeError> {
        if saved.calls.is_empty() != saved.exit_code.is_some() {
            return Err(Broken("it has both ended and not").into());
        }
        if saved.next_event > u64::MAX / 2 {
            return Err(Broken("it has too many events").into());
        }
        if saved.calls.len() > CallStack::MAX_DEPTH {
            return Err(Broken("its calls are nested too deep").into());
        }
        for call in &saved.calls {
            for visits in &call.visits {
                self.check_kept(&visits.latest)?;
            }
        }

        let mut data = self.store.data.borrow_mut();
        let data = &mut *data;
        data.exit_code = saved.exit_code;

        let mut nodes = Vec::with_capacity(saved.nodes.len());
        for (index, node) in saved.nodes.iter().enumerate() {
            let runs = saved.calls.iter().any(|call| call.node == index);
            nodes.push(self.restore_node(data, node, runs)?);
        }
        for (index, call) in saved.calls.iter().enumerate() {
            let caller = index.checked_sub(1).map(|caller| &saved.calls[caller]);
            // Changed nodes that run have been refused, and one that does not exist cannot run.
            let id = (nodes.get(call.node).cloned().flatten())
                .ok_or(Broken("a call in it is of no node"))?;
            let called_by = match caller {
                None if id != NodeId::main() => {
                    return Err(Broken("its first call is not of main").into());
                }
                None => None,
                Some(_) => Some(self.caller(data)?),
            };
            self.restore_call(data, call, id, called_by, times)?;
            self.check_position(data, call, index + 1 == saved.calls.len())?;
        }
        self.restore_events(data, saved)?;

        if !data.call_stack.is_empty() {
            let file = data.call_stack.current_node().file;
            // What the current line still evaluates is in the file of its node.
            self.boa_ctx
                .enter_file(file, &self.store.data, &self.store.engine)
                .map_err(|error| StartError::from(RunError::from(error)))?;
        }
        Ok(())
    }

    /// Fails if a value that `visit` kept cannot be given to JavaScript.
    fn check_kept(&mut self, visit: &SavedVisit) -> Result<(), ResumeError> {
        let value = match visit {
            SavedVisit::Compute(visit) => Some(&visit.value),
            SavedVisit::Call(visit) => visit.returned.as_ref().map(|returned| &returned.value),
            _ => None,
        };
        if let Some(value) = value {
            (self.boa_ctx)
                .check_kept(&KeptValue::try_from(value)?)
                .map_err(|_| Broken("a value in it is none of Temporal"))?;
        }
        Ok(())
    }

    /// Restores how often the lines of `saved` were visited, and returns the node it is now:
    /// `None` if there is none any more. One that `runs` has to be the same as it was. Of one that
    /// does not, the counts of the lines that can be told by their ids are kept.
    fn restore_node(
        &self,
        data: &mut Data,
        saved: &SavedNode,
        runs: bool,
    ) -> Result<Option<NodeId>, ResumeError> {
        let changed = || ResumeError::Changed {
            node: saved.node.clone(),
            file: saved.file.clone(),
        };
        let found = self.files.find(saved.file.as_deref()).and_then(|file| {
            let id = NodeId {
                file,
                key: saved.node.clone(),
            };
            Some((self.files.node(&id)?, id))
        });
        let Some((node, id)) = found else {
            return if runs { Err(changed()) } else { Ok(None) };
        };
        let same = has_same_lines(node, saved);
        if runs && !same {
            return Err(changed());
        }
        if data.visit_log.contains_key(&id) {
            return Err(Broken("it has a node twice").into());
        }

        data.visit_log.ensure_node(id.clone(), node);
        let lines = data.visit_log.get_mut(&id).expect("just made");
        for (index, (line, (_, visits))) in node.iter().zip(lines.iter_mut()).enumerate() {
            let saved = if same {
                Some(&saved.lines[index])
            } else {
                (saved.lines.iter()).find(|saved| {
                    line.id.is_some() && saved.id == line.id && saved.kind == kind(&line.r#type)
                })
            };
            let count = saved.map_or(0, |saved| saved.visits);
            // It is counted up from here, also where a `usize` has 32 bits.
            if count > (u32::MAX / 2) as usize {
                return Err(Broken("its counts of visits do not fit").into());
            }
            visits.restore_count(count);
        }
        Ok(Some(id))
    }

    /// What kind of line the current one is, which called the next node.
    fn caller(&self, data: &Data) -> Result<Caller, Broken> {
        match data.current_line_type(&self.files) {
            Some(LineType::Call(_)) => Ok(Caller::Call),
            Some(LineType::Choice(_)) => Ok(Caller::Choice),
            _ => Err(Broken("a line in it that calls no node has called one")),
        }
    }

    /// Restores the call `saved` of `id`, made by the current line.
    fn restore_call(
        &self,
        data: &mut Data,
        saved: &SavedCall,
        id: NodeId,
        called_by: Option<Caller>,
        times: Times,
    ) -> Result<(), ResumeError> {
        let node = self.files.node(&id).expect("only a node that exists runs");
        let params = self.typed_params(&id, node, restore_params(&saved.params)?)?;
        match called_by {
            Some(caller) => data.call(caller, id.clone(), params, &self.files),
            None => data
                .call_stack
                .call(id.clone(), None, params)
                .map_err(RunError::from),
        }
        .map_err(StartError::from)?;
        if saved.line >= node.len() {
            return Err(Broken("it is at a line that is not there").into());
        }
        data.call_stack.goto(saved.line);

        let frame = data.call_stack.current_frame_id();
        let lines = data.visit_log.get_mut(&id).expect("every node is restored");
        for visits in &saved.visits {
            let (_, line_visits) = lines
                .get_mut(visits.line)
                .ok_or(Broken("it has a visit to a line that is not there"))?;
            line_visits.restore(frame, visits, times)?;
        }
        Ok(())
    }

    /// `params`, checked against those `node` declares now.
    fn typed_params(
        &self,
        id: &NodeId,
        node: &Node,
        params: CallParams,
    ) -> Result<CallParams, ResumeError> {
        let types = self.files.file(id.file).types();
        let typed = node.params().iter().map(|(name, param)| {
            let (_, value) = params.iter().find(|(saved, _)| saved == name)?;
            let value = ArgValue::from_json(&value.to_json(), param.param_type(), types).ok()?;
            Some((name.clone(), value))
        });
        (typed.collect::<Option<CallParams>>())
            .filter(|typed| typed.len() == params.len())
            .ok_or_else(|| self.changed(id))
    }

    fn changed(&self, id: &NodeId) -> ResumeError {
        ResumeError::Changed {
            node: id.key.clone(),
            file: self.path_of(id.file),
        }
    }

    /// Fails unless `call`, the current one, is at a line where a dialogue stops: one that waits,
    /// or, if it is not the `last`, one that has called a node and has not gone on.
    fn check_position(&self, data: &Data, call: &SavedCall, last: bool) -> Result<(), ResumeError> {
        let line_type = data.current_line_type(&self.files).map(LineType::kind);
        if let (Some(SavedVisit::Choice(visit)), Some(LineType::Choice(choice))) = (
            call.latest_visit(call.line),
            data.current_line_type(&self.files),
        ) {
            // What the choice shown picks when its time runs out.
            let default = (choice.options.as_ref()).and_then(|options| options.default.as_ref());
            let shown =
                |key: &ItemKey| (visit.items.iter()).any(|item| item.key == *key && item.enabled);
            if !default.is_none_or(shown) {
                return Err(self.changed(data.call_stack.current_node()));
            }
        }
        let stopped = match call.latest_visit(call.line) {
            Some(SavedVisit::Call(visit)) => !last && visit.returned.is_none(),
            Some(SavedVisit::Choice(visit)) => last == visit.selected.is_none(),
            Some(SavedVisit::Message(_) | SavedVisit::Wait(_)) => last,
            Some(SavedVisit::Confirm(visit)) => last && visit.confirmed.is_none(),
            Some(SavedVisit::Selection(visit)) => last && visit.committed.is_none(),
            Some(SavedVisit::Input(visit)) => last && visit.answer.is_none(),
            Some(SavedVisit::Event(visit)) => {
                last && line_type == Some(LineKind::Await) && visit.completed.is_none()
            }
            _ => false,
        };
        if !stopped {
            return Err(Broken("it is at a line where a dialogue does not stop").into());
        }
        Ok(())
    }

    fn restore_events(&self, data: &mut Data, saved: &SavedState) -> Result<(), ResumeError> {
        const NOT_SENT: Broken = Broken("it has an event that no line has sent");
        let mut pending: Vec<PendingEvent> = Vec::with_capacity(saved.events.len());
        for event in &saved.events {
            if event.id >= saved.next_event
                || (pending.last()).is_some_and(|last| last.sent.id.number() >= event.id)
            {
                return Err(NOT_SENT.into());
            }
            let sender = (event.sender.as_ref())
                .map(|sender| self.restore_sender(data, saved, event, sender))
                .transpose()?;
            let file = self.files.find(event.file.as_deref());
            let declared = file.and_then(|file| self.files.file(file).event(&event.event));
            let (Some(file), Some(declared)) = (file, declared) else {
                // The dialogue no longer has it. No line waits for it, or its node had changed.
                continue;
            };
            let awaited = (sender.as_ref()).is_some_and(|sender| {
                matches!(self.line_type(&sender.cursor), Some(LineType::Await(_)))
            });
            if (sender.as_ref()).is_some_and(|sender| sender.cursor.node.file != file) {
                return Err(NOT_SENT.into());
            }
            let args = (event.args.iter())
                .map(|(name, value)| Ok((name.clone(), value.try_into()?)))
                .collect::<Result<_, Broken>>()?;
            pending.push(PendingEvent::resumed(
                event.id,
                file,
                event.event.clone(),
                declared,
                args,
                sender,
                awaited,
            ));
        }
        if let Some(LineType::Await(_)) = data.current_line_type(&self.files) {
            let current = Some(Sender {
                cursor: data.call_stack.cursor().clone(),
                frame: data.call_stack.current_frame_id(),
            });
            if !pending.iter().any(|event| event.sender == current) {
                return Err(Broken("it waits for an event that was not sent").into());
            }
        }
        data.events = EventsState::resumed(saved.next_event, pending);
        Ok(())
    }

    /// The visit of a call that runs which sent `event`.
    fn restore_sender(
        &self,
        data: &Data,
        saved: &SavedState,
        event: &SavedEvent,
        sender: &SavedSender,
    ) -> Result<Sender, ResumeError> {
        const NOT_SENT: Broken = Broken("it has an event that no line has sent");
        let frame = data.call_stack.frames().get(sender.call).ok_or(NOT_SENT)?;
        let Some(SavedVisit::Event(visit)) = saved.calls[sender.call].latest_visit(sender.line)
        else {
            return Err(NOT_SENT.into());
        };
        if visit.completed.is_some() || visit.event != event.event.name {
            return Err(NOT_SENT.into());
        }

        let mut cursor = Cursor::start(frame.cursor.node.clone());
        cursor.goto(sender.line);
        match self.line_type(&cursor) {
            Some(LineType::Emit(call) | LineType::Await(call)) if call.event == event.event => {
                Ok(Sender {
                    cursor,
                    frame: frame.id,
                })
            }
            _ => Err(self.changed(&cursor.node)),
        }
    }

    fn line_type(&self, cursor: &Cursor) -> Option<&LineType> {
        let line = (self.files.node(&cursor.node)?).get(cursor.line_position.index()?)?;
        Some(&line.r#type)
    }
}

/// The key of `line_type`'s kind, as saved.
fn kind(line_type: &LineType) -> &'static str {
    line_type.kind().key()
}

/// Whether the lines of `node` are those `saved` had, by their types and ids.
fn has_same_lines(node: &Node, saved: &SavedNode) -> bool {
    node.len() == saved.lines.len()
        && (node.iter().zip(&saved.lines))
            .all(|(line, saved)| line.id == saved.id && kind(&line.r#type) == saved.kind)
}

#[cfg(test)]
mod tests;

mod actions;
mod error;
mod eval_items;
mod eval_selection;
mod evaluated_line;
mod save;

use super::arg_value::{ArgValue, PathError};
use super::args_state::{ArgsError, ArgsState};
use super::boa_ctx::{BoaCtx, EvaluatedResponse, NotData, PlainValue, ScriptError};
use super::call_stack::{CallParams, Caller};
use super::clock::{Clock, Timestamp};
use super::data::{Data, Evaluating};
use super::dialogue_ctx::DialogueCtx;
use super::engine::Engine;
use super::events::{EvaluatedEvent, EventId, Output};
use super::files::{FileId, Files, NodeId};
use super::kept_value::KeptValue;
use super::random::Random;
use super::store::Store;
use super::view::{ChoiceView, View};
use super::visit::{
    ChoiceVisit, ConfirmVisit, EvaluatedInput, InputVisit, MessageVisit, SelectionVisit, WaitVisit,
};
use dialogue::{
    Call, CallArgs, CallTarget, Dialogue, GotoValue, ItemKey, JsExpression, LineType, Node,
    NodeKey, ParamName, Qualified, TypeScope,
};
use error::ActionError;
pub(crate) use error::in_file;
pub use error::{Dispatched, Rejection, RunError, StartError};
pub(crate) use evaluated_line::EvaluatedLine;
use evaluated_line::Next;

use std::ops::ControlFlow;

pub struct Runner {
    store: Store,
    files: Files,
    boa_ctx: BoaCtx,
    view: View,
    /// The choices under what `view` shows, updated with it.
    layers: Vec<ChoiceView>,
    /// The error the dialogue failed with while handling an action, if it has.
    failure: Option<RunError>,
}

impl Runner {
    /// Starts `dialogue` with the actors and args of `ctx`, on the settings of `engine`.
    ///
    /// Checks `ctx` against the dialogue (actor count, args), then runs from the start of
    /// `main` until the first line that waits for the player or the host.
    pub fn new(engine: Engine, dialogue: Dialogue, ctx: DialogueCtx) -> Result<Runner, StartError> {
        // The real time is read once: the dialogue's time runs from it as the host advances it.
        let clock = Clock::new(engine.wall_clock().now());
        let random = ctx.seed().map(Random::new);
        let store = Store::new(engine, Data::new(ctx, clock));
        Self::instantiate(store, dialogue, random)?.start()
    }

    /// A runner of `dialogue` with nothing run yet, nor its args defined.
    fn instantiate(
        store: Store,
        dialogue: Dialogue,
        random: Option<Random>,
    ) -> Result<Runner, StartError> {
        // JavaScript reads the dialogue's time, through a clock sharing it.
        let boa_ctx = BoaCtx::new(store.data.borrow().clock.clone(), random);
        // A `Dialogue` is always valid: every way to make one checks it. Its JavaScript was
        // checked for syntax errors too: a `JsExpression` and a `Text` are only made from
        // valid code.
        let runner = Self {
            store,
            files: Files::new(dialogue),
            boa_ctx,
            view: View::default(),
            layers: Vec::new(),
            failure: None,
        };
        runner.check_ctx()?;
        Ok(runner)
    }

    /// Whether the dialogue has finished, by `exit:` or by reaching the end: the same as
    /// [`Runner::exit_code`] being `Some`.
    pub fn is_terminated(&self) -> bool {
        self.exit_code().is_some()
    }

    /// The exit code if the dialogue has finished (by `exit:` or by reaching the end),
    /// `None` while it is still running, or after it failed ([`Runner::failure`]).
    ///
    /// Unlike [`Runner::view`], this does not depend on [`Runner::update_view`] being called.
    pub fn exit_code(&self) -> Option<u8> {
        let data = self.store.data.borrow();
        data.call_stack
            .is_empty()
            .then(|| data.exit_code.unwrap_or_default())
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// The seed of the dialogue's random numbers: the one the host gave
    /// ([`DialogueCtxBuilder::seed`](crate::DialogueCtxBuilder::seed)), or the one taken when it
    /// gave none. Given again, it gives the same numbers.
    pub fn seed(&self) -> u64 {
        self.boa_ctx.random().seed()
    }

    /// The choices that stay under what [`Runner::view`] shows, the lowest first: those an item
    /// was selected of that called a node (`options.call` of a choice), while that node runs.
    ///
    /// Each is as it was when its item was selected ([`ChoiceView::selected`]), for a host to
    /// keep on screen, e.g. as menus over which others open. Only what [`Runner::view`] shows
    /// can be acted on; [`Action::Cancel`] goes back to the last of these.
    pub fn layers(&self) -> &[ChoiceView] {
        &self.layers
    }

    /// Whether [`Action::Cancel`] applies to what [`Runner::view`] shows, e.g. to show a "back"
    /// button: there is a choice to go back to, and no event is awaited.
    pub fn can_cancel(&self) -> bool {
        self.failure.is_none() && !self.layers.is_empty() && !self.view.is_await()
    }

    /// Current values of the args, in declaration order.
    pub fn args(&self) -> Vec<(String, ArgValue)> {
        let data = self.store.data.borrow();
        data.args
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect()
    }

    /// Current values of the args as a JSON object string, the form in which args are given
    /// to start a dialogue (e.g. to start it again with them).
    pub fn args_json(&self) -> String {
        self.store.data.borrow().args.to_json().to_string()
    }

    /// Returns what the dialogue has told the host since the last call, in the order it
    /// happened: the events it sent, and the changes it made to `mut` args.
    ///
    /// Lines only run inside `new`, `dispatch` and `advance_time`, so calling this after each
    /// of those is enough to see everything.
    pub fn take_outputs(&mut self) -> Vec<Output> {
        self.store.data.borrow_mut().take_outputs()
    }

    /// Sets args to values changed outside the dialogue, given as a JSON object string of some
    /// of the args (such as `{"gold": 70}`).
    ///
    /// Any arg can be set, `mut` or not. The values are type-checked, and either all of them
    /// or none is set. They are not reported by [`Runner::take_outputs`].
    ///
    /// Lines are evaluated when they are visited, so the current line (e.g. a message
    /// interpolating an arg) keeps its text; the new values apply from the next evaluation.
    pub fn set_args(&mut self, values: &str) -> Result<(), ArgsError> {
        let values: serde_json::Value = serde_json::from_str(values)?;
        let mut data = self.store.data.borrow_mut();
        data.args.set_from_host(&values)?;
        data.events.forget_changes(&values);
        Ok(())
    }

    /// Advances the dialogue's time by `delta`, e.g. the time since the last frame.
    ///
    /// The dialogue never reads the wall clock: typing, fast-forward and choice timeouts
    /// only progress by this, and so does the time its JavaScript reads (`Date.now()`,
    /// `new Date()`, `Temporal.Now`). Call [`Runner::update_view`] afterwards to see the
    /// effect.
    ///
    /// A `wait` line that ends within `delta` runs the lines after it, at the time it ended, so
    /// what happens does not depend on how the time is split up. Fails if the dialogue failed
    /// to run on from it, as [`Runner::dispatch`] does; the time stops there.
    pub fn advance_time(&mut self, delta: std::time::Duration) -> Result<(), RunError> {
        let until = self.now().after(delta);
        while let Some(ends_at) = self.wait_ends_at().filter(|ends_at| *ends_at <= until) {
            self.advance_clock_to(ends_at);
            if let Err(error) = self.advance() {
                tracing::warn!("The dialogue failed after a wait: {error}");
                self.failure = Some(error.clone());
                return Err(error);
            }
        }
        self.advance_clock_to(until);
        Ok(())
    }

    /// Moves the clock on to `time`, unless it is there already.
    fn advance_clock_to(&self, time: Timestamp) {
        let clock = &mut self.store.data.borrow_mut().clock;
        clock.advance(time.since(clock.now()));
    }

    /// When the `wait` line the dialogue is at ends. `None` if it is at another line, has ended
    /// or has failed.
    fn wait_ends_at(&self) -> Option<Timestamp> {
        if self.failure.is_some() {
            return None;
        }
        let mut data = self.store.data.borrow_mut();
        let Some(LineType::Wait(_)) = data.current_line_type(&self.files) else {
            return None;
        };
        let data = &mut *data;
        let factor = self.store.engine.config().typing().fast_forward_factor();
        let frame = data.call_stack.current_frame_id();
        let visit = (data.visit_log)
            .latest_visit_mut::<WaitVisit>(data.call_stack.cursor(), frame)
            .expect("the dialogue is at a wait line, so it has visited it");
        Some(visit.ends_at(&data.playback, factor))
    }

    /// The dialogue's current time: the sum of every [`Runner::advance_time`].
    pub fn now(&self) -> Timestamp {
        self.store.data.borrow().clock.now()
    }

    /// Updates the view and the [layers](Runner::layers) under it to the current time, returning
    /// the view if either changed.
    ///
    /// After the dialogue has failed ([`Runner::failure`]), the view stays as it was.
    pub fn update_view(&mut self) -> Option<&View> {
        if self.failure.is_some() {
            return None;
        }
        let mut data = self.store.data.borrow_mut();

        let mut updated = self.view.update(&self.store.engine, &mut data, &self.files);
        // The view may be the same over other choices, e.g. of a menu that opens itself.
        let layers = View::layers(&self.store.engine, &data, &self.files);
        if self.layers != layers {
            self.layers = layers;
            updated = true;
        }

        updated.then_some(&self.view)
    }

    /// The error the dialogue failed with, if [`Runner::dispatch`] or [`Runner::advance_time`]
    /// returned one. The dialogue cannot go on: every later action is rejected with
    /// [`Rejection::Failed`].
    pub fn failure(&self) -> Option<&RunError> {
        self.failure.as_ref()
    }

    /// Carries out `action` of the player, or of the host ([`Action::Complete`]).
    ///
    /// Returns whether it was carried out, or why it does not apply now: a rejection is part
    /// of normal play, and changes nothing. Fails if the dialogue failed to run on from it
    /// (e.g. a JavaScript exception in a line it moved on to); the error is kept as
    /// [`Runner::failure`], and the dialogue goes no further.
    pub fn dispatch(&mut self, action: Action) -> Result<Dispatched, RunError> {
        tracing::debug!("Dispatching {action:?}");
        if self.failure.is_some() {
            return Ok(Dispatched::Rejected(Rejection::Failed));
        }
        Self::settle_message(
            &self.store.engine,
            &mut self.store.data.borrow_mut(),
            &self.files,
        );
        let result = match action {
            Action::Advance => self.handle_advance(),
            Action::ToggleFastForward => self.handle_toggle_fast_forward(),
            Action::Skip => self.handle_skip(),
            Action::Confirm(approved) => self.handle_confirm(approved),
            Action::Select(ref choice_key) => self.handle_select(choice_key),
            Action::SetSelected(ref key, selected) => self.handle_set_selected(key, selected),
            Action::SetQuantity(ref key, quantity) => self.handle_set_quantity(key, quantity),
            Action::Commit => self.handle_commit(),
            Action::Submit(ref text) => self.handle_submit(text),
            Action::Cancel => self.handle_cancel(),
            Action::Complete { id, ref result } => self.handle_complete(id, result.as_ref()),
        };

        match result {
            Ok(()) => Ok(Dispatched::Accepted),
            Err(ActionError::Rejected(rejection)) => {
                tracing::debug!("Action {action:?} rejected: {rejection}");
                Ok(Dispatched::Rejected(rejection))
            }
            Err(ActionError::Failed(error)) => {
                tracing::warn!("The dialogue failed on action {action:?}: {error}");
                self.failure = Some(error.clone());
                Err(error)
            }
        }
    }
}

impl Runner {
    /// Runs the dialogue from its start.
    fn start(mut self) -> Result<Self, StartError> {
        let args = {
            let data = self.store.data.borrow();
            let types = self.files.file(FileId::MAIN).types().clone();
            let params = self.files.main().params();
            data.dialogue_ctx.args_state(params, types)?
        };
        self.define_globals(args)?;
        self.store.data.borrow_mut().start_main(&self.files)?;
        self.advance()?;
        Ok(self)
    }

    /// Checks that the dialogue may run with what the host gives, but for the args.
    fn check_ctx(&self) -> Result<(), StartError> {
        let data = self.store.data.borrow();

        let actor_count = data.dialogue_ctx.actors().count();
        let dialogue = self.files.main();
        if dialogue.actor_count() != actor_count {
            return Err(StartError::ActorCount {
                expected: dialogue.actor_count(),
                given: actor_count,
            });
        }

        if !data.dialogue_ctx.allows_system_messages() && dialogue.has_system_messages() {
            return Err(StartError::SystemMessagesRefused);
        }
        Ok(())
    }

    /// Defines what the dialogue's own JavaScript reads, with `args` as its args.
    fn define_globals(&mut self, args: ArgsState) -> Result<(), RunError> {
        let mut data = self.store.data.borrow_mut();
        self.boa_ctx
            .define_properties(&self.store.data, &self.store.engine)?;
        // Only defines properties, and freezes them without reading them; no JS that reads `data`
        // is evaluated while it is locked here.
        self.boa_ctx.define_args(&args, &self.store.data)?;
        self.boa_ctx.freeze_globals()?;
        data.args = args;
        Ok(())
    }

    /// Runs lines until one waits for the player, the host or time to pass, or the dialogue
    /// ends.
    ///
    /// Fails if more than [`MAX_LINES_WITHOUT_WAITING`] lines run first: a loop of lines that
    /// never wait (such as `set` and `goto: 0`) would otherwise never give control back.
    fn advance(&mut self) -> Result<(), RunError> {
        self.run(false)
    }

    /// [`Runner::advance`], but if `reopen`, starting with the current line again, a choice that
    /// a node was open over until now, rather than the next one.
    fn run(&mut self, mut reopen: bool) -> Result<(), RunError> {
        let mut skipped = false;
        let mut lines_run = 0;

        loop {
            let mut data = self.store.data.borrow_mut();
            if data.call_stack.is_empty() {
                tracing::debug!("Call stack is empty, dialogue execution finished");
                break Ok(());
            }

            if !std::mem::take(&mut skipped) {
                Self::commit_fast_forward(&self.store.engine, &mut data, &self.files, true);
            }

            let reopened = std::mem::take(&mut reopen);
            if !reopened {
                if data.has_no_next_line(&self.files) {
                    tracing::debug!("Cannot advance further, returning to caller");
                    // Ending without a `return` line run in this call returns `undefined`.
                    reopen = data.ret(KeptValue::default()) == Some(Caller::Choice);
                    continue;
                }
                data.call_stack.advance();
            }
            let file = data.call_stack.current_node().file;
            drop(data);
            self.boa_ctx
                .enter_file(file, &self.store.data, &self.store.engine)?;

            match self.evaluate(&mut lines_run, reopened)? {
                ControlFlow::Continue(ContinueReason::Reopen) => reopen = true,
                ControlFlow::Continue(ContinueReason::Skip) => skipped = true,
                ControlFlow::Continue(ContinueReason::ControlLine) => (),
                ControlFlow::Break(_) => break Ok(()),
            }
        }
    }

    /// Runs the current line, and those `goto` jumps to, counting each in `lines_run`. If
    /// `reopened`, the current line is a choice the dialogue comes back to: its message is not
    /// typed again.
    fn evaluate(
        &mut self,
        lines_run: &mut usize,
        reopened: bool,
    ) -> Result<ControlFlow<(), ContinueReason>, RunError> {
        loop {
            *lines_run += 1;
            if *lines_run > MAX_LINES_WITHOUT_WAITING {
                let data = self.store.data.borrow();
                let cursor = data.call_stack.cursor();
                return Err(RunError::NeverWaits {
                    node: cursor.node.key.clone(),
                    index: cursor.line_position.index().unwrap_or_default(),
                    file: self.path_of(cursor.node.file),
                });
            }

            if !self.eval_current_if()? {
                tracing::debug!("Line if condition evaluated to false, skipping line");
                return Ok(ControlFlow::Continue(ContinueReason::Skip));
            }

            let line_type = self
                .store
                .data
                .borrow()
                .current_line_type(&self.files)
                .expect("Current line type should exist");
            let evaluated_line =
                match Self::eval_line(&mut self.boa_ctx, &self.store, &self.files, line_type)? {
                    LineOutcome::Visit(evaluated_line) => *evaluated_line,
                    LineOutcome::Exit(code) => {
                        self.store.data.borrow_mut().exit(code);
                        return Ok(ControlFlow::Continue(ContinueReason::ControlLine));
                    }
                };

            // What the line does next is taken from its evaluation, not read back from the
            // visit history.
            let next = evaluated_line.next();
            let mut data = self.store.data.borrow_mut();
            data.visit_line(evaluated_line);
            // A choice waits, so only the first line run here can be the one reopened.
            if reopened {
                let now = data.clock.now();
                if let Some(message) = data.current_message_mut(&self.files) {
                    message.skip(now);
                }
            }
            match next {
                Next::Wait => return Ok(ControlFlow::Break(())),
                Next::RunOn => {}
                Next::Goto(line_index) => {
                    data.goto(line_index);
                    continue;
                }
                Next::Call(target, params) => {
                    data.call(Caller::Call, target, params, &self.files)?;
                }
                Next::Send(event) => {
                    let awaited = event.awaited;
                    data.send_event(event);
                    if awaited {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                Next::Return(value) => {
                    if data.ret(value) == Some(Caller::Choice) {
                        return Ok(ControlFlow::Continue(ContinueReason::Reopen));
                    }
                }
            }
            return Ok(ControlFlow::Continue(ContinueReason::ControlLine));
        }
    }

    /// The path of `file`, `None` for the dialogue's own.
    fn path_of(&self, file: FileId) -> Option<String> {
        self.files.file(file).path().map(str::to_owned)
    }

    /// Evaluates the current line's `if`: `true` if it has none.
    fn eval_current_if(&mut self) -> Result<bool, RunError> {
        let line_if = self.store.data.borrow().current_line_if(&self.files);
        let Some(line_if) = line_if else {
            return Ok(true);
        };
        self.store.data.borrow_mut().evaluating = Evaluating::If;
        let result = self.boa_ctx.eval_if(line_if);
        self.store.data.borrow_mut().evaluating = Evaluating::Line;
        Ok(result?)
    }

    /// Evaluates every expression of `line_type`, the current line, for its visit.
    fn eval_line(
        ctx: &mut BoaCtx,
        store: &Store,
        files: &Files,
        line_type: &LineType,
    ) -> Result<LineOutcome, RunError> {
        let file = store.data.borrow().call_stack.current_node().file;
        let evaluated_line = match line_type {
            LineType::Message(message) => EvaluatedLine::Message(ctx.eval_markups(&message.texts)?),
            LineType::Confirm(confirm) => {
                let texts = ctx.eval_markups(&confirm.message.texts)?;
                let response_texts = confirm
                    .response()
                    .map(|response_texts| {
                        Ok::<_, ScriptError>(EvaluatedResponse {
                            yes: ctx.eval_markups(&response_texts.yes)?,
                            no: ctx.eval_markups(&response_texts.no)?,
                        })
                    })
                    .transpose()?;
                EvaluatedLine::Confirm(texts, response_texts)
            }
            LineType::Choice(choice) => {
                let items = eval_items::eval_choice_items(ctx, choice)?;
                let texts = choice
                    .message()
                    .map(|message| ctx.eval_markups(&message.texts))
                    .transpose()?;
                EvaluatedLine::Choice(items, texts)
            }
            LineType::Selection(selection) => {
                let texts = selection
                    .message()
                    .map(|message| ctx.eval_markups(&message.texts))
                    .transpose()?;
                let (items, bounds) = eval_selection::eval_selection(ctx, selection)?;
                EvaluatedLine::Selection(items, texts, bounds)
            }
            LineType::Input(input) => {
                let message = ctx.eval_markups(&input.message.texts)?;
                let options = input.options.as_ref();
                let mut eval = |texts: Option<&dialogue::Texts>| {
                    texts.map(|texts| ctx.eval_texts(texts)).transpose()
                };
                EvaluatedLine::Input(Box::new(EvaluatedInput {
                    message,
                    initial: eval(options.and_then(|o| o.initial.as_ref()))?,
                    hint: eval(options.and_then(|o| o.hint.as_ref()))?,
                    suggestions: options
                        .into_iter()
                        .flat_map(|o| &o.suggestions)
                        .map(|texts| ctx.eval_texts(texts))
                        .collect::<Result<_, _>>()?,
                }))
            }
            LineType::Set(set) => {
                // Every value is read before any is set, so none depends on the others.
                let mut changes = Vec::with_capacity(set.iter().len());
                for (target, expression) in set.iter() {
                    let (param_type, types) = {
                        let data = store.data.borrow();
                        let (param_type, types) = data.args.type_of(target);
                        (param_type.clone(), types.clone())
                    };
                    let value =
                        ctx.eval_arg(expression, &param_type, &types)?
                            .map_err(|error| RunError::SetType {
                                target: target.clone(),
                                error: Box::new(error),
                            })?;
                    tracing::debug!("Setting '{target}' to {value}");
                    changes.push((target, value));
                }
                store
                    .data
                    .borrow_mut()
                    .args
                    .set(changes)
                    .map_err(|(target, missing)| RunError::SetInMissing { target, missing })?;
                EvaluatedLine::Set
            }
            LineType::Compute(compute) => {
                let value = ctx.eval_compute(&compute.expression)?;
                EvaluatedLine::Compute(
                    value.map_err(|error| not_data("compute", &compute.expression, error))?,
                )
            }
            LineType::Goto(goto) => {
                let target = match &goto.value {
                    GotoValue::Target(target) => target.clone(),
                    GotoValue::Template(template) => ctx
                        .eval_template(template)?
                        .parse()
                        .map_err(|e| RunError::InvalidValue(format!("{e}")))?,
                };
                let data = store.data.borrow();
                let node_id = data.call_stack.current_node();
                let node = files.node(node_id).expect("Current node should exist");
                let line_index = target.resolve(node).ok_or_else(|| RunError::GotoTarget {
                    target: target.clone(),
                    node: node_id.key.clone(),
                    file: files.file(file).path().map(str::to_owned),
                })?;
                EvaluatedLine::Goto(target, line_index)
            }
            LineType::Call(call) => {
                let caller = store.data.borrow().call_stack.current_node().clone();
                let (target, node_id, params) = Self::eval_call(ctx, files, &caller, call)?;
                EvaluatedLine::Call(target, node_id, params)
            }
            LineType::Emit(call) | LineType::Await(call) => {
                let (event, types) = files
                    .file(file)
                    .event(&call.event)
                    .expect("a dialogue declares the events it sends");
                let args =
                    Self::eval_args(ctx, types, event.params(), &call.args, |arg, error| {
                        RunError::EventArgType {
                            event: call.event.clone(),
                            arg,
                            error,
                        }
                    })?;
                EvaluatedLine::Event(EvaluatedEvent {
                    name: call.event.clone(),
                    args,
                    awaited: matches!(line_type, LineType::Await(_)),
                    result: event.result().cloned(),
                    types: types.clone(),
                })
            }
            LineType::Wait(wait) => EvaluatedLine::Wait(*wait),
            LineType::Return(r#return) => {
                let value = ctx.eval_data(&r#return.expression)?;
                EvaluatedLine::Return(
                    value.map_err(|error| not_data("return", &r#return.expression, error))?,
                )
            }
            LineType::Exit(exit) => {
                use dialogue::ExitValue;
                let code = match &exit.value {
                    ExitValue::Expression(source) => {
                        let value = ctx.eval_plain(source)?;
                        exit_code_of(&value).ok_or_else(|| RunError::ExitCode {
                            expression: source.to_string(),
                            value: value.to_string(),
                        })?
                    }
                    ExitValue::ExitCode(code) => *code,
                };
                return Ok(LineOutcome::Exit(code));
            }
        };
        Ok(LineOutcome::Visit(Box::new(evaluated_line)))
    }

    /// Checks that `caller` may change every param that `called` may. The error is one it may
    /// not. Files do not see each other's params, so a call into another file changes none.
    fn check_mutates(caller: &NodeId, called: &NodeId, files: &Files) -> Result<(), ParamName> {
        if caller.file != called.file {
            return Ok(());
        }
        let file = files.file(caller.file);
        let unsaid = file
            .changed_by(&called.key)
            .find(|param| !file.changed_by(&caller.key).any(|said| said == *param));
        unsaid.map_or(Ok(()), |param| Err(param.clone()))
    }

    /// Evaluates `call`, written in `caller`: the node it calls, as written and as found, and
    /// the value each of its params gets.
    fn eval_call(
        ctx: &mut BoaCtx,
        files: &Files,
        caller: &NodeId,
        call: &Call,
    ) -> Result<(Qualified<NodeKey>, NodeId, CallParams), RunError> {
        let target: Qualified<NodeKey> = match &call.target {
            CallTarget::Node(target) => target.clone(),
            CallTarget::Template(template) => ctx
                .eval_template(template)?
                .parse()
                .map_err(|e| RunError::InvalidValue(format!("call target '{template}': {e}")))?,
        };
        let Some(node_id) = files.find_node(&target, caller.file) else {
            return Err(RunError::CallTarget(target));
        };
        Self::check_mutates(caller, &node_id, files).map_err(|param| {
            RunError::CallNotInMutates {
                node: target.clone(),
                caller: caller.key.clone(),
                param,
            }
        })?;
        let called = files.node(&node_id).expect("the node was found");
        // The types of the params are written in the file of the called node.
        let types = files.file(node_id.file).types();
        let params = Self::eval_call_args(ctx, types, &target, called, &call.args)?;
        Ok((target, node_id, params))
    }

    /// Evaluates the `args` of a call of `called` (named `target`), and gives each param its
    /// value. A call to a fixed node was checked when the dialogue was parsed; one to a template
    /// is checked here, once its target is known.
    fn eval_call_args(
        ctx: &mut BoaCtx,
        types: &TypeScope,
        target: &Qualified<NodeKey>,
        called: &Node,
        args: &CallArgs,
    ) -> Result<CallParams, RunError> {
        let params = called.params();
        if let Some(arg) = args.keys().find(|arg| !params.contains_key(arg)) {
            return Err(RunError::UnknownCallArg {
                node: target.clone(),
                arg: arg.to_string(),
            });
        }
        if let Some(param) = params.keys().find(|param| args.get(param).is_none()) {
            return Err(RunError::MissingCallArg {
                node: target.clone(),
                param: param.to_string(),
            });
        }

        Self::eval_args(ctx, types, params, args, |arg, error| {
            RunError::CallArgType {
                node: target.clone(),
                arg,
                error,
            }
        })
    }

    /// Evaluates `args`, in the order written, and gives each of `params` its value, in the
    /// order they are declared. There is an arg for each param and no other. `type_error` makes
    /// the error for a value that is not of its param's type.
    fn eval_args(
        ctx: &mut BoaCtx,
        types: &TypeScope,
        params: &dialogue::Params,
        args: &CallArgs,
        type_error: impl Fn(String, Box<PathError>) -> RunError,
    ) -> Result<CallParams, RunError> {
        let mut values = Vec::with_capacity(args.len());
        for (name, expression) in args {
            let param_type = params.get(name).expect("every arg is a param").param_type();
            let value = ctx
                .eval_arg(expression, param_type, types)?
                .map_err(|error| type_error(name.to_string(), Box::new(error)))?;
            values.push((name, value));
        }
        Ok(params
            .keys()
            .map(|param| {
                let index = values
                    .iter()
                    .position(|(name, _)| *name == param)
                    .expect("every param has an arg");
                (param.clone(), values.swap_remove(index).1)
            })
            .collect())
    }

    /// Records the shown message as completed when it typed out, if it has.
    ///
    /// The view works out when a message typed out from its fast forward so far, so this has
    /// to be done before fast forward is committed to it: the time committed after it typed
    /// out would otherwise move that time.
    fn settle_message(engine: &Engine, data: &mut super::data::Data, files: &Files) {
        // No line has been visited yet (or none is left), so no message is shown.
        if data.current_message_mut(files).is_none() {
            return;
        }
        let completed_at = View::new(engine, data, files)
            .as_message()
            .and_then(|message| message.completed_at());
        if let Some(completed_at) = completed_at
            && let Some(message) = data.current_message_mut(files)
            && !message.is_completed()
        {
            message.complete(completed_at);
        }
    }

    /// Ends the current stretch of fast forward, adding the time it ran to the current line's
    /// message. Re-entering keeps fast forward on, counting again from now; otherwise it is
    /// released. Does nothing outside fast forward.
    fn commit_fast_forward(
        engine: &Engine,
        data: &mut super::data::Data,
        files: &Files,
        re_enter: bool,
    ) {
        Self::settle_message(engine, data, files);
        let now = data.clock.now();
        let start = if re_enter {
            data.playback.restart_fast_forward(now)
        } else {
            data.playback.release_fast_forward()
        };
        let Some(start) = start else {
            return;
        };
        let elapsed = now.since(start);

        // A line without a message (or none yet, before the first line) has nothing to add
        // the time to.
        let committed = match data.current_line_type(files) {
            Some(LineType::Message(_)) => data
                .latest_visit_mut::<MessageVisit>()
                .map(|visit| visit.message_mut().commit_fast_forward(elapsed)),
            Some(LineType::Confirm(_)) => data
                .latest_visit_mut::<ConfirmVisit>()
                .map(|visit| visit.message.commit_fast_forward(elapsed)),
            Some(LineType::Input(_)) => data
                .latest_visit_mut::<InputVisit>()
                .map(|visit| visit.message.commit_fast_forward(elapsed)),
            Some(LineType::Choice(_)) => data
                .latest_visit_mut::<ChoiceVisit>()
                .map(|visit| visit.message_mut().commit_fast_forward(elapsed)),
            Some(LineType::Selection(_)) => data
                .latest_visit_mut::<SelectionVisit>()
                .map(|visit| visit.message_mut().commit_fast_forward(elapsed)),
            Some(LineType::Wait(_)) => data
                .latest_visit_mut::<WaitVisit>()
                .map(|visit| visit.commit_fast_forward(elapsed)),
            _ => return,
        };
        if committed.is_none() {
            tracing::debug!("No visit of the current line to commit fast forward to");
        }
    }
}

/// How many lines may run, each `goto` jump counted, before one waits for the player.
const MAX_LINES_WITHOUT_WAITING: usize = 10_000;

/// What evaluating a line gives: a visit to record, or the end of the dialogue.
enum LineOutcome {
    Visit(Box<EvaluatedLine>),
    /// An `exit` line ends the dialogue with this code; it is not recorded as a visit.
    Exit(u8),
}

#[derive(Debug)]
enum ContinueReason {
    Skip,
    ControlLine,
    /// The node a choice opened has returned, so the choice, now the current line, runs again.
    Reopen,
}

/// The error of a `line` whose `expression` did not give data to keep.
fn not_data(line: &str, expression: &JsExpression, error: NotData) -> RunError {
    RunError::InvalidValue(format!(
        "{line} must give data, but '{expression}' gave {error}"
    ))
}

/// The exit code `value` names, if it is a number that is an integer from 0 to 255.
///
/// Stricter than JavaScript's `ToUint8`, which wraps 300 to 44 and turns `undefined` or `NaN`
/// into 0: a mistake in an `exit` expression would end the dialogue as if it had succeeded.
fn exit_code_of(value: &PlainValue) -> Option<u8> {
    let n = value.as_number()?;
    (n.fract() == 0.0 && (0.0..=255.0).contains(&n)).then_some(n as u8)
}

#[derive(Debug)]
pub enum Action {
    Advance,
    ToggleFastForward,
    Skip,
    Confirm(bool),
    Select(ItemKey),
    /// Selects (`true`) or unselects (`false`) an item of a selection. Doing it again changes
    /// nothing. Selecting gives quantity 1, unless the item already has a quantity.
    SetSelected(ItemKey, bool),
    /// Sets the quantity of an item of a selection; 0 unselects it. It is the quantity itself,
    /// not a change to it, so doing it again changes nothing.
    SetQuantity(ItemKey, i64),
    /// Commits a selection's selected items, and advances.
    Commit,
    /// Submits the whole text the player answers an input with, and advances if it is taken.
    ///
    /// An answer that is refused is not a rejected action: the question stays open, and
    /// [`InputView::refusal`](crate::InputView::refusal) says why.
    Submit(String),
    /// Goes back to the last choice that a node is open over ([`Runner::layers`]): the node ends,
    /// with those it called, wherever it is, and the choice is reached again. What the node did,
    /// such as the values it `set`, stays done.
    ///
    /// Rejected if there is no such choice, or while an event is awaited.
    Cancel,
    /// The host has done what the event `id` asked. The dialogue goes on if it waits for the
    /// event (an `await` line).
    ///
    /// `result` is the event's, of the type it declares, and `None` for an event that declares
    /// none. The action is rejected, and the event stays to be completed, if it does not fit.
    Complete {
        id: EventId,
        result: Option<serde_json::Value>,
    },
}

#[cfg(test)]
mod choice_call_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visit::{SelectionError, TotalRange};
    use crate::visit_log::LineVisits;
    use crate::{ArgChange, ArgError, Dialogue, DialogueCtx, Engine};
    use crate::{MarkedText, SpanKind};
    use dialogue::{FaceTag, MessageKind};

    fn with_args(args: &str) -> DialogueCtx {
        DialogueCtx::builder().args(Some(args)).unwrap().build()
    }

    fn runner_with_args(raw_dialogue: &str, args: &str) -> Result<Runner, StartError> {
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        Runner::new(Engine::default(), dialogue, with_args(args))
    }

    /// The arg changes of a dialogue that sent no event since the last call.
    fn take_arg_changes(runner: &mut Runner) -> Vec<ArgChange> {
        match runner.take_outputs().as_slice() {
            [] => Vec::new(),
            [Output::ArgsChanged(changes)] => changes.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn test_arg_mutation_is_detected() {
        let mut runner = runner_with_args(
            r#"
params:
  count: mut integer
  name: string
nodes:
  main:
  - set: { count: count + 1 }
  - set: { count: count + 1 }
  - confirm: OK?
  - set: { count: 10 }
  - set: { count: 10 }
"#,
            r#"{"count": 1, "name": "a"}"#,
        )
        .unwrap();

        // Instantiating runs up to the confirm. The two changes are combined into one.
        assert_eq!(
            take_arg_changes(&mut runner),
            vec![ArgChange {
                key: "count".into(),
                old: ArgValue::from(1),
                new: ArgValue::from(3),
            }]
        );
        assert!(take_arg_changes(&mut runner).is_empty());

        runner.dispatch(Action::Skip).unwrap();
        runner.dispatch(Action::Confirm(true)).unwrap();
        assert_eq!(
            take_arg_changes(&mut runner),
            vec![ArgChange {
                key: "count".into(),
                old: ArgValue::from(3),
                new: ArgValue::from(10),
            }]
        );
        assert_eq!(
            runner.args(),
            [
                ("count".to_owned(), ArgValue::from(10)),
                ("name".to_owned(), ArgValue::from("a"))
            ]
        );
        assert_eq!(runner.args_json(), r#"{"count":10,"name":"a"}"#);
    }

    const PLAYER: &str = r#"
types:
  Quest:
    id: string
    reward: integer
  Player:
    name: string
    note?: string
    bag: map<integer>
    quests: list<Quest>
params:
  player: mut Player
  gold: mut integer
nodes:
  main:
  - confirm: Set?
  - set:
      LINES
  - confirm: OK?
"#;
    const PLAYER_ARGS: &str =
        r#"{"player": {"name": "a", "bag": {"potion": 2}, "quests": []}, "gold": 5}"#;

    /// Runs a `set` of `lines`, each `target: value`, in the args of [`PLAYER_ARGS`].
    fn set_player(lines: &[&str]) -> (Runner, Result<(), RunError>) {
        let raw_dialogue = PLAYER.replace("LINES", &lines.join("\n      "));
        let mut runner = runner_with_args(&raw_dialogue, PLAYER_ARGS).unwrap();
        runner.dispatch(Action::Skip).unwrap();
        let result = runner.dispatch(Action::Confirm(true));
        (
            runner,
            result.map(|dispatched| assert!(dispatched.is_accepted())),
        )
    }

    #[test]
    fn set_gives_params_and_values_in_them_their_values() {
        let (mut runner, result) = set_player(&[
            "player.bag.potion: player.bag.potion - 1",
            "player.bag.ether: 3",
            "player.quests: '[...player.quests, { id: \"q\", reward: 10 }]'",
            // Given last, but shown where the type declares it.
            "player.note: '\"hi\"'",
            // Read before the potions change.
            "gold: gold + player.bag.potion",
        ]);
        result.unwrap();
        let args = r#"{"player":{"name":"a","note":"hi","bag":{"potion":1,"ether":3},"quests":[{"id":"q","reward":10}]},"gold":7}"#;
        assert_eq!(runner.args_json(), args);
        // One change for each param, whatever is set in it.
        let changes = take_arg_changes(&mut runner);
        assert_eq!(changes.len(), 2);
        assert_eq!((&*changes[0].key, &*changes[1].key), ("player", "gold"));
        assert_eq!(
            changes[0].old.to_string(),
            r#"{"name":"a","bag":{"potion":2},"quests":[]}"#
        );
    }

    #[test]
    fn set_reads_every_value_before_it_sets_any() {
        let runner = runner_with_args(
            "params:\n  a: mut integer\n  b: mut integer\nnodes:\n  main:\n  - set: { a: b, b: a }\n",
            r#"{"a": 1, "b": 2}"#,
        )
        .unwrap();
        assert_eq!(runner.args_json(), r#"{"a":2,"b":1}"#);
    }

    #[test]
    fn a_set_that_fails_sets_nothing() {
        for (line, expected) in [
            (
                "player.bag.potion: '\"1\"'",
                "set of 'player.bag.potion' expects a safe integer, got string",
            ),
            (
                "player.bag: '({ potion: 1.5 })'",
                "set of 'player.bag' at .potion expects a safe integer, got number",
            ),
            (
                "player.quests: '[{ id: \"q\" }]'",
                "set of 'player.quests' at [0] lacks field 'reward' of type Quest",
            ),
            ("player.name: nowhere()", "nowhere is not defined"),
        ] {
            let (mut runner, result) = set_player(&["gold: 6", line]);
            let error = result.unwrap_err().to_string();
            assert!(error.contains(expected), "{line}: {error}");
            assert!(take_arg_changes(&mut runner).is_empty(), "{line}");
        }
    }

    #[test]
    fn set_needs_something_to_set_a_value_in() {
        let error = runner_with_args(
            "params:\n  bags: mut map<map<integer>>\nnodes:\n  main:\n  - set: { bags.a.potion: 1 }\n",
            r#"{"bags": {}}"#,
        )
        .err()
        .expect("there is no bag");
        assert_eq!(
            error.to_string(),
            "set of 'bags.a.potion': there is no 'bags.a' to set it in"
        );
    }

    /// An expression can call what changes objects, but the args it reads are frozen copies.
    #[test]
    fn expressions_cannot_change_args() {
        let mut runner = runner_with_args(
            r#"
params:
  bag: mut map<integer>
  gold: mut integer
nodes:
  main:
  - id: before
    compute: bag
  - id: written
    compute: '[Reflect.set(bag, "potion", 9), Reflect.set(globalThis, "gold", 9)].join()'
  - set: { bag.potion: 1 }
  - confirm: OK?
"#,
            r#"{"bag": {"potion": 2}, "gold": 5}"#,
        )
        .unwrap();
        assert_eq!(runner.args_json(), r#"{"bag":{"potion":1},"gold":5}"#);
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines[1].value, "false,false", "nothing is written");
            assert(bag === bag, "reading a value twice gives the same object");
            assert_eq(bag.potion, 1, "the current value");
            assert_eq(lines.before.value.potion, 2, "the value when it was computed");
            "#,
        );
    }

    #[test]
    fn code_in_strings_is_not_run() {
        for code in [
            "eval(\"1\")",
            "(0, eval)(\"1\")",
            "Function(\"return 1\")()",
            "(x => x).constructor(\"return 1\")()",
        ] {
            let error = run_to_exit(&format!("  - id: c\n    compute: '{code}'\n")).unwrap_err();
            assert!(
                error.contains("a dialogue cannot run code from a string"),
                "{code}: {error}"
            );
        }
    }

    #[test]
    fn compute_must_give_data() {
        for (code, expected) in [
            ("x => x", "'x => x' gave a function"),
            ("[new Map()]", "gave an object that is neither"),
            ("Promise.resolve(1)", "gave an object that is neither"),
        ] {
            let error = run_to_exit(&format!("  - id: c\n    compute: '{code}'\n")).unwrap_err();
            assert!(error.contains(expected), "{code}: {error}");
        }
    }

    #[test]
    fn return_must_give_data() {
        for (code, expected) in [
            (
                "x => x",
                "return must give data, but 'x => x' gave a function",
            ),
            ("new Date()", "gave an object that is neither"),
        ] {
            let error = run_to_exit(&format!("  - return: '{code}'\n")).unwrap_err();
            assert!(error.contains(expected), "{code}: {error}");
        }
    }

    /// What lines keep is no JavaScript value, but reading it twice gives the same one.
    #[test]
    fn kept_values_are_the_same_object_each_time() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: made
    compute: '({ list: [1, 2], at: Temporal.Now.instant() })'
  - id: called
    call: give
  - id: again
    call: give
  - if: self.visited_count < 1
    goto: called
  - message: done
  give:
  - return: '[{ n: 1 }, 5n]'
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.boa_ctx.eval_for_assert(
            r#"
            assert(lines.made.value === lines.made.value, "a compute");
            assert(lines[0].value.at === lines.made.value.at, "a part of it");
            assert(lines.called.returned === lines.called.returned, "a return");
            assert(lines.called.returned !== lines.again.returned, "another line");
            assert_eq(lines.called.returned[0].n, 1, "what is in it");
            assert_eq(lines.called.returned[1], 5n, "a bigint");
            assert(Object.isFrozen(lines.called.returned[0]), "frozen");
            "#,
        );
    }

    /// The state leads to the engine's objects and they to it, but nothing keeps them alive.
    #[test]
    fn a_dropped_runner_is_freed() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - id: a\n    compute: '[1]'\n  - if: self.id === null && lines.a.value[0] === 1\n    confirm: OK?\n"
            .parse()
            .unwrap();
        let runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let data = std::rc::Rc::downgrade(&runner.store.data);
        drop(runner);
        crate::boa_ctx::collect_garbage();
        assert!(data.upgrade().is_none());
    }

    /// A line visited again has the value of the latest visit, not the copy made of an earlier one.
    #[test]
    fn a_new_visit_gives_a_new_value() {
        let mut runner = runner_with_args(
            r#"
params: { seen: mut list<integer> }
nodes:
  main:
  - id: size
    compute: '[seen.length]'
  - set: { seen: '[...seen, lines.size.value[0]]' }
  - if: seen.length < 3
    goto: size
  - confirm: OK?
"#,
            r#"{"seen": []}"#,
        )
        .unwrap();
        runner.update_view();
        assert_eq!(runner.args_json(), r#"{"seen":[0,1,2]}"#);
    }

    #[test]
    fn test_compound_args_are_checked() {
        let error = runner_with_args(
            "types:\n  Quest:\n    id: string\nparams:\n  quest: Quest\nnodes:\n  main: []\n",
            r#"{"quest": {"id": "a", "extra": true}}"#,
        )
        .err()
        .expect("the host's value should be refused");
        assert!(
            error
                .to_string()
                .contains("arg 'quest' has field 'extra', which type Quest does not declare"),
            "{error}"
        );
    }

    #[test]
    fn test_no_args_given_is_the_same_as_an_empty_object() {
        let raw_dialogue = "params:\n  hp: integer\nnodes:\n  main: []\n";
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
            .err()
            .expect("a declared arg must be given");
        assert!(
            matches!(error, StartError::Args(ArgsError::Invalid(ref errors)) if errors == &[ArgError::Missing("hp".into())]),
            "{error:?}"
        );

        // A dialogue without args runs with or without `{}`.
        for args in [None, Some("{}")] {
            let dialogue: Dialogue = "nodes:\n  main: []\n".parse().unwrap();
            let ctx = DialogueCtx::builder().args(args).unwrap().build();
            let runner = Runner::new(Engine::default(), dialogue, ctx).unwrap();
            assert_eq!(runner.args_json(), "{}");
        }
    }

    #[test]
    fn fast_forward_stays_on_when_the_dialogue_moves_to_the_next_line() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - message: hi\n  - message: there\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();

        assert!(
            runner
                .dispatch(Action::ToggleFastForward)
                .unwrap()
                .is_accepted()
        );
        runner
            .advance_time(std::time::Duration::from_secs(60))
            .unwrap();
        assert!(runner.dispatch(Action::Advance).unwrap().is_accepted());
        runner.update_view();

        let data = runner.store.data.borrow();
        assert_eq!(data.call_stack.current_line_position().index(), Some(1));
        assert!(
            data.playback.is_fast_forward(),
            "fast forward is still held on the next line"
        );
    }

    #[test]
    fn test_fast_forward_is_released_on_a_choice_without_a_message() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - choice: [a, b]\n".parse().unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();

        assert!(
            runner
                .dispatch(Action::ToggleFastForward)
                .unwrap()
                .is_accepted(),
            "entering fast forward"
        );
        assert!(runner.store.data.borrow().playback.is_fast_forward());
        assert!(
            runner
                .dispatch(Action::ToggleFastForward)
                .unwrap()
                .is_accepted(),
            "releasing fast forward"
        );
        assert!(!runner.store.data.borrow().playback.is_fast_forward());
    }

    #[test]
    fn test_selection_is_selected_unselected_and_committed() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: pick
    selection:
      sword: Sword
      shield: Shield
      potion: Potion
    options:
      message:
        texts: Pick up to two
      initial: [potion]
      min: 1
      max: 2
  - message: done
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let key = |name: &str| -> ItemKey { name.parse().unwrap() };
        let selected = |runner: &mut Runner| -> Vec<String> {
            runner.update_view();
            let view = runner.view.as_selection().expect("a selection is shown");
            view.selected_keys().map(|key| key.to_string()).collect()
        };

        // The items wait for the message to be shown in full.
        assert_eq!(
            runner.dispatch(Action::SetSelected(key("sword"), true)),
            Ok(Dispatched::Rejected(Rejection::Typing))
        );
        assert!(runner.dispatch(Action::Skip).unwrap().is_accepted());
        assert_eq!(selected(&mut runner), ["potion"]);
        runner
            .boa_ctx
            .eval_for_assert(r#"assert_eq(lines.pick.selected, undefined, "not committed yet");"#);

        assert!(
            runner
                .dispatch(Action::SetSelected(key("sword"), true))
                .unwrap()
                .is_accepted()
        );
        let rejected = |rejection| Ok(Dispatched::Rejected(rejection));
        assert_eq!(
            runner.dispatch(Action::SetSelected(key("shield"), true)),
            rejected(Rejection::Selection(SelectionError::MaxReached { max: 2 }))
        );
        assert_eq!(
            runner.dispatch(Action::SetSelected(key("axe"), true)),
            rejected(Rejection::Selection(SelectionError::UnknownKey(key("axe"))))
        );
        // Not committed, so the line waits.
        assert_eq!(
            runner.dispatch(Action::Advance),
            rejected(Rejection::NotCommitted)
        );
        assert!(
            runner
                .dispatch(Action::SetSelected(key("potion"), false))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetSelected(key("potion"), false))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetSelected(key("shield"), true))
                .unwrap()
                .is_accepted()
        );
        assert_eq!(selected(&mut runner), ["sword", "shield"]);
        {
            let view = runner.view.as_selection().unwrap();
            assert!(view.can_commit());
            assert!(!view.can_select_more());
        }

        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.update_view();
        assert!(matches!(runner.view, View::Message(_)), "{:?}", runner.view);
        assert_eq!(
            runner.dispatch(Action::Commit),
            rejected(Rejection::NoSelection)
        );
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(JSON.stringify(prev.selected), '["sword","shield"]', "committed keys");
            assert_eq(prev.selected_at instanceof Temporal.Instant, true, "selected_at is an Instant");
            assert_eq(JSON.stringify(prev.quantities), '{"sword":1,"shield":1}', "each is 1");
        "#,
        );
    }

    #[test]
    fn test_selection_with_quantities_buys_and_sells() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: shop
    selection:
      potion: Potion
      ether: Ether
      elixir: Elixir
    options:
      quantity:
        min: -20
        max: 20
        items:
          ether: { min: 0, max: 5 }
      initial: { potion: 3 }
  - message: done
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let key = |name: &str| -> ItemKey { name.parse().unwrap() };

        runner.update_view();
        {
            let view = runner.view.as_selection().expect("a selection is shown");
            let potion = view.item(&key("potion")).unwrap();
            assert_eq!(potion.quantity(), 3);
            assert_eq!((potion.range().min, potion.range().max), (-20, 20));
            let ether = view.item(&key("ether")).unwrap();
            assert_eq!((ether.range().min, ether.range().max), (0, 5));
            assert!(!view.can_decrease(&key("ether")));
            assert!(view.can_increase(&key("ether")));
        }

        assert!(
            runner
                .dispatch(Action::SetQuantity(key("potion"), -20))
                .unwrap()
                .is_accepted()
        );
        assert!(
            !runner
                .dispatch(Action::SetQuantity(key("potion"), -21))
                .unwrap()
                .is_accepted()
        );
        assert!(
            !runner
                .dispatch(Action::SetQuantity(key("ether"), -1))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("ether"), 5))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("ether"), 5))
                .unwrap()
                .is_accepted()
        );
        // Selecting an item that has a quantity keeps it.
        assert!(
            runner
                .dispatch(Action::SetSelected(key("ether"), true))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetSelected(key("elixir"), true))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("elixir"), 0))
                .unwrap()
                .is_accepted()
        );

        runner.update_view();
        {
            let view = runner.view.as_selection().unwrap();
            assert!(!view.can_increase(&key("ether")));
            assert!(!view.can_decrease(&key("potion")));
        }
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.update_view();
        assert!(matches!(runner.view, View::Message(_)), "{:?}", runner.view);
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(JSON.stringify(prev.quantities), '{"potion":-20,"ether":5}', "quantities");
            assert_eq(JSON.stringify(prev.selected), '["potion","ether"]', "selected keys");
        "#,
        );
    }

    #[test]
    fn test_selection_commits_only_with_min_selected() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - selection: [a, b]\n    options:\n      min: 1\n  - if: 'prev.selected.includes(\"1\")'\n    message: b\n  - message: end\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();

        runner.update_view();
        assert!(!runner.view.as_selection().unwrap().can_commit());
        assert!(!runner.dispatch(Action::Commit).unwrap().is_accepted());
        assert!(
            runner
                .dispatch(Action::SetSelected("1".parse().unwrap(), true))
                .unwrap()
                .is_accepted()
        );
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.update_view();
        let message = runner.view.as_message().expect("a message is shown");
        assert_eq!(message.text(), "b", "prev.selected has \"1\"");
    }

    #[test]
    fn test_selection_total_and_valid_decide_the_commit() {
        let dialogue: Dialogue = r#"
params: { gold: integer, room: integer }
nodes:
  main:
  - selection:
      potion: Potion
      ether: Ether
    options:
      quantity:
        min: -9
        max: 9
        total: { min: 1, max: room }
      valid: 'gold >= 50 * (self.quantities.potion ?? 0) + 200 * (self.quantities.ether ?? 0)'
  - message: done
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(
            Engine::default(),
            dialogue,
            with_args(r#"{"gold": 100, "room": 4}"#),
        )
        .unwrap();
        let key = |name: &str| -> ItemKey { name.parse().unwrap() };

        runner.update_view();
        {
            let view = runner.view.as_selection().expect("a selection is shown");
            assert_eq!(view.total(), 0);
            assert_eq!(
                view.total_range(),
                TotalRange {
                    min: Some(1),
                    max: Some(4)
                }
            );
            // 0 is below the total's min, but it may move toward it.
            assert!(!view.can_commit());
            assert!(view.can_increase(&key("potion")));
            assert!(!view.can_decrease(&key("potion")));
        }
        assert!(!runner.dispatch(Action::Commit).unwrap().is_accepted());
        // Over the total's max.
        assert!(
            !runner
                .dispatch(Action::SetQuantity(key("potion"), 5))
                .unwrap()
                .is_accepted()
        );
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("potion"), 4))
                .unwrap()
                .is_accepted()
        );

        // 4 potions cost 200: refused, and the selection stays open.
        runner.update_view();
        assert!(runner.view.as_selection().unwrap().can_commit());
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.update_view();
        {
            let view = runner.view.as_selection().expect("still the selection");
            assert!(view.is_rejected());
            assert!(!view.is_committed());
        }
        runner
            .boa_ctx
            .eval_for_assert("assert_eq(self.selected, undefined, 'not committed');");

        // Selling an ether makes room for one more potion, and pays for them.
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("ether"), -1))
                .unwrap()
                .is_accepted()
        );
        runner.update_view();
        assert!(!runner.view.as_selection().unwrap().is_rejected());
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("potion"), 5))
                .unwrap()
                .is_accepted()
        );
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.update_view();
        assert!(matches!(runner.view, View::Message(_)), "{:?}", runner.view);
        runner.boa_ctx.eval_for_assert(
            r#"assert_eq(JSON.stringify(prev.quantities), '{"potion":5,"ether":-1}', "quantities");"#,
        );
    }

    #[test]
    fn test_selection_valid_must_give_a_boolean_and_total_bounds_an_integer() {
        let run = |options: &str| {
            let dialogue: Dialogue = format!(
                "nodes:\n  main:\n  - selection: [a]\n    options:\n{options}\n  - message: done\n"
            )
            .parse()
            .unwrap_or_else(|error| panic!("{options}: {error}"));
            Runner::new(Engine::default(), dialogue, DialogueCtx::default())
        };

        // Not a refusal: the dialogue fails, with the commit undone.
        let mut runner = run("      valid: '1'").unwrap();
        let error = runner.dispatch(Action::Commit).unwrap_err();
        assert_eq!(
            error.to_string(),
            "selection valid must evaluate to a boolean, but '1' evaluated to 1 (number)"
        );
        runner
            .boa_ctx
            .eval_for_assert("assert_eq(self.selected, undefined, 'the commit is undone');");

        for (options, expected) in [
            (
                "      quantity:\n        total: { max: '0.5' }",
                "selection quantity.total.max must be an integer from -9007199254740991 to 9007199254740991, but '0.5' evaluated to 0.5",
            ),
            (
                "      quantity:\n        total: { min: '2', max: 1 }",
                "selection quantity.total.min (2) must not be above quantity.total.max (1)",
            ),
        ] {
            let error = run(options)
                .err()
                .unwrap_or_else(|| panic!("{options} should fail"))
                .to_string();
            assert!(error.contains(expected), "{options}: {error}");
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn test_choice_items_come_from_an_expression_each_visit() {
        let dialogue: Dialogue = r#"
types:
  Quest: { id: string, en: string, ja: string }
params:
  quests: mut list<Quest>
nodes:
  main:
  - id: board
    choice: '[...quests.map(q => ({ key: q.id, text: { en: q.en, ja: q.ja } })), { key: "later", text: "Later" }]'
    options:
      default: later
      timeout: 2.0
  - if: lines.board.selected === "later"
    exit: 1
  - set:
      quests: '[...quests, { id: "bandits", en: "Bandits", ja: "盗賊退治" }]'
  - goto: board
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(
            Engine::default(),
            dialogue,
            with_args(r#"{"quests": [{"id": "wolves", "en": "Wolves", "ja": "狼退治"}]}"#),
        )
        .unwrap();
        let choices = |runner: &mut Runner| {
            runner.update_view();
            let choices = runner.view.choices().expect("a choice is shown");
            choices
                .iter()
                .map(|item| (item.key().to_string(), item.text().to_owned()))
                .collect::<Vec<_>>()
        };
        let pair = |key: &str, text: &str| (key.to_owned(), text.to_owned());

        assert_eq!(
            choices(&mut runner),
            [pair("wolves", "Wolves"), pair("later", "Later")]
        );
        assert!(
            runner
                .dispatch(Action::Select("wolves".parse().unwrap()))
                .unwrap()
                .is_accepted()
        );
        assert_eq!(
            choices(&mut runner),
            [
                pair("wolves", "Wolves"),
                pair("bandits", "Bandits"),
                pair("later", "Later")
            ]
        );
        // The default is picked when the time is up.
        runner
            .advance_time(std::time::Duration::from_secs(3))
            .unwrap();
        runner.update_view();
        assert!(runner.dispatch(Action::Advance).unwrap().is_accepted());
        runner.update_view();
        assert_eq!(runner.view, View::Terminated(1));
    }

    #[test]
    fn test_choice_items_from_an_expression_are_checked() {
        for (choice, options, expected) in [
            (
                "'[]'",
                "",
                "choice items from '[]': it gave none, but a choice needs at least one",
            ),
            (
                "'({})'",
                "",
                "choice items from '({})': it must give an array of items",
            ),
            (
                "'[{ key: \"a\", text: \"A\", max: 1 }]'",
                "",
                "item [0] has 'max', which is not one of key, text, enabled",
            ),
            (
                "'[{ key: \"a\", text: \"A\" }]'",
                "      default: b",
                "have no 'b', which options.default names",
            ),
            (
                "'[{ key: \"a\", text: \"A\", enabled: 1 }]'",
                "",
                "item [0] 'a' enabled must be a boolean, but it is 1",
            ),
            (
                "'[{ key: \"a\", text: \"A\", enabled: false }]'",
                "",
                "choice has no item that can be selected",
            ),
            (
                "'[{ key: \"a\", text: \"A\" }, { key: \"b\", text: \"B\", enabled: false }]'",
                "      default: b",
                "have 'b' not enabled, which options.default names",
            ),
        ] {
            let options = if options.is_empty() {
                String::new()
            } else {
                format!("    options:\n{options}\n")
            };
            let dialogue: Dialogue = format!("nodes:\n  main:\n  - choice: {choice}\n{options}")
                .parse()
                .unwrap_or_else(|error| panic!("{choice}: {error}"));
            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap_or_else(|| panic!("{choice} should fail"))
                .to_string();
            assert!(error.contains(expected), "{choice}: {error}");
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn test_selection_items_come_from_an_expression_each_visit() {
        let dialogue: Dialogue = r#"
types:
  Item: { id: string, en: string, ja: string, count: integer }
params:
  bag: mut list<Item>
nodes:
  main:
  - id: sell
    selection: 'bag.map(item => ({ key: item.id, text: { en: item.en, ja: item.ja }, min: -item.count, initial: item.id === "ether" ? -1 : 0 }))'
    options:
      quantity:
        max: 0
  - id: sold
    compute: JSON.stringify(lines.sell.quantities)
  - set:
      bag: '[...bag, { id: "elixir", en: "Elixir", ja: "エリクサー", count: 2 }]'
  - goto: sell
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, with_args(r#"{"bag": [{"id": "potion", "en": "Potion", "ja": "ポーション", "count": 3}, {"id": "ether", "en": "Ether", "ja": "エーテル", "count": 1}]}"#)).unwrap();
        let key = |name: &str| -> ItemKey { name.parse().unwrap() };
        let items = |runner: &mut Runner| {
            runner.update_view();
            let view = runner.view.as_selection().expect("a selection is shown");
            view.items()
                .iter()
                .map(|item| {
                    let range = (item.range().min, item.range().max);
                    (
                        item.key().to_string(),
                        item.text().to_owned(),
                        range,
                        item.quantity(),
                    )
                })
                .collect::<Vec<_>>()
        };

        assert_eq!(
            items(&mut runner),
            [
                ("potion".to_owned(), "Potion".to_owned(), (-3, 0), 0),
                ("ether".to_owned(), "Ether".to_owned(), (-1, 0), -1),
            ]
        );
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("potion"), -3))
                .unwrap()
                .is_accepted()
        );
        assert!(
            !runner
                .dispatch(Action::SetQuantity(key("elixir"), -1))
                .unwrap()
                .is_accepted()
        );
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.boa_ctx.eval_for_assert(
            r#"assert_eq(lines.sold.value, '{"potion":-3,"ether":-1}', "quantities");"#,
        );

        // Reached again, with what the bag holds then.
        let keys: Vec<String> = items(&mut runner).into_iter().map(|item| item.0).collect();
        assert_eq!(keys, ["potion", "ether", "elixir"]);
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("elixir"), -2))
                .unwrap()
                .is_accepted()
        );
    }

    #[test]
    fn test_selection_items_from_an_expression_are_checked() {
        for (selection, options, expected) in [
            ("'3'", "", "it must give an array of items, but it gave 3"),
            (
                "'[1]'",
                "",
                "item [0] must be an object with a key and a text, but it is 1",
            ),
            (
                "'[{ text: \"A\" }]'",
                "",
                "item [0] key must be a string, but it is undefined",
            ),
            (
                "'[{ key: \"\", text: \"A\" }]'",
                "",
                "item [0] key '' is not a valid key",
            ),
            (
                "'[{ key: \"a\", text: \"A\", count: 2 }]'",
                "",
                "item [0] has 'count', which is not one of key, text, min, max, initial",
            ),
            (
                "'[{ key: \"a\" }]'",
                "",
                "item [0] 'a' text must be a string, or an object of language tag to string, but it is undefined",
            ),
            (
                "'[{ key: \"a\", text: { xx_bad: \"A\" } }]'",
                "",
                "text has 'xx_bad', which is not a language tag",
            ),
            (
                "'[{ key: \"a\", text: \"A\" }, { key: \"a\", text: \"B\" }]'",
                "",
                "items must have unique keys, but 'a' is at both [0] and [1]",
            ),
            (
                "'[{ key: \"a\", text: \"A\", max: 3 }]'",
                "",
                "item [0] 'a' has max, which needs options.quantity",
            ),
            (
                "'[{ key: \"a\", text: \"A\", min: 1 }]'",
                "      quantity: {}",
                "item [0] 'a' min must be an integer from -9007199254740991 to 0, but it is 1",
            ),
            (
                "'[{ key: \"a\", text: \"A\", initial: 0.5 }]'",
                "",
                "item [0] 'a' initial must be a boolean or an integer",
            ),
            (
                "'[{ key: \"a\", text: \"A\" }]'",
                "      min: 2",
                "selection min 2 is above the 1 items",
            ),
            (
                "'[{ key: \"a\", text: \"A\", initial: true }, { key: \"b\", text: \"B\", initial: true }]'",
                "      max: 1",
                "start with 2 selected, but max is 1",
            ),
        ] {
            let options = if options.is_empty() {
                String::new()
            } else {
                format!("    options:\n{options}\n")
            };
            let dialogue: Dialogue =
                format!("nodes:\n  main:\n  - selection: {selection}\n{options}")
                    .parse()
                    .unwrap_or_else(|error| panic!("{selection}: {error}"));
            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap_or_else(|| panic!("{selection} should fail"))
                .to_string();
            assert!(error.contains(expected), "{selection}: {error}");
            assert!(error.starts_with("selection"), "{selection}: {error}");
        }
    }

    #[test]
    fn test_selection_items_from_an_expression_may_be_none() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - selection: '[]'\n  - exit: 'lines[0].selected.length + 3'\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(runner.view.as_selection().unwrap().items().is_empty());
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());
        runner.update_view();
        assert_eq!(runner.view, View::Terminated(3));
    }

    #[test]
    fn test_selection_bounds_are_evaluated_each_visit() {
        let dialogue: Dialogue = r#"
params: { stock: mut integer, gold: integer }
nodes:
  main:
  - id: shop
    selection:
      potion: Potion
      ether: Ether
    options:
      quantity:
        min: -stock
        max: 20
        items:
          ether: { min: 0, max: 'Math.floor(gold / 50)' }
      initial: { potion: -3 }
  - set: { stock: 5 }
  - goto: shop
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(
            Engine::default(),
            dialogue,
            with_args(r#"{"stock": 2, "gold": 120}"#),
        )
        .unwrap();
        let key = |name: &str| -> ItemKey { name.parse().unwrap() };
        let range = |runner: &mut Runner, name: &str| {
            runner.update_view();
            let view = runner.view.as_selection().expect("a selection is shown");
            let item = view.item(&key(name)).unwrap();
            (item.range().min, item.range().max, item.quantity())
        };

        // -3 is brought within -stock.
        assert_eq!(range(&mut runner, "potion"), (-2, 20, -2));
        assert_eq!(range(&mut runner, "ether"), (0, 2, 0));
        assert!(
            !runner
                .dispatch(Action::SetQuantity(key("ether"), 3))
                .unwrap()
                .is_accepted()
        );
        assert!(runner.dispatch(Action::Commit).unwrap().is_accepted());

        // Reached again, with more in stock.
        assert_eq!(range(&mut runner, "potion"), (-5, 20, -3));
        assert!(
            runner
                .dispatch(Action::SetQuantity(key("potion"), -5))
                .unwrap()
                .is_accepted()
        );
    }

    #[test]
    fn test_selection_bound_expressions_must_give_an_integer_on_their_side_of_0() {
        for (bounds, expected) in [
            (
                "min: '1.5'",
                "selection quantity.min must be an integer from -9007199254740991 to 0, but '1.5' evaluated to 1.5",
            ),
            (
                "min: '1'",
                "selection quantity.min must be an integer from -9007199254740991 to 0, but '1' evaluated to 1",
            ),
            (
                "max: '-1'",
                "selection quantity.max must be an integer from 0 to 9007199254740991, but '-1' evaluated to -1",
            ),
            ("max: 'undefined'", "but 'undefined' evaluated to undefined"),
            ("max: '\"3\"'", "but '\"3\"' evaluated to \"3\""),
            ("max: '2 ** 60'", "but '2 ** 60' evaluated to"),
            (
                "items:\n          b: { max: '-2' }",
                "selection quantity.items.b.max must be an integer from 0 to",
            ),
        ] {
            let dialogue: Dialogue = format!(
                "nodes:\n  main:\n  - selection: [a]\n    options:\n      quantity:\n        {bounds}\n"
            )
            .replace("[a]", "{a: A, b: B}")
            .parse()
            .unwrap_or_else(|error| panic!("{bounds}: {error}"));
            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap_or_else(|| panic!("{bounds} should fail"))
                .to_string();
            assert!(error.contains(expected), "{bounds}: {error}");
        }
    }

    #[test]
    fn test_confirm() {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .try_init()
            .ok();

        let dialogue: Dialogue = r#"
nodes:
  main:
  - confirm: OK?
"#
        .parse()
        .unwrap();

        let engine = Engine::default();
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();
        runner.dispatch(Action::Skip).unwrap();
        runner.dispatch(Action::Confirm(true)).unwrap();
        dbg!(runner.update_view());
        assert!(matches!(runner.view(), View::Terminated(_)));
    }

    /// The speaker's name and kind of each message of `raw_dialogue`, run with `actors`.
    fn speakers(raw_dialogue: &str, actors: &str) -> Vec<(Option<String>, MessageKind)> {
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        let ctx = DialogueCtx::builder().actors(Some(actors)).unwrap().build();
        let mut runner = Runner::new(Engine::default(), dialogue, ctx).unwrap();
        let mut speakers = Vec::new();
        for _ in 0..100 {
            runner.update_view();
            let view = runner.view();
            if !view.has_message() {
                return speakers;
            }
            let name = view.actor().map(|actor| actor.name().to_owned());
            speakers.push((name, view.message_kind().unwrap()));
            runner.dispatch(Action::Skip).unwrap();
            if !runner
                .dispatch(Action::Confirm(true))
                .unwrap()
                .is_accepted()
            {
                runner.dispatch(Action::Advance).unwrap();
            }
        }
        panic!("the dialogue did not end: {speakers:?}");
    }

    #[test]
    fn messages_are_spoken_by_an_actor_or_by_none() {
        let speakers = speakers(
            r#"
actor:
  count: 2
nodes:
  main:
  - message: It was a quiet night.
  - message: Hello.
    owner: 1
  - confirm: Save the game?
    options:
      message:
        kind: system
"#,
            r#"[{"name": "Alice"}, {"name": "Guide"}]"#,
        );
        assert_eq!(
            speakers,
            [
                (None, MessageKind::Speech),
                (Some("Guide".into()), MessageKind::Speech),
                (None, MessageKind::System),
            ]
        );
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn speaker_is_shown_with_its_id_and_its_name_in_the_language() {
        let actors = r#"[{"name": "Guide"}, {"name": {"en": "Guide", "ja": "ガイド"}}]"#;
        let raw_dialogue = "actor:\n  count: 2\nnodes:\n  main:\n  - message: hi\n    owner: 1\n";
        for (language, name) in [("ja-JP", "ガイド"), ("en", "Guide"), ("fr", "Guide")] {
            let engine = Engine::new(crate::Config::new(language.parse().unwrap()));
            let ctx = DialogueCtx::builder().actors(Some(actors)).unwrap().build();
            let mut runner =
                Runner::new(engine.clone(), raw_dialogue.parse().unwrap(), ctx).unwrap();
            runner.update_view();
            let actor = runner.view().actor().expect("actor 1 speaks");
            // Actor 0 has the same English name: the ID tells them apart.
            assert_eq!(actor.id(), dialogue::Owner::new(1), "{language}");
            assert_eq!(actor.name(), name, "{language}");
        }
    }

    /// The texts of the messages of `raw_dialogue`, run in `language` with a guide whose name
    /// is per language and who has the host's data.
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn texts_with_actors(raw_dialogue: &str, language: &str) -> Vec<String> {
        let actors = r#"[
            {"name": "Alex"},
            {"name": {"en": "Guide", "ja": "ガイド"}, "data": {"portrait": "guide.png"}}
        ]"#;
        let engine = Engine::new(crate::Config::new(language.parse().unwrap()));
        let ctx = DialogueCtx::builder().actors(Some(actors)).unwrap().build();
        let mut runner = Runner::new(engine.clone(), raw_dialogue.parse().unwrap(), ctx).unwrap();
        let mut texts = Vec::new();
        for _ in 0..100 {
            runner.update_view();
            if runner.view().message().is_none() {
                return texts;
            }
            runner.dispatch(Action::Skip).unwrap();
            runner.update_view();
            texts.push(runner.view().message().unwrap().to_owned());
            runner.dispatch(Action::Advance).unwrap();
        }
        panic!("the dialogue did not end: {texts:?}");
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn actors_are_read_from_javascript() {
        let raw_dialogue = r#"
actor:
  count: 2
nodes:
  main:
  - message:
      en: Hi, ${actors[1].name}.
      ja: ${actors[1].name}さん、こんにちは。
  - message: ${actors[1].name} ${actors[1].data.portrait} ${actors.length} ${actors[0].id} ${actors[0].data === undefined}
  - if: actors[1].id === 1
    id: changed
    compute: 'Reflect.set(actors[1], "name", "changed") || Reflect.set(actors[1].data, "portrait", "changed")'
  - message: ${actors[1].name} ${actors[1].data.portrait}
"#;
        // A text of one language gives names in it; a text for every language, in the engine's.
        assert_eq!(
            texts_with_actors(raw_dialogue, "ja"),
            [
                "ガイドさん、こんにちは。",
                "ガイド guide.png 2 0 true",
                "ガイド guide.png"
            ]
        );
        assert_eq!(
            texts_with_actors(raw_dialogue, "en-US"),
            ["Hi, Guide.", "Guide guide.png 2 0 true", "Guide guide.png"]
        );
    }

    #[test]
    fn face_tag_is_of_the_message_shown() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - message: Hm.
    options:
      face_tag: thinking
  - message: Well.
  - confirm: Really?
    options:
      message:
        face_tag: doyagao
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        for expected in [Some(FaceTag::Thinking), None, Some(FaceTag::Doyagao)] {
            runner.update_view();
            assert_eq!(runner.view().face_tag(), expected);
            runner.dispatch(Action::Skip).unwrap();
            runner.dispatch(Action::Advance).unwrap();
        }
    }

    #[test]
    fn system_message_is_shown_as_one() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - message: Saved.\n    options:\n      kind: system\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(runner.view().is_system_message());
        assert_eq!(runner.view().actor(), None);
    }

    #[test]
    fn system_messages_can_be_refused() {
        let with_system = "nodes:\n  main:\n  - message: hi\n  - choice: [a]\n    options:\n      message:\n        texts: Delete your save data?\n        options:\n          kind: system\n";
        let refusing = || {
            DialogueCtx::builder()
                .allow_system_messages(Some(false))
                .build()
        };

        let Err(error) = Runner::new(Engine::default(), with_system.parse().unwrap(), refusing())
        else {
            panic!("a dialogue with system messages was not refused");
        };
        assert_eq!(
            error.to_string(),
            "Dialogue has system messages, but DialogueCtx does not allow them"
        );

        // Allowed by default, and a dialogue without any runs while refusing them.
        assert!(
            Runner::new(
                Engine::default(),
                with_system.parse().unwrap(),
                DialogueCtx::default()
            )
            .is_ok()
        );
        let without = "nodes:\n  main:\n  - message: hi\n".parse().unwrap();
        assert!(Runner::new(Engine::default(), without, refusing()).is_ok());
    }

    #[test]
    fn actor_count_must_match_the_actors_given() {
        let dialogue: Dialogue =
            "actor:\n  count: 1\nnodes:\n  main:\n  - message: hi\n    owner: 0\n"
                .parse()
                .unwrap();
        let Err(error) = Runner::new(Engine::default(), dialogue, DialogueCtx::default()) else {
            panic!("an actor count that does not match was not refused");
        };
        assert_eq!(
            error.to_string(),
            "Dialogue expects 1 actors, but DialogueCtx has 0 actors"
        );
    }

    /// The visible characters of the message after `elapsed`, typed with `config`.
    fn typed_after(config: crate::Config, elapsed: std::time::Duration) -> usize {
        let dialogue: Dialogue = "nodes:\n  main:\n  - message: abcdefghijklmnopqrst\n"
            .parse()
            .unwrap();
        let engine = Engine::new(config);
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();
        runner.advance_time(elapsed).unwrap();
        runner.update_view();
        match runner.view() {
            View::Message(message) => message.visible_chars(),
            view => panic!("expected a message, got {view:?}"),
        }
    }

    #[test]
    fn speed_factor_changes_the_typing_speed() {
        let mut config = crate::Config::default();
        config.typing_mut().set_auto_adjust(false);
        config
            .typing_mut()
            .set_start_delay(std::time::Duration::ZERO);
        let elapsed = std::time::Duration::from_millis(200);

        // English is typed at 30 characters per second by default.
        assert_eq!(typed_after(config.clone(), elapsed), 6);

        config.typing_mut().set_speed_factor(2.0).unwrap();
        assert_eq!(typed_after(config, elapsed), 12);
    }

    #[test]
    fn test_goto() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - goto: 1
  - goto: line_id_123
  - id: line_id_123
    message: ok
"#
        .parse()
        .unwrap();

        let engine = Engine::default();
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
    }

    #[test]
    fn goto_template_resolves_to_index_or_id() {
        for target in ["'${1 + 1}'", "'${\"o\" + \"k\"}'"] {
            let dialogue: Dialogue = format!(
                "nodes:\n  main:\n  - goto: {target}\n  - exit: 1\n  - id: ok\n    message: ok\n"
            )
            .parse()
            .unwrap();

            let mut runner =
                Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
            runner.update_view();
            assert!(matches!(runner.view(), View::Message(_)), "{target}");
        }
    }

    #[test]
    fn goto_target_is_visible_to_js() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - goto: here
  - exit: 1
  - id: here
    goto: '${2 + 2}'
  - exit: 2
  - if: lines[0].target === "here" && lines[2].target === 4
    message: ok
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));

        let source = r#"
            assert_eq(lines[0].target, "here", "An id target should be a string");
            assert_eq(lines[2].target, 4, "An index target should be a number");
            assert_eq(lines[lines[0].target].id, "here", "lines[target] should be the line");
            assert_eq(lines[1].target, undefined, "A non-goto line has no target");
        "#;
        runner.boa_ctx.eval_for_assert(source);
    }

    #[test]
    fn goto_template_to_unknown_line_is_an_error() {
        for (target, message) in [
            ("'${\"nowhere\"}'", "is not a line of node 'main'"),
            ("'${9}'", "is not a line of node 'main'"),
            ("'${\"foo-bar\"}'", "neither a line index nor a line id"),
        ] {
            let dialogue: Dialogue = format!("nodes:\n  main:\n  - goto: {target}\n")
                .parse()
                .unwrap();

            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap();
            assert!(error.to_string().contains(message), "{target}: {error}");
        }
    }

    #[test]
    fn test_call() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - call: foo
  foo: []
"#
        .parse()
        .unwrap();

        let engine = Engine::default();
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert_eq!(runner.view(), &View::Terminated(0));
    }

    #[test]
    fn entered_count_includes_the_visit_being_evaluated() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: c1
    call: foo
  - id: c2
    call: foo
  - if: >-
      lines.c1.returned === 1 && lines.c2.returned === 2
      && lines.c1.entered_count === undefined
    message: ok
  foo:
  - return: self.entered_count
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
    }

    #[test]
    fn entered_count_in_if_is_an_error() {
        for name in ["entered_count", "entered_count_in_call"] {
            let dialogue: Dialogue =
                format!("nodes:\n  main:\n  - if: self.{name} === 1\n    message: never\n")
                    .parse()
                    .unwrap();

            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap()
                .to_string();
            let visited_name = name.replace("entered", "visited");
            assert!(
                error.contains(&format!("self.{name} is not available in if"))
                    && error.contains(&format!("self.{visited_name}")),
                "{error}"
            );
        }
    }

    #[test]
    fn entered_count_in_valid_is_that_of_the_line() {
        // `valid` refuses with any other counts, on the first and the second entering of a
        // call, and in a later call, where the two counts differ.
        for (line, answer) in [("selection: { a: A }", None), ("input: Name?", Some("a"))] {
            let dialogue: Dialogue = format!(
                r#"
params: {{ total: mut integer, in_call: mut integer }}
nodes:
  main:
  - call: ask
  - call: ask
  - message: done
  ask:
    mutates: [total, in_call]
    lines:
    - set: {{ in_call: '0' }}
    - set: {{ total: total + 1, in_call: in_call + 1 }}
    - {line}
      options:
        valid: self.entered_count === total && self.entered_count_in_call === in_call
    - if: in_call < 2
      goto: 1
"#
            )
            .parse()
            .unwrap();
            let args = with_args(r#"{"total": 0, "in_call": 0}"#);
            let mut runner = Runner::new(Engine::default(), dialogue, args).unwrap();

            for entered in 1..=4 {
                assert_eq!(
                    runner.args_json(),
                    format!(
                        r#"{{"total":{entered},"in_call":{}}}"#,
                        (entered - 1) % 2 + 1
                    ),
                    "{line}"
                );
                runner
                    .advance_time(std::time::Duration::from_secs(60))
                    .unwrap();
                let action =
                    answer.map_or(Action::Commit, |text: &str| Action::Submit(text.into()));
                assert!(runner.dispatch(action).unwrap().is_accepted());
            }
            runner.update_view();
            assert!(matches!(runner.view(), View::Message(_)), "{line}");
        }
    }

    #[test]
    fn visited_count_in_if_still_works() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - if: self.visited_count === 0
    message: ${self.entered_count}
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
    }

    #[test]
    fn call_template_resolves_to_node() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: c
    call: '${"f" + "oo"}'
  - if: lines.c.returned === 42
    message: ok
  foo:
  - return: 42
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
    }

    #[test]
    fn call_template_to_unknown_node_is_an_error() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - call: '${\"nowhere\"}'\n"
            .parse()
            .unwrap();

        let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("call target 'nowhere' is not a node"),
            "{error}"
        );

        // A text with no `${...}` but an escape names its node when the dialogue is loaded.
        let error = "nodes:\n  main:\n  - call: '\\x6eowhere'\n"
            .parse::<Dialogue>()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("call target 'nowhere' is not a node"),
            "{error}"
        );
    }

    #[test]
    fn test_return() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - call: foo
  - call: bar
  - if: lines[0].returned === undefined && lines[1].returned === 42
    message: ok
  foo:
  - return:
  bar:
  - return: 42
"#
        .parse()
        .unwrap();

        let engine = Engine::default();
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();
        let source = r#"
            assert_eq(lines[0].returned, undefined, "Returned value should be undefined");
            assert_eq(lines[1].returned, 42, "Returned value should be 42");
            assert(lines[0].returned_at instanceof Temporal.Instant, "returned_at should be an Instant");
            assert(lines[1].returned_at instanceof Temporal.Instant, "returned_at should be an Instant");
            assert_eq(lines[2].returned_at, undefined, "A message has no returned_at");
            assert_eq(lines[0].target, "foo", "A call target should be the node name");
            assert_eq(lines[1].target, "bar", "A call target should be the node name");
            assert_eq(lines[2].target, undefined, "A message has no target");
        "#;
        runner.boa_ctx.eval_for_assert(source);
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
    }

    #[test]
    fn call_template_target_is_visible_to_js() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: c
    call: '${"b" + "ar"}'
  - if: lines.c.target === "bar"
    message: ok
  bar:
  - return: 1
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        runner
            .boa_ctx
            .eval_for_assert(r#"assert_eq(lines.c.target, "bar", "The evaluated node name");"#);
    }

    /// A call that ends without running a `return` returns `undefined`, even when an earlier
    /// call of the node ran the same `return` line.
    #[test]
    fn skipped_return_does_not_reuse_an_earlier_calls_value() {
        let dialogue: Dialogue = r#"
params: { n: mut integer }
nodes:
  main:
  - call: foo
  - call: foo
  - message: end
  foo:
    mutates: [n]
    lines:
    - set: { n: n + 1 }
    - if: n === 1
      return: 42
"#
        .parse()
        .unwrap();

        let mut runner =
            Runner::new(Engine::default(), dialogue, with_args(r#"{"n": 0}"#)).unwrap();
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines[0].returned, 42, "The first call ran the return line");
            assert_eq(lines[1].returned, undefined, "The second call ended without returning");
            assert(lines[1].returned_at instanceof Temporal.Instant, "The second call has returned");
            "#,
        );
    }

    /// A `compute` line's `value` is its expression's value on the latest visit, and `undefined`
    /// before the line is visited.
    #[test]
    fn compute_value_is_visible_to_js() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: count
    compute: (lines.count.value ?? 0) + 10
  - if: lines.count.value < 30
    goto: count
  - if: lines.count.value === 30
    message: ok
  - id: later
    compute: '"never yet"'
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines.count.value, 30, "The latest visit's value");
            assert_eq(lines.later.value, undefined, "A compute line not visited yet");
            assert_eq(lines[1].value, undefined, "A goto has no value");
            "#,
        );
    }

    #[test]
    fn a_called_node_reads_its_params() {
        let dialogue: Dialogue = r#"
params:
  seen: mut list<string>
  name: string
nodes:
  main:
  - call: greet
    args:
      times: 2.0
      name: name
  - call: '${"count"}'
    args:
      n: 3
  - message: done
  greet:
    params:
      name: string
      times: integer
    mutates: [seen]
    lines:
    - id: changed
      compute: Reflect.set(params, "name", "changed")
    - set:
        seen: '[...seen, `${params.name}x${params.times}`]'
    - return: Object.keys(params).join()
  count:
    params:
      n: integer
    mutates: [seen]
    lines:
    - set: { seen: '[...seen, String(params.n)]' }
    - if: params.n > 1
      call: count
      args:
        n: params.n - 1
    - set: { seen: '[...seen, String(params.n)]' }
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(
            Engine::default(),
            dialogue,
            with_args(r#"{"seen": [], "name": "Alice"}"#),
        )
        .unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // Params are read-only and in declaration order; each call of `count` keeps its own.
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(JSON.stringify(seen), '["Alicex2","3","2","1","1","2","3"]', "seen");
            assert_eq(lines[0].returned, "name,times", "params in declaration order");
            assert_eq(Object.keys(params).length, 0, "main has no params");
            "#,
        );
    }

    #[test]
    fn a_call_line_keeps_the_args_it_gave() {
        let dialogue: Dialogue = r#"
params: { seen: mut list<integer> }
nodes:
  main:
  - id: before
    compute: lines[3].args === undefined
  - call: greet
    args:
      times: 2.0
      name: '"Alice"'
  - call: plain
  - call: count
    args:
      n: 2
  - message: done
  greet:
    params:
      name: string
      times: integer
    lines: []
  plain: []
  count:
    params:
      n: integer
    mutates: [seen]
    lines:
    - if: params.n > 1
      call: count
      args:
        n: params.n - 1
    - set: { seen: '[...seen, lines[0].args?.n ?? 0]' }
"#
        .parse()
        .unwrap();

        let mut runner =
            Runner::new(Engine::default(), dialogue, with_args(r#"{"seen": []}"#)).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // `args` holds the values the params got, coerced and in declaration order, frozen
        // like `params`. A node with no params gets an empty object; a line not visited yet
        // has none. Like `returned`, it comes from the latest visit of the same call: the
        // innermost `count` (n = 1) skips its `call` line and does not see its caller's visit.
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines.before.value, true, "a call line not visited yet has no args");
            assert_eq(JSON.stringify(lines[1].args), '{"name":"Alice","times":2}', "greet");
            assert(Object.isFrozen(lines[1].args), "args are frozen");
            assert_eq(Object.getPrototypeOf(lines[1].args), null, "args have no prototype");
            assert_eq(JSON.stringify(lines[2].args), '{}', "a node with no params");
            assert_eq(lines[3].args.n, 2, "count");
            assert_eq(JSON.stringify(seen), '[0,1]', "seen");
            assert_eq(lines[4].args, undefined, "a message has no args");
            "#,
        );
    }

    #[test]
    fn bad_call_args_are_errors() {
        for (lines, expected) in [
            (
                "  - call: '${\"foo\"}'\n",
                "call of 'foo' gives no arg for its param 'n'",
            ),
            (
                "  - call: '${\"foo\"}'\n    args:\n      n: 1\n      m: 2\n",
                "call of 'foo' gives arg 'm', which is not one of its params",
            ),
            (
                "  - call: foo\n    args:\n      n: '\"1\"'\n",
                "arg 'n' of the call of 'foo' expects a safe integer, got string",
            ),
            (
                "  - call: foo\n    args:\n      n: 1.5\n",
                "arg 'n' of the call of 'foo' expects a safe integer, got number",
            ),
        ] {
            let dialogue: Dialogue = format!(
                "nodes:\n  main:\n{lines}  foo:\n    params:\n      n: integer\n    lines: []\n"
            )
            .parse()
            .unwrap();
            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .expect("the call should fail");
            assert!(error.to_string().contains(expected), "{lines}: {error}");
        }
    }

    #[test]
    fn main_with_params_is_refused() {
        let mut parts = Dialogue::default().into_parts();
        let params =
            dialogue::Params::new([("n".parse().unwrap(), "integer".parse().unwrap())]).unwrap();
        *parts.nodes.main_mut() =
            dialogue::Node::new(params, Default::default(), Vec::new()).unwrap();
        let dialogue = Dialogue::from_parts(parts).unwrap();
        let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
            .err()
            .expect("main with params should be refused");
        assert!(error.to_string().contains("cannot take params"), "{error}");
    }

    #[test]
    fn a_loop_that_never_waits_is_an_error() {
        for lines in [
            "  - id: x\n    compute: 1\n  - goto: 0\n",
            "  - call: foo\n  - goto: 0\n  foo: []\n",
            "  - if: 'false'\n    message: never\n  - goto: 0\n",
            "  - goto: 0\n",
        ] {
            let error = run_to_exit(lines)
                .err()
                .unwrap_or_else(|| panic!("{lines}: should fail"));
            assert!(
                error.contains("lines ran without waiting for the player"),
                "{lines}: {error}"
            );
        }
    }

    /// The limit counts the lines run since the dialogue last waited, not in all.
    #[test]
    fn a_loop_that_waits_runs_on() {
        // 3000 times `set` and `goto` before each message: 6000 lines each time.
        let dialogue: Dialogue = r#"
params: { n: mut integer }
nodes:
  main:
  - id: loop
    set: { n: n + 1 }
  - if: n % 3000 !== 0
    goto: loop
  - message: '${n}'
  - if: n < 9000
    goto: loop
  - exit: 0
"#
        .parse()
        .unwrap();

        let mut runner =
            Runner::new(Engine::default(), dialogue, with_args(r#"{"n": 0}"#)).unwrap();
        for _ in 0..3 {
            runner.update_view();
            assert!(
                matches!(runner.view(), View::Message(_)),
                "{:?}",
                runner.view()
            );
            runner.dispatch(Action::Skip).unwrap();
            runner.dispatch(Action::Advance).unwrap();
        }
        assert_eq!(runner.exit_code(), Some(0));
    }

    #[test]
    fn too_deep_recursion_is_an_error() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - call: main\n".parse().unwrap();
        let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
            .err()
            .expect("endless recursion should fail");
        assert!(error.to_string().contains("call stack depth"), "{error}");
    }

    #[test]
    fn recursive_calls_return_to_their_own_visit() {
        let dialogue: Dialogue = r#"
params: { depth: mut integer }
nodes:
  main:
  - call: foo
  - message: done
  foo:
    mutates: [depth]
    lines:
    - set: { depth: depth + 1 }
    - if: depth < 3
      call: foo
    - set: { depth: depth - 1 }
    - return: (depth + 1) * 10
"#
        .parse()
        .unwrap();

        let mut runner =
            Runner::new(Engine::default(), dialogue, with_args(r#"{"depth": 0}"#)).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));

        let data = runner.store.data.borrow();
        let main = data.call_stack.current_frame_id();
        let calls = |node: &NodeId, line: usize| {
            let visits = data.visit_log.node_visits(node).unwrap();
            let LineVisits::Call(visits) = &visits[line].1 else {
                panic!("line {line} of {node} should be a call");
            };
            let returned = visits.returned(main).map(|(_, r)| r.value.clone());
            (visits.count(), visits.kept(), returned)
        };
        let foo = NodeId {
            file: FileId::MAIN,
            key: "foo".parse().unwrap(),
        };
        // foo runs at depths 1 to 3 and returns depth * 10. Once its calls have ended, only how
        // many visits they made is left.
        assert_eq!(calls(&foo, 1), (2, 0, None));
        assert_eq!(calls(&NodeId::main(), 0), (1, 1, Some(KeptValue::from(10))));
    }

    /// A dialogue that goes on for long must not keep more and more, nor must one that ends calls
    /// by going back to a choice.
    #[test]
    fn only_the_latest_visit_of_each_running_call_is_kept() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - choice: { open: Open, again: Again }
    options:
      items:
        open: { call: shop }
  - goto: 0
  shop:
  - message: Welcome! ${self.entered_count}
  - call: talk
  talk:
  - message: Hello! ${self.entered_count}
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let node = |key: &str| NodeId {
            file: FileId::MAIN,
            key: key.parse().unwrap(),
        };
        let visits = |runner: &Runner, key: &str| {
            let data = runner.store.data.borrow();
            match &data.visit_log.node_visits(&node(key)).unwrap()[0].1 {
                LineVisits::Choice(visits) => (visits.count(), visits.kept()),
                LineVisits::Message(visits) => (visits.count(), visits.kept()),
                other => panic!("unexpected {other:?}"),
            }
        };
        let mut act = |action: Action| {
            assert_eq!(runner.dispatch(action), Ok(Dispatched::Accepted));
        };

        for _ in 0..3 {
            act(Action::Select("again".parse().unwrap()));
        }
        for _ in 0..3 {
            act(Action::Select("open".parse().unwrap()));
            act(Action::Skip);
            act(Action::Advance);
            act(Action::Cancel);
        }
        act(Action::Select("open".parse().unwrap()));
        act(Action::Skip);
        act(Action::Advance);

        assert_eq!(visits(&runner, "main"), (7, 1));
        assert_eq!(visits(&runner, "shop"), (4, 1));
        assert_eq!(visits(&runner, "talk"), (4, 1));
    }

    /// The host may complete an event once the call that sent it has ended.
    #[test]
    fn an_event_can_be_completed_after_its_call() {
        let dialogue: Dialogue = r#"
events: { sound: {} }
nodes:
  main:
  - call: play
  - message: done
  play:
  - emit: sound
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let outputs = runner.take_outputs();
        let [crate::Output::Event(event)] = outputs.as_slice() else {
            panic!("unexpected {outputs:?}");
        };
        let id = event.id;
        let mut complete = || runner.dispatch(Action::Complete { id, result: None });
        assert_eq!(complete(), Ok(Dispatched::Accepted));
        assert_eq!(
            complete(),
            Ok(Dispatched::Rejected(Rejection::UnknownEvent))
        );
    }

    #[test]
    fn recursive_calls_see_their_own_visits_in_js() {
        let dialogue: Dialogue = r#"
params: { depth: mut integer, seen: mut list<string> }
nodes:
  main:
  - call: foo
  - message: done
  foo:
    mutates: [depth, seen]
    lines:
    - set: { depth: depth + 1 }
    - if: depth < 3
      call: foo
    - set:
        depth: depth - 1
        seen: '[...seen, `${depth}:${lines[1].returned}:${lines[1].visited_count}:${lines[1].visited_count_in_call}`]'
    - return: (depth + 1) * 10
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(
            Engine::default(),
            dialogue,
            with_args(r#"{"depth": 0, "seen": []}"#),
        )
        .unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // Depth 3 does not visit line 1, so it sees nothing returned there. Depths 2 and 1 see their own visit, not a nested one. visited_count counts
        // every visit of the line, nested ones included; visited_count_in_call only the
        // call's own.
        runner.boa_ctx.eval_for_assert(
            r#"assert_eq(JSON.stringify(seen), '["3:undefined:2:0","2:30:2:1","1:20:2:1"]', "seen");"#,
        );
    }

    #[test]
    fn visits_in_call_count_only_the_current_call() {
        let dialogue: Dialogue = r#"
params: { seen: mut list<string> }
nodes:
  main:
  - call: foo
  - call: foo
  - message: done
  foo:
    mutates: [seen]
    lines:
    - id: loop
      compute: self.entered_count_in_call
    - if: lines.loop.value < 3
      goto: loop
    - set:
        seen: >-
          [...seen, [lines.loop.visited_count, lines.loop.visited_in_call,
          lines.loop.visited_count_in_call, lines.loop.value,
          lines[2].visited_in_call].join()]
"#
        .parse()
        .unwrap();

        let mut runner =
            Runner::new(Engine::default(), dialogue, with_args(r#"{"seen": []}"#)).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // A goto loop visits `loop` three times in each call; the second call does not count
        // the first call's visits, and its third entering is the third in the call. Line 2 is
        // the one running, not visited yet.
        runner.boa_ctx.eval_for_assert(
            r#"assert_eq(JSON.stringify(seen), '["3,true,3,3,false","6,true,3,3,false"]', "seen");"#,
        );
    }

    /// A later call starts afresh: only the counts tell of an earlier one.
    #[test]
    fn a_later_call_sees_only_the_counts_of_an_earlier_call() {
        let dialogue: Dialogue = r#"
params: { seen: mut list<string> }
nodes:
  main:
  - call: foo
  - call: foo
  - message: done
  foo:
    mutates: [seen]
    lines:
    - set: { seen: '[...seen, `${lines[1].returned}:${lines[1].target}:${lines[1].visited_count}`]' }
    - call: bar
  bar:
  - return: 7
"#
        .parse()
        .unwrap();

        let mut runner =
            Runner::new(Engine::default(), dialogue, with_args(r#"{"seen": []}"#)).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        runner.boa_ctx.eval_for_assert(
            r#"
            const expected = '["undefined:undefined:0","undefined:undefined:1"]';
            assert_eq(JSON.stringify(seen), expected, "seen");
            "#,
        );
    }

    /// The text of the first message `main` shows, with `lines` before it, or the error.
    fn first_message(lines: &str, ctx: DialogueCtx) -> Result<String, String> {
        let dialogue: Dialogue = format!("nodes:\n  main:\n{lines}")
            .parse()
            .map_err(|error: dialogue::ParseDialogueError| error.to_string())?;
        let mut runner =
            Runner::new(Engine::default(), dialogue, ctx).map_err(|error| error.to_string())?;
        runner.update_view();
        let message = runner.view().as_message().expect("a message is shown");
        Ok(message.text().to_owned())
    }

    /// Whatever an expression manages to call, a later line sees nothing of it.
    #[test]
    fn expressions_cannot_change_what_others_read() {
        for change in [
            "Reflect.set(globalThis, 'leak', 1)",
            "Reflect.defineProperty(globalThis, 'leak', { value: 1 })",
            "Reflect.set(Math, 'leak', 1)",
            "Reflect.set(Math, 'floor', () => 1)",
            "Reflect.set(Object.prototype, 'leak', 1)",
            "Reflect.set(Array.prototype, 'leak', 1)",
            "Reflect.set(Array.prototype.map, 'leak', 1)",
            "Reflect.set(Temporal.Now, 'instant', () => 1)",
            "Reflect.set(realtime, 'now', () => 1)",
            // What no global leads to.
            "Reflect.set(Object.getPrototypeOf([].values()), 'leak', 1)",
            "Reflect.set(Object.getPrototypeOf([].values().map(x => x)), 'leak', 1)",
            "Reflect.set(Object.getPrototypeOf(''.matchAll(/a/g)), 'leak', 1)",
            "Reflect.set(Object.getPrototypeOf(x => x), 'leak', 1)",
            // The getter of a global.
            "Reflect.set(Object.getOwnPropertyDescriptor(globalThis, 'lines').get, 'leak', 1)",
            // Values kept by lines.
            "Reflect.set(lines.data.value, 'leak', 1)",
            "Reflect.set(lines.time.value, 'leak', 1)",
            "Reflect.set(lines.called.returned, 'n', 1)",
            "Reflect.set(lines.called.returned.list, 0, 1)",
        ] {
            let lines = format!(
                "  - id: data\n    compute: '{{ a: 0 }}'\n  \
                 - id: time\n    compute: Temporal.Now.instant()\n  \
                 - id: called\n    call: give\n  \
                 - id: changed\n    compute: {change:?}\n  \
                 - message: '${{lines.changed.value}}'\n  \
                 give:\n  - return: '{{ n: 0, list: [0] }}'\n"
            );
            let shown = first_message(&lines, DialogueCtx::default());
            assert_eq!(shown.as_deref(), Ok("false"), "{change}");
        }
        for change in [
            "Object.assign(Math, { random: () => 0 })",
            "Object.defineProperty(String.prototype, 'leak', { value: 1 })",
            "Object.setPrototypeOf(Math, null)",
        ] {
            let lines = format!("  - id: x\n    compute: {change:?}\n  - message: a\n");
            let error = first_message(&lines, DialogueCtx::default()).unwrap_err();
            assert!(error.contains("TypeError"), "{change}: {error}");
        }
    }

    /// The globals are frozen, but what an expression makes itself is not.
    #[test]
    fn expressions_can_still_change_their_own_values() {
        for (expression, expected) in [
            ("[3, 1, 2].sort().join()", "1,2,3"),
            ("Object.assign({ a: 1 }, { b: 2 }).b", "2"),
            ("[...'ab'].reverse().join('')", "ba"),
            ("Object.fromEntries([['toString', 1]]).toString", "1"),
            ("'a1b2'.replace(/[0-9]/g, x => x * 2)", "a2b4"),
            ("[...new Set([1, 1, 2])].length", "2"),
            (
                "JSON.stringify({ constructor: [1] })",
                "{\"constructor\":[1]}",
            ),
            ("new Date(0).getTime()", "0"),
        ] {
            let lines = format!(
                "  - id: x\n    compute: {expression:?}\n  - message: '${{lines.x.value}}'\n"
            );
            let shown = first_message(&lines, DialogueCtx::default());
            assert_eq!(shown.as_deref(), Ok(expected), "{expression}");
        }
    }

    /// An item may have the name of a property that every object has.
    #[test]
    fn an_item_key_may_be_a_name_of_the_frozen_prototype() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - id: a\n    selection: { constructor: A }\n  \
                                  - exit: lines.a.quantities.constructor\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let key: ItemKey = "constructor".parse().unwrap();
        runner.dispatch(Action::SetSelected(key, true)).unwrap();
        runner.dispatch(Action::Commit).unwrap();
        assert_eq!(runner.exit_code(), Some(1));
    }

    #[test]
    fn a_return_must_give_data() {
        for (value, what) in [("x => x", "a function"), ("new Map()", "an object that is")] {
            let lines = format!("  - call: foo\n  - message: a\n  foo:\n  - return: {value}\n");
            let error = first_message(&lines, DialogueCtx::default()).unwrap_err();
            let expected = format!("return must give data, but '{value}' gave {what}");
            assert!(error.contains(&expected), "{error}");
        }
    }

    /// Written plainly, it is an error when the dialogue is parsed; found some other way, when
    /// the line runs.
    #[test]
    fn only_compute_reads_what_differs_each_time() {
        for (source, name) in [
            ("Math[\"ran\" + \"dom\"]()", "Math.random"),
            ("(({ random }) => random())(Math)", "Math.random"),
            ("globalThis[\"realtime\"].now()", "realtime"),
        ] {
            let error = first_message(
                &format!("  - message: '${{{source}}}'\n"),
                DialogueCtx::default(),
            )
            .unwrap_err();
            let expected = format!("`{name}` can be used only in a `compute` line");
            assert!(error.contains(&expected), "{source}: {error}");

            let lines = format!("  - id: x\n    compute: '{source}'\n  - message: ok\n");
            let shown = first_message(&lines, DialogueCtx::default());
            assert_eq!(shown.as_deref(), Ok("ok"), "{source}");
        }
        let error =
            first_message("  - message: '${Math.random()}'\n", DialogueCtx::default()).unwrap_err();
        assert!(error.contains("`Math.random` can be used only"), "{error}");
    }

    #[test]
    fn a_seed_decides_the_random_numbers() {
        const LINES: &str = "  - id: x\n    compute: '[Math.random(), Math.random()].join()'\n  \
                             - message: '${lines.x.value}'\n";
        let play = |seed: Option<u64>| {
            first_message(LINES, DialogueCtx::builder().seed(seed).build()).unwrap()
        };
        assert_eq!(play(Some(1)), play(Some(1)));
        assert_ne!(play(Some(1)), play(Some(2)));
        assert_ne!(play(None), play(None));

        // The seed taken when none is given plays the same again.
        let dialogue: Dialogue = format!("nodes:\n  main:\n{LINES}").parse().unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        let shown = runner.view().as_message().unwrap().text().to_owned();
        assert_eq!(play(Some(runner.seed())), shown);
    }

    /// A `call` by a template is checked once its target is known.
    #[test]
    fn a_node_called_by_a_template_may_change_only_what_its_caller_may() {
        let run = |mutates: &str| {
            let dialogue: Dialogue = format!(
                "params: {{ gold: mut integer, hp: mut integer }}\nnodes:\n  main:\n  \
                 - call: '${{\"shop\"}}'\n  - exit: gold\n  \
                 shop:\n    mutates: {mutates}\n    lines:\n    \
                 - call: '${{\"pay\"}}'\n  \
                 pay:\n    mutates: [gold]\n    lines:\n    - set: {{ gold: gold - 1 }}\n"
            )
            .parse()
            .unwrap();
            Runner::new(
                Engine::default(),
                dialogue,
                with_args(r#"{"gold": 5, "hp": 1}"#),
            )
        };
        assert_eq!(run("[gold]").unwrap().exit_code(), Some(4));
        for mutates in ["[]", "[hp]"] {
            let error = run(mutates).err().expect("the call should fail");
            assert_eq!(
                error.to_string(),
                "node 'shop' calls 'pay', which may change 'gold', without saying so: \
                 add it to the `mutates` of 'shop' too"
            );
        }
    }

    #[test]
    fn test_exit() {
        let engine = Engine::default();

        let dialogue1: Dialogue = "nodes:\n  main:\n  - exit: 3".parse().unwrap();
        let mut runner = Runner::new(engine.clone(), dialogue1, DialogueCtx::default()).unwrap();
        assert_eq!(runner.update_view(), Some(&View::Terminated(3)));

        let dialogue2: Dialogue = "nodes:\n  main:\n  - exit: '1 + 2'".parse().unwrap();
        let mut runner = Runner::new(engine.clone(), dialogue2, DialogueCtx::default()).unwrap();
        assert_eq!(runner.update_view(), Some(&View::Terminated(3)));

        let dialogue3: Dialogue = "nodes:\n  main: []".parse().unwrap();
        let mut runner = Runner::new(engine.clone(), dialogue3, DialogueCtx::default()).unwrap();
        assert_eq!(runner.update_view(), Some(&View::Terminated(0)));
    }

    fn run_to_exit(lines: &str) -> Result<Option<View>, String> {
        let dialogue: Dialogue = format!("nodes:\n  main:\n{lines}").parse().unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
            .map_err(|e| e.to_string())?;
        Ok(runner.update_view().cloned())
    }

    #[test]
    fn expressions_are_evaluated_as_one_expression() {
        for (lines, code) in [
            // As a script, `{a: 7}` would be a block holding the label `a`.
            ("  - exit: '{a: 7}.a'\n", 7),
            ("  - if: '{a: 1}.a === 1'\n    exit: 1\n  - exit: 2\n", 1),
            // A `//` comment at the end does not hide the closing parenthesis.
            ("  - exit: '3 // three'\n", 3),
        ] {
            assert_eq!(
                run_to_exit(lines),
                Ok(Some(View::Terminated(code))),
                "{lines}"
            );
        }
    }

    #[test]
    fn exit_expression_must_give_a_code_from_0_to_255() {
        for (source, expected) in [
            ("255", None),
            ("'2 * 1.5'", None),
            ("'300'", Some("'300' evaluated to 300")),
            ("'-1'", Some("'-1' evaluated to -1")),
            ("'1.5'", Some("'1.5' evaluated to 1.5")),
            ("'undefined'", Some("'undefined' evaluated to undefined")),
            ("'0 / 0'", Some("'0 / 0' evaluated to NaN")),
            ("'\"1\"'", Some("'\"1\"' evaluated to \"1\"")),
        ] {
            let dialogue: Dialogue = format!("nodes:\n  main:\n  - exit: {source}\n")
                .parse()
                .unwrap();
            let result = Runner::new(Engine::default(), dialogue, DialogueCtx::default());
            match expected {
                None => assert!(result.is_ok(), "{source}"),
                Some(expected) => {
                    let error = result.err().unwrap().to_string();
                    assert!(
                        error.contains("an exit code must be an integer from 0 to 255")
                            && error.contains(expected),
                        "{source}: {error}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_boa() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: line1
    if: self.visited === false
    choice:
      foo: foo
  - id: line2
    if: lines.line1.selected === "foo"
    message: line2 text
"#
        .parse()
        .unwrap();

        let engine = Engine::default();
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();

        let source = r#"
            assert_eq(lines[0].id, "line1", "Line ID should be line1");
            assert_eq(lines[0].visited, true, "Line visited should be true");
            assert_eq(lines[0].visited_count, 1, "Line visited count should be 1");
            assert_eq(self.entered_count, 2, "Self entered count should be visited count + 1");
            assert_eq(lines[0].entered_count, undefined, "Only self should have entered count");
            assert_eq(lines[0].selected, undefined, "Line selected should be undefined");
            assert_eq(lines.line1.id, lines[0].id, "Line access by ID should work");
            assert_eq(self.id, lines[0].id, "Self line access should work");
            assert_eq(prev, undefined, "Prev line access should be undefined");
            assert_eq(next.id, lines[1].id, "Next line access should work");

            assert_eq(lines[1].id, "line2", "Line ID should be line2");
            assert_eq(lines[1].visited, false, "Line visited should be false");
            assert_eq(lines[1].visited_count, 0, "Line visited count should be 0");
            assert_eq(next.entered_count, undefined, "Only self should have entered count");
        "#;
        runner.boa_ctx.eval_for_assert(source);

        runner
            .dispatch(Action::Select("foo".parse().unwrap()))
            .unwrap();
        runner.dispatch(Action::Advance).unwrap();

        let source = r#"
            assert_eq(lines.line1.selected, "foo", "Line ID should be line1");
            assert_eq(lines.line2.visited, true, "Line visited should be true");
            assert_eq(lines.line2.visited_count, 1, "Line visited count should be 1");
        "#;
        runner.boa_ctx.eval_for_assert(source);
    }
    #[test]
    fn lines_without_id_have_null_id() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - message: first
  - id: confirm_buy
    message: second
  - id: _a1
    message: third
"#
        .parse()
        .unwrap();

        let engine = Engine::default();
        let mut runner = Runner::new(engine.clone(), dialogue, DialogueCtx::default()).unwrap();

        let source = r#"
            assert_eq(lines[0].id, null, "A line without id has a null id");
            assert_eq(Object.keys(lines).join(","), "0,1,2,confirm_buy,_a1", "Only ids are named");
            assert_eq(lines.confirm_buy.id, "confirm_buy", "An id is reachable by name");
            const l = lines;
            assert_eq(l.confirm_buy, l[1], "By name and by index are the same line");
            assert_eq(lines._a1.id, "_a1", "An id with _ and digits is reachable by name");
        "#;
        runner.boa_ctx.eval_for_assert(source);
    }
    #[test]
    fn if_that_is_not_a_boolean_is_an_error() {
        for (expr, shown) in [
            ("1", "1 (number)"),
            ("0", "0 (number)"),
            ("'yes'", "\"yes\" (string)"),
            ("''", "\"\" (string)"),
            ("undefined", "undefined (undefined)"),
            ("null", "null (object)"),
        ] {
            let dialogue: Dialogue =
                format!("nodes:\n  main:\n  - if: \"{expr}\"\n    message: hi\n")
                    .parse()
                    .unwrap();

            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap();
            assert!(
                error.to_string().contains(&format!(
                    "if must evaluate to a boolean, but `{expr}` evaluated to {shown}"
                )),
                "{expr}: {error}"
            );
        }
    }

    const TYPED_MESSAGE: &str =
        "nodes:\n  main:\n  - message: abcdefghijklmnopqrst\n  - message: bye\n";

    /// When the first message is shown as completed after `script` runs the runner.
    fn typed_out_at(script: impl FnOnce(&mut Runner)) -> Timestamp {
        let mut runner = Runner::new(
            Engine::default(),
            TYPED_MESSAGE.parse().unwrap(),
            DialogueCtx::default(),
        )
        .unwrap();
        script(&mut runner);
        runner.update_view();
        runner
            .view()
            .as_message()
            .and_then(|message| message.completed_at())
            .expect("the message has completed")
    }

    /// Advances `runner` by `total` in steps of `step`, updating the view after each.
    fn tick(runner: &mut Runner, total: std::time::Duration, step: std::time::Duration) {
        let mut elapsed = std::time::Duration::ZERO;
        while elapsed < total {
            runner.advance_time(step).unwrap();
            runner.update_view();
            elapsed += step;
        }
    }

    /// Whether `a` and `b` are at most a millisecond apart.
    fn close(a: Timestamp, b: Timestamp) -> bool {
        a.since(b).max(b.since(a)) <= std::time::Duration::from_millis(1)
    }

    #[test]
    fn a_typed_out_message_moves_on_without_the_view_being_updated() {
        let mut runner = Runner::new(
            Engine::default(),
            TYPED_MESSAGE.parse().unwrap(),
            DialogueCtx::default(),
        )
        .unwrap();
        runner
            .advance_time(std::time::Duration::from_secs(60))
            .unwrap();
        assert!(runner.dispatch(Action::Advance).unwrap().is_accepted());
        runner.update_view();
        assert_eq!(runner.view().message(), Some(""));
    }

    #[test]
    fn a_message_completes_when_it_typed_out_however_often_the_view_is_updated() {
        use std::time::Duration;
        let at_once = typed_out_at(|runner| runner.advance_time(Duration::from_secs(60)).unwrap());
        let by_frame =
            typed_out_at(|runner| tick(runner, Duration::from_secs(60), Duration::from_millis(1)));
        assert!(close(at_once, by_frame), "{at_once:?} != {by_frame:?}");
        assert!(at_once.since_start() < Duration::from_secs(10));

        // Also with fast forward on from part of the way, and released long after.
        let fast_forward = |step: Duration| {
            move |runner: &mut Runner| {
                tick(
                    runner,
                    Duration::from_millis(300),
                    step.min(Duration::from_millis(300)),
                );
                assert!(
                    runner
                        .dispatch(Action::ToggleFastForward)
                        .unwrap()
                        .is_accepted()
                );
                tick(runner, Duration::from_secs(60), step);
                assert!(
                    runner
                        .dispatch(Action::ToggleFastForward)
                        .unwrap()
                        .is_accepted()
                );
            }
        };
        let at_once = typed_out_at(fast_forward(Duration::from_secs(60)));
        let by_frame = typed_out_at(fast_forward(Duration::from_millis(1)));
        assert!(close(at_once, by_frame), "{at_once:?} != {by_frame:?}");
        let without = typed_out_at(|runner| runner.advance_time(Duration::from_secs(60)).unwrap());
        assert!(
            at_once < without,
            "fast forward did not speed the typing up"
        );
    }

    #[test]
    fn a_choice_timeout_counts_from_when_its_message_typed_out() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - choice:\n      a: A\n      b: B\n    options:\n      default: a\n      timeout: 3.0\n      message:\n        texts: hi\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner
            .advance_time(std::time::Duration::from_secs(10))
            .unwrap();
        runner.update_view();
        let choice = runner.view().as_choice().expect("a choice is shown");
        assert!(choice.is_expired());
    }

    #[test]
    fn a_choice_does_not_time_out_while_its_message_is_typing() {
        let text = "a long message ".repeat(20);
        let dialogue: Dialogue = format!(
            "nodes:\n  main:\n  - choice:\n      a: A\n      b: B\n    options:\n      default: a\n      timeout: 1.0\n      message:\n        texts: {text}\n"
        )
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner
            .advance_time(std::time::Duration::from_secs(2))
            .unwrap();
        runner.update_view();
        let choice = runner.view().as_choice().expect("a choice is shown");
        assert!(!choice.is_available(), "the message should still be typing");
        assert!(!choice.is_expired());
        assert_eq!(choice.selected(), None);
        assert_eq!(choice.remaining_time(), std::time::Duration::from_secs(1));
        assert!(!runner.dispatch(Action::Advance).unwrap().is_accepted());
    }

    #[test]
    fn an_expired_choice_offers_nothing_to_select() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - choice:\n      a: A\n      b: B\n    options:\n      default: b\n      timeout: 1.0\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(runner.view().has_available_choice());
        assert!(runner.view().has_available_selectable());
        assert_eq!(runner.view().choices().map(<[_]>::len), Some(2));

        runner
            .advance_time(std::time::Duration::from_secs(2))
            .unwrap();
        runner.update_view();
        let view = runner.view();
        assert_eq!(
            view.as_choice().and_then(crate::ChoiceView::selected),
            Some(&"b".parse().unwrap())
        );
        assert!(!view.has_available_choice());
        assert!(!view.has_available_selectable());
        assert!(view.choices().is_none());
        assert!(view.selectable().is_none());
        assert!(
            !runner
                .dispatch(Action::Select("a".parse().unwrap()))
                .unwrap()
                .is_accepted()
        );
        assert!(runner.dispatch(Action::Advance).unwrap().is_accepted());
    }

    #[test]
    fn a_selection_counts_as_something_to_pick_from() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - selection:\n      a: A\n      b: B\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(runner.view().has_available_selection());
        assert!(runner.view().has_available_selectable());
    }

    #[test]
    fn a_choice_rejects_a_key_it_does_not_have() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - choice: [a, b]\n".parse().unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let unknown: ItemKey = "c".parse().unwrap();
        assert_eq!(
            runner.dispatch(Action::Select(unknown.clone())),
            Ok(Dispatched::Rejected(Rejection::UnknownChoice(unknown)))
        );
        assert_eq!(
            runner.dispatch(Action::Select("1".parse().unwrap())),
            Ok(Dispatched::Accepted)
        );
        assert_eq!(runner.exit_code(), Some(0));
        assert_eq!(
            runner.dispatch(Action::Advance),
            Ok(Dispatched::Rejected(Rejection::Terminated(0)))
        );
    }

    /// The items of the choice shown: each key, and whether it is enabled.
    fn shown_items(runner: &Runner) -> Vec<(&str, bool)> {
        let choice = runner.view().as_choice().expect("a choice is shown");
        (choice.items().iter())
            .map(|item| (item.key().as_str(), item.is_enabled()))
            .collect()
    }

    #[test]
    fn choice_items_are_shown_and_enabled_by_their_conditions_each_visit() {
        let dialogue: Dialogue = r#"
params:
  gold: mut integer
nodes:
  main:
  - id: menu
    choice:
      secret: ${nowhere}
      buy: Buy
      work: Work
    options:
      items:
        secret: { if: gold > 100, enabled: nowhere }
        buy: { enabled: gold >= 30 }
        work: {}
      timeout: 1.0
  - set: { gold: gold + 30 }
  - goto: menu
"#
        .parse()
        .unwrap();
        let ctx = DialogueCtx::builder()
            .args(Some(r#"{"gold": 0}"#))
            .unwrap()
            .build();
        let mut runner = Runner::new(Engine::default(), dialogue, ctx).unwrap();
        runner.update_view();
        // Neither the text nor `enabled` of the item that is not shown is evaluated.
        assert_eq!(shown_items(&runner), [("buy", false), ("work", true)]);
        let key = |name: &str| -> ItemKey { name.parse().unwrap() };
        for (item, rejection) in [
            ("buy", Rejection::DisabledChoice(key("buy"))),
            ("secret", Rejection::UnknownChoice(key("secret"))),
        ] {
            assert_eq!(
                runner.dispatch(Action::Select(key(item))),
                Ok(Dispatched::Rejected(rejection))
            );
        }

        // Without a default, the timeout picks the first item that can be selected.
        runner
            .advance_time(std::time::Duration::from_secs(2))
            .unwrap();
        runner.update_view();
        let choice = runner.view().as_choice().unwrap();
        assert_eq!(choice.selected(), Some(&key("work")));

        assert_eq!(runner.dispatch(Action::Advance), Ok(Dispatched::Accepted));
        runner.update_view();
        assert_eq!(shown_items(&runner), [("buy", true), ("work", true)]);
        assert_eq!(
            runner.dispatch(Action::Select(key("buy"))),
            Ok(Dispatched::Accepted)
        );
    }

    #[test]
    fn a_list_choice_keeps_its_keys_when_an_item_is_not_shown() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - choice: [a, b, c]\n    options:\n      items:\n        '0': { if: 'false' }\n  - exit: Number(prev.selected)\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert_eq!(shown_items(&runner), [("1", true), ("2", true)]);
        runner
            .dispatch(Action::Select("1".parse().unwrap()))
            .unwrap();
        assert_eq!(runner.exit_code(), Some(1));
    }

    #[test]
    fn choice_item_conditions_are_checked() {
        for (conditions, expected) in [
            (
                "a: { if: '1' }",
                "choice items.a.if must evaluate to a boolean, but '1' evaluated to 1 (number)",
            ),
            (
                "a: { enabled: undefined }",
                "choice items.a.enabled must evaluate to a boolean",
            ),
            (
                "a: { if: 'false' }, b: { enabled: 'false' }",
                "choice has no item that can be selected",
            ),
            (
                "a: { if: 'false' }, b: { if: 'false' }",
                "choice has no item that can be selected",
            ),
        ] {
            let dialogue: Dialogue = format!(
                "nodes:\n  main:\n  - choice: {{ a: A, b: B }}\n    options:\n      items: {{ {conditions} }}\n"
            )
            .parse()
            .unwrap_or_else(|error| panic!("{conditions}: {error}"));
            let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
                .err()
                .unwrap_or_else(|| panic!("{conditions} should fail"))
                .to_string();
            assert!(error.contains(expected), "{conditions}: {error}");
        }
    }

    #[test]
    fn the_view_has_the_data_of_whichever_message_is_shown() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - message: Hi
    options: { data: { voice: "${message}" } }
  - confirm: Hi
    options: { message: { data: { voice: confirm } } }
  - choice: [a]
    options: { message: { texts: Hi, options: { data: { voice: choice } } } }
  - message: Hi
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let mut voice_then = |action| {
            runner.dispatch(Action::Skip).unwrap();
            runner.update_view();
            let message = runner.view().as_message().unwrap();
            let voice = message
                .data()
                .map(|data| data.get("voice").unwrap().clone());
            assert!(runner.dispatch(action).unwrap().is_accepted());
            voice
        };
        assert_eq!(voice_then(Action::Advance), Some("${message}".into()));
        assert_eq!(voice_then(Action::Confirm(true)), Some("confirm".into()));
        let select = Action::Select("0".parse().unwrap());
        assert_eq!(voice_then(select), Some("choice".into()));
        assert_eq!(voice_then(Action::Advance), None);
    }

    /// The parts of `marked` that tags are about, each with its kind of emphasis or its reading.
    fn parts(marked: &MarkedText) -> Vec<(&str, Option<&str>)> {
        (marked.spans().iter())
            .map(|span| {
                let detail = match &span.kind {
                    SpanKind::Emphasis { kind } => kind.as_deref(),
                    SpanKind::Ruby { reading } => Some(reading.as_str()),
                };
                (&marked.text()[span.range.clone()], detail)
            })
            .collect()
    }

    #[test]
    fn an_imported_kind_of_emphasis_has_the_name_it_is_declared_with() {
        let dialogue = Dialogue::load("main.dialogue.yml", |path| {
            Ok::<_, String>(
                match path {
                    "main.dialogue.yml" => {
                        "imports: { game: ./game.dialogue.d.yml }
nodes: { main: [{ message: <em kind=game.danger>Never</em> go }] }"
                    }
                    _ => "emphases: [danger]",
                }
                .to_owned(),
            )
        })
        .unwrap();
        let ctx = DialogueCtx::builder().build();
        let mut runner = Runner::new(Engine::default(), dialogue, ctx).unwrap();
        runner.update_view();
        let message = runner.view().as_message().unwrap();
        assert_eq!(parts(message.marked_text()), [("Never", Some("danger"))]);
    }

    #[test]
    fn tags_mark_parts_of_the_text() {
        let dialogue: Dialogue = r#"
params:
  name: string
emphases: [strong]
nodes:
  main:
  - message: A <em>${name} <ruby reading=C>c</ruby></em><em>${''}</em>.
  - choice:
      a: <ruby reading=X>x</ruby>
      b: "${'<em>y</em>'}"
  - choice: "[{key: 'c', text: '<em>z</em>'}]"
  - confirm: OK?
    options:
      response: { yes: <em kind=strong>Yes</em>, no: No }
"#
        .parse()
        .unwrap();
        let ctx = DialogueCtx::builder()
            .args(Some(r#"{"name": "<em>B</em>"}"#))
            .unwrap()
            .build();
        let mut runner = Runner::new(Engine::default(), dialogue, ctx).unwrap();
        runner.update_view();
        // What an expression gives has no tags, only characters.
        let message = runner.view().as_message().unwrap();
        assert_eq!(message.text(), "A <em>B</em> c.");
        assert_eq!(
            parts(message.marked_text()),
            [("<em>B</em> c", None), ("c", Some("C"))]
        );
        assert_eq!(message.visible_str(), "");
        runner.dispatch(Action::Skip).unwrap();
        runner.dispatch(Action::Advance).unwrap();

        runner.update_view();
        let items = runner.view().as_choice().unwrap().items();
        assert_eq!(items[0].text(), "x");
        assert_eq!(parts(items[0].marked_text()), [("x", Some("X"))]);
        assert_eq!(items[1].text(), "<em>y</em>");
        assert_eq!(parts(items[1].marked_text()), []);
        runner
            .dispatch(Action::Select("a".parse().unwrap()))
            .unwrap();

        runner.update_view();
        let items = runner.view().as_choice().unwrap().items();
        assert_eq!(items[0].text(), "<em>z</em>");
        runner
            .dispatch(Action::Select("c".parse().unwrap()))
            .unwrap();

        runner.update_view();
        let responses = runner.view().as_confirm().unwrap().responses().unwrap();
        assert_eq!(responses.yes(), "Yes");
        assert_eq!(
            parts(responses.yes_marked_text()),
            [("Yes", Some("strong"))]
        );
        assert_eq!(parts(responses.no_marked_text()), []);
    }

    /// A message of `text`, typed at 10 characters a second with no delay.
    fn typing_runner(text: &str) -> Runner {
        let mut config = crate::Config::default();
        let typing = config.typing_mut();
        typing.set_start_delay(std::time::Duration::ZERO);
        typing.set_auto_adjust(false);
        let speed = crate::CharsPerSecond::new(10.0).unwrap();
        typing.set_language_speed("en".parse().unwrap(), speed);
        let dialogue: Dialogue = format!("nodes:\n  main:\n  - message: {text}\n")
            .parse()
            .unwrap();
        Runner::new(Engine::new(config), dialogue, DialogueCtx::default()).unwrap()
    }

    #[test]
    fn a_pause_stops_the_typing() {
        let mut runner = typing_runner("ab<pause seconds=1>cd<pause seconds=0.5>");
        let mut at = 0;
        for (millis, visible) in [(250, "ab"), (1150, "ab"), (1350, "abc"), (1850, "abcd")] {
            let step = std::time::Duration::from_millis(millis - at);
            runner.advance_time(step).unwrap();
            at = millis;
            runner.update_view();
            let message = runner.view().as_message().unwrap();
            assert_eq!(message.visible_str(), visible, "{millis}");
            // The pause at the end is one of the typing too.
            assert!(!message.is_completed(), "{millis}");
        }
        runner
            .advance_time(std::time::Duration::from_secs(10))
            .unwrap();
        runner.update_view();
        let completed_at = runner.view().as_message().unwrap().completed_at().unwrap();
        // 4 characters in 0.4 seconds, and the pauses.
        assert_eq!(completed_at.since_start().as_millis(), 1900);
    }

    #[test]
    fn a_pause_is_skipped_and_shortened_by_fast_forward() {
        let mut runner = typing_runner("ab<pause seconds=60>");
        runner.dispatch(Action::Skip).unwrap();
        runner.update_view();
        assert!(runner.view().as_message().unwrap().is_completed());

        let mut runner = typing_runner("ab<pause seconds=1>");
        runner.dispatch(Action::ToggleFastForward).unwrap();
        runner
            .advance_time(std::time::Duration::from_secs(10))
            .unwrap();
        runner.update_view();
        let completed_at = runner.view().as_message().unwrap().completed_at().unwrap();
        assert_eq!(completed_at.since_start().as_millis(), 600);
    }

    #[test]
    fn a_message_of_a_pause_alone_takes_its_time() {
        let mut runner = typing_runner("<pause seconds=1>");
        runner
            .advance_time(std::time::Duration::from_millis(999))
            .unwrap();
        runner.update_view();
        assert!(!runner.view().as_message().unwrap().is_completed());
        runner
            .advance_time(std::time::Duration::from_millis(1))
            .unwrap();
        runner.update_view();
        assert!(runner.view().as_message().unwrap().is_completed());
    }

    /// Runs `lines` of `main` (each starting with `  - `), and gives what `${...}` of the message
    /// shown once `steps` have passed is.
    fn text_after(lines: &str, steps: &[u64]) -> String {
        let dialogue: Dialogue = format!("nodes:\n  main:\n{lines}").parse().unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        for step in steps {
            let step = std::time::Duration::from_millis(*step);
            runner.advance_time(step).unwrap();
            runner.update_view();
        }
        let message = runner.view().as_message().expect("a message is shown");
        message.text().to_owned()
    }

    #[test]
    fn a_wait_ends_by_itself_and_nothing_else_ends_it() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - wait: 1\n  - message: Hi\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let millis = std::time::Duration::from_millis;
        runner.update_view();
        assert_eq!(runner.view(), &View::Wait);
        assert!(runner.view().selectable().is_none());
        for (action, expected) in [
            (Action::Advance, Rejection::Waiting),
            (Action::Skip, Rejection::NoMessage),
            (Action::Confirm(true), Rejection::NoConfirm),
        ] {
            assert_eq!(runner.dispatch(action), Ok(Dispatched::Rejected(expected)));
        }
        runner.advance_time(millis(999)).unwrap();
        runner.update_view();
        assert_eq!(runner.view(), &View::Wait);
        runner.advance_time(millis(1)).unwrap();
        runner.update_view();
        assert!(runner.view().is_message());
    }

    /// The lines after a wait run at the time it ended, however the host splits up the time.
    #[test]
    fn waits_do_not_depend_on_the_steps_of_the_time() {
        let lines = "  - id: start
    compute: Date.now()
  - wait: 0.5
  - id: first
    compute: Date.now() - lines.start.value
  - wait: 0.25
  - message: '${lines.first.value} ${Date.now() - lines.start.value} ${lines[1].visited_count}'
";
        for steps in [&[60_000][..], &[750], &[499, 1, 249, 1], &[600, 600]] {
            assert_eq!(text_after(lines, steps), "500 750 1", "{steps:?}");
        }
    }

    #[test]
    fn fast_forward_shortens_a_wait() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - id: start\n    compute: Date.now()\n  - wait: 4\n  - wait: 1\n  - message: '${Date.now() - lines.start.value}'\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let secs = std::time::Duration::from_secs;
        // 1 second, then 1 that counts twice, then 1 more: 0.5 of the 1 left is passed fast.
        for toggle in [false, true, true] {
            if toggle {
                let toggled = runner.dispatch(Action::ToggleFastForward).unwrap();
                assert!(toggled.is_accepted());
            }
            runner.advance_time(secs(1)).unwrap();
        }
        runner.update_view();
        assert!(runner.view().is_wait(), "the second wait has just begun");
        runner.dispatch(Action::ToggleFastForward).unwrap();
        runner.advance_time(secs(5)).unwrap();
        runner.update_view();
        // The second wait, wholly in fast forward, takes half its time.
        assert_eq!(runner.view().as_message().unwrap().text(), "3500");
    }

    #[test]
    fn a_loop_of_waits_ends_with_the_time() {
        let lines = "  - id: poll
    wait: 0.1
  - if: lines.poll.visited_count < 5
    goto: poll
  - message: ${lines.poll.visited_count}
";
        assert_eq!(text_after(lines, &[500]), "5");

        let dialogue: Dialogue = "nodes:\n  main:\n  - wait: 0.001\n  - goto: 0\n"
            .parse()
            .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner
            .advance_time(std::time::Duration::from_secs(1))
            .unwrap();
        assert_eq!(runner.now().since_start().as_secs(), 1);
        assert!(!runner.is_terminated());
    }

    #[test]
    fn a_failure_after_a_wait_is_returned_and_kept() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - wait: 1\n  - id: a\n    compute: nowhere()\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let secs = std::time::Duration::from_secs;
        let error = runner.advance_time(secs(5)).unwrap_err();
        assert!(error.to_string().contains("nowhere"), "{error}");
        assert_eq!(runner.failure(), Some(&error));
        // The time still passes, but the dialogue goes no further.
        assert_eq!(runner.advance_time(secs(5)), Ok(()));
        assert_eq!(
            runner.dispatch(Action::Advance),
            Ok(Dispatched::Rejected(Rejection::Failed))
        );
    }

    /// A failure while running on from an action is returned, not taken for a rejection, and
    /// the dialogue goes no further.
    #[test]
    fn a_failure_in_dispatch_is_returned_and_kept() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - message: hi\n  - id: x\n    compute: nowhere()\n  - message: never\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        assert_eq!(
            runner.dispatch(Action::Advance),
            Ok(Dispatched::Rejected(Rejection::Typing))
        );
        assert!(runner.dispatch(Action::Skip).unwrap().is_accepted());
        runner.update_view();

        let error = runner.dispatch(Action::Advance).unwrap_err();
        assert!(
            matches!(&error, RunError::Js(message) if message.contains("nowhere")),
            "{error:?}"
        );
        assert_eq!(runner.failure(), Some(&error));
        // The view stays the message it failed from.
        assert_eq!(runner.update_view(), None);
        assert_eq!(runner.view().message(), Some("hi"));
        assert!(!runner.is_terminated());
        assert_eq!(
            runner.dispatch(Action::Skip),
            Ok(Dispatched::Rejected(Rejection::Failed))
        );
        assert_eq!(runner.exit_code(), None);
    }

    /// Skipping a message shown in full is rejected, whichever line shows it.
    #[test]
    fn skip_is_rejected_once_the_message_is_shown_in_full() {
        let skip_twice = |line: &str| {
            let dialogue: Dialogue = format!("nodes:\n  main:\n{line}").parse().unwrap();
            let mut runner =
                Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
            let first = runner.dispatch(Action::Skip);
            (first, runner.dispatch(Action::Skip))
        };
        for line in [
            "  - message: hi\n",
            "  - confirm: OK?\n",
            "  - choice: [a]\n    options:\n      message:\n        texts: Pick\n",
            "  - selection: [a]\n    options:\n      message:\n        texts: Pick\n",
        ] {
            assert_eq!(
                skip_twice(line),
                (
                    Ok(Dispatched::Accepted),
                    Ok(Dispatched::Rejected(Rejection::AlreadyCompleted))
                ),
                "{line}"
            );
        }
        assert_eq!(
            skip_twice("  - choice: [a]\n").0,
            Ok(Dispatched::Rejected(Rejection::NoMessage))
        );
    }

    /// A choice that timed out was selected when the time was up, not when the player
    /// advanced.
    #[test]
    fn a_timed_out_choice_is_selected_when_the_time_was_up() {
        let dialogue: Dialogue =
            "nodes:\n  main:\n  - choice: [a, b]\n    options:\n      timeout: 2.0\n  - message: done\n"
                .parse()
                .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        let visited_at = runner.now();
        runner
            .advance_time(std::time::Duration::from_secs(10))
            .unwrap();
        runner.update_view();
        assert_eq!(
            runner
                .view()
                .as_choice()
                .and_then(crate::ChoiceView::expires_at),
            Some(visited_at.after(std::time::Duration::from_secs(2)))
        );
        assert!(runner.dispatch(Action::Advance).unwrap().is_accepted());

        let data = runner.store.data.borrow();
        let visits = data.visit_log.node_visits(&NodeId::main()).unwrap();
        let LineVisits::Choice(visits) = &visits[0].1 else {
            panic!("line 0 should be a choice");
        };
        let selected = visits.selected(data.call_stack.current_frame_id()).unwrap();
        assert_eq!(selected.choice_key, "0".parse::<ItemKey>().unwrap());
        assert_eq!(
            selected.selected_at,
            visited_at.after(std::time::Duration::from_secs(2))
        );
    }

    #[test]
    fn fast_forward_is_rejected_once_the_dialogue_has_ended() {
        let dialogue: Dialogue = "nodes:\n  main:\n  - exit: 2\n".parse().unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        assert_eq!(
            runner.dispatch(Action::ToggleFastForward),
            Ok(Dispatched::Rejected(Rejection::Terminated(2)))
        );
    }

    /// JavaScript reads the dialogue's time, not the wall clock: it moves only when the host
    /// advances it, and the instants the runner gives are on the same time.
    #[test]
    fn javascript_reads_the_dialogue_time() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: start
    compute: Date.now()
  - id: pick
    choice:
      a: A
      b: B
  - message: done
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.boa_ctx.eval_for_assert(
            r#"
            const now = Date.now();
            for (let i = 0; i < 100000; i++) {}
            assert_eq(Date.now(), now, "the time does not move while a script runs");
            assert_eq(now, lines.start.value, "nor while no time is advanced");
            assert_eq(new Date().getTime(), now, "new Date() is now");
            assert_eq(Temporal.Now.instant().epochMilliseconds, now, "so is Temporal.Now");
            "#,
        );

        runner
            .advance_time(std::time::Duration::from_millis(2500))
            .unwrap();
        assert!(
            runner
                .dispatch(Action::Select("a".parse().unwrap()))
                .unwrap()
                .is_accepted()
        );
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(Date.now() - lines.start.value, 2500, "the time the host advanced");
            assert(lines.pick.selected_at.equals(Temporal.Now.instant()), "selected now");
            assert_eq(
                lines.pick.selected_at.since(Temporal.Instant.fromEpochMilliseconds(lines.start.value)).total("milliseconds"),
                2500,
                "on the time Date.now() gives",
            );
            "#,
        );
    }

    /// The dialogue's time starts at the real time the engine's wall clock gives when it
    /// starts, and runs from there as the host advances it.
    #[test]
    fn the_dialogue_time_starts_at_the_wall_clock() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: pick
    choice:
      a: A
  - message: done
"#
        .parse()
        .unwrap();
        // 2026-01-01T00:00:00Z
        let started_at =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600);
        let engine = Engine::with_wall_clock(crate::Config::default(), move || started_at);
        let mut runner = Runner::new(engine, dialogue, DialogueCtx::default()).unwrap();
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(Date.now(), 1767225600000, "the wall clock's time");
            assert_eq(Temporal.Now.instant().toString(), "2026-01-01T00:00:00Z", "the same");
            "#,
        );

        runner
            .advance_time(std::time::Duration::from_millis(1500))
            .unwrap();
        assert!(
            runner
                .dispatch(Action::Select("a".parse().unwrap()))
                .unwrap()
                .is_accepted()
        );
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines.pick.selected_at.toString(), "2026-01-01T00:00:01.5Z", "1.5 s later");
            "#,
        );
    }

    /// `realtime.now()` reads the engine's wall clock each time, apart from the dialogue's
    /// time, which stays still.
    #[test]
    fn realtime_reads_the_wall_clock() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::{Duration, SystemTime};

        let dialogue: Dialogue = "nodes:\n  main:\n  - message: hi\n".parse().unwrap();
        // 2026-01-01T00:00:00Z, and a second later on each read.
        let reads = std::sync::Arc::new(AtomicU64::new(0));
        let engine = Engine::with_wall_clock(crate::Config::default(), {
            let reads = reads.clone();
            move || {
                let read = reads.fetch_add(1, Ordering::Relaxed);
                SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600 + read)
            }
        });
        let mut runner = Runner::new(engine, dialogue, DialogueCtx::default()).unwrap();
        // The runner read it once, as the dialogue's start.
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        runner.boa_ctx.eval_for_assert(
            r#"
            const a = realtime.now();
            const b = realtime.now();
            assert(a instanceof Temporal.Instant, "an Instant");
            assert_eq(a.toString(), "2026-01-01T00:00:01Z", "the wall clock's time");
            assert_eq(b.since(a).total("seconds"), 1, "read again on each call");
            assert_eq(a.toZonedDateTimeISO("UTC").hour, 0, "in a time zone");
            assert_eq(Temporal.Now.instant().toString(), "2026-01-01T00:00:00Z", "the dialogue's time stays");
            realtime.now = () => 0;
            assert_eq(typeof realtime.now(), "object", "realtime is frozen");
            "#,
        );
    }

    /// Submits `text` to the input shown, which must refuse it, and returns why.
    #[track_caller]
    fn refused(runner: &mut Runner, text: &str) -> crate::InputRefusal {
        let dispatched = runner.dispatch(Action::Submit(text.into())).unwrap();
        assert!(dispatched.is_accepted(), "{dispatched:?}");
        runner.update_view();
        let input = runner.view().as_input().expect("the question stays open");
        input.refusal().expect("the answer is refused")
    }

    #[test]
    fn an_input_takes_an_answer_that_fits() {
        use crate::InputRefusal;
        let mut runner = runner_with_args(
            r#"
params:
  last: string
nodes:
  main:
  - id: code
    input: The code?
    options:
      initial: ${last}
      hint: { en: Four digits, de: Vier Ziffern }
      suggestions: ["0000", "${last}"]
      keyboard: numeric
      normalize: nfkc
      max_length: 5
      pattern: '[0-9]{4}'
      valid: self.value !== last
  - message: '${prev.value} ${typeof prev.value}'
"#,
            r#"{"last": "1111"}"#,
        )
        .unwrap();

        // The field comes once the question has been shown in full.
        let submit =
            |runner: &mut Runner, text: &str| runner.dispatch(Action::Submit(text.into())).unwrap();
        assert_eq!(
            submit(&mut runner, "1234").rejection(),
            Some(&Rejection::Typing)
        );
        runner.dispatch(Action::Skip).unwrap();
        runner.update_view();
        assert!(runner.view().has_available_input());
        assert!(runner.view().selectable().is_none());
        assert_eq!(
            runner.dispatch(Action::Advance).unwrap().rejection(),
            Some(&Rejection::NotSubmitted)
        );
        let view = runner.view().as_input().unwrap().clone();
        assert_eq!(view.message_view().text(), "The code?");
        assert_eq!(view.initial(), "1111");
        assert_eq!(view.hint(), Some("Four digits"));
        assert_eq!(view.suggestions(), ["0000", "1111"]);
        assert_eq!(view.keyboard(), dialogue::Keyboard::Numeric);
        assert_eq!((view.min_length(), view.max_length()), (1, Some(5)));
        assert_eq!(view.refusal(), None);

        // `check` gives what submitting does, but for `valid`.
        assert_eq!(view.check("12"), Err(InputRefusal::Pattern));
        assert_eq!(view.check(" 1111 ").as_deref(), Ok("1111"));
        for (text, refusal) in [
            ("12\n34", InputRefusal::Characters),
            (" ", InputRefusal::TooShort),
            ("123456", InputRefusal::TooLong),
            ("12", InputRefusal::Pattern),
            ("1111", InputRefusal::Valid),
        ] {
            assert_eq!(refused(&mut runner, text), refusal, "{text:?}");
        }

        // Full-width digits, as an input method may give them.
        let text = " \u{FF11}\u{FF12}\u{FF13}\u{FF14}";
        assert!(submit(&mut runner, text).is_accepted());
        runner.update_view();
        let message = runner.view().as_message().unwrap();
        assert_eq!(message.text(), "1234 string");
        assert_eq!(
            submit(&mut runner, "1234").rejection(),
            Some(&Rejection::NoInput)
        );
    }

    #[test]
    fn an_input_left_unanswered_gives_an_empty_value() {
        let mut runner = runner_with_args(
            "nodes:\n  main:\n  - input: Name?\n    options:\n      min_length: 0\n      pattern: a+\n  - exit: 'prev.value === \"\" ? 0 : 1'\n",
            "{}",
        )
        .unwrap();
        runner.dispatch(Action::Skip).unwrap();
        runner.dispatch(Action::Submit("  ".into())).unwrap();
        assert_eq!(runner.exit_code(), Some(0));
    }

    /// Asked again, the question is new: neither the answer nor the refusal is left.
    #[test]
    fn an_input_asked_again_starts_anew() {
        let mut runner = runner_with_args(
            "nodes:\n  main:\n  - input: Name?\n    options:\n      initial: '${self.value}'\n      max_length: 9\n  - goto: 0\n",
            "{}",
        )
        .unwrap();
        runner.dispatch(Action::Skip).unwrap();
        refused(&mut runner, "0123456789");
        runner.dispatch(Action::Submit("Ann".into())).unwrap();
        runner.dispatch(Action::Skip).unwrap();
        runner.update_view();
        let view = runner.view().as_input().unwrap();
        assert_eq!((view.initial(), view.refusal()), ("Ann", None));
    }

    #[test]
    fn an_input_whose_valid_gives_no_boolean_fails() {
        let mut runner = runner_with_args(
            "nodes:\n  main:\n  - input: Name?\n    options:\n      valid: self.value\n",
            "{}",
        )
        .unwrap();
        runner.dispatch(Action::Skip).unwrap();
        let error = runner.dispatch(Action::Submit("Ann".into())).unwrap_err();
        assert!(
            (error.to_string()).contains("input valid must evaluate to a boolean"),
            "{error}"
        );
    }
}

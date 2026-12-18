mod action_handler_impl;
mod eval_items;
mod eval_selection;
mod evaluated_line;

use super::arg_value::ArgValue;
use super::args_state::{ArgChange, ArgsError};
use super::boa_ctx::{BoaCtx, EvaluatedResponse};
use super::call_stack::CallParams;
use super::clock::Timestamp;
use super::data::Data;
use super::dialogue_ctx::DialogueCtx;
use super::engine::Engine;
use super::line_state::{ChoiceState, ConfirmState, MessageState, SelectionState};
use super::store::Store;
use super::view::View;
use dialogue::{
    CallArgs, CallTarget, Dialogue, GotoValue, ItemKey, Items, LineType, Node, NodeKey,
};
pub(crate) use evaluated_line::EvaluatedLine;

use boa_engine::JsValue;

use std::ops::ControlFlow;

pub struct Runner {
    store: Store,
    dialogue: Dialogue,
    boa_ctx: BoaCtx,
    view: View,
}

impl Runner {
    /// Starts `dialogue` with the actors and args of `ctx`, on the settings of `engine`.
    ///
    /// Checks `ctx` against the dialogue (actor count, args), then runs from the start of
    /// `main` until the first line that waits for the player.
    pub fn new(
        engine: Engine,
        dialogue: Dialogue,
        ctx: DialogueCtx,
    ) -> Result<Runner, Box<dyn std::error::Error>> {
        Self::instantiate(Store::new(engine, Data::with_ctx(ctx)), dialogue)
    }

    fn instantiate(store: Store, dialogue: Dialogue) -> Result<Runner, Box<dyn std::error::Error>> {
        // A `Dialogue` is always valid: every way to make one checks it. Its JavaScript was
        // checked for syntax errors too: a `JsExpression`, a `JsScript` and a `Text` are only
        // made from valid code.
        Self {
            store,
            dialogue,
            boa_ctx: BoaCtx::default(),
            view: View::default(),
        }
        .init()
    }

    pub fn is_terminated(&self) -> bool {
        matches!(
            View::new(
                &self.store.engine,
                &mut self.store.data.borrow_mut(),
                &self.dialogue.nodes(),
            ),
            View::Terminated(_)
        )
    }

    /// The exit code if the dialogue has finished (by `exit:` or by reaching the end),
    /// `None` while it is still running.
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

    /// Returns the changes made to `mut` args by the dialogue since the last call.
    ///
    /// Args are only mutated while JS runs inside `new`, `dispatch` and
    /// `update_view`, so calling this after each of those is enough to see every change.
    pub fn take_arg_changes(&mut self) -> Vec<ArgChange> {
        self.store.data.borrow_mut().args.take_changes()
    }

    /// Sets args to values changed outside the dialogue, given as a JSON object string of some
    /// of the args (such as `{"gold": 70}`).
    ///
    /// Any arg can be set, `mut` or not. The values are type-checked, and either all of them
    /// or none is set. They are not reported by [`Runner::take_arg_changes`].
    ///
    /// Lines are evaluated when they are visited, so the current line (e.g. a message
    /// interpolating an arg) keeps its text; the new values apply from the next evaluation.
    pub fn set_args(&mut self, values: &str) -> Result<(), ArgsError> {
        let values: serde_json::Value = serde_json::from_str(values)?;
        self.store.data.borrow_mut().args.set_from_host(&values)
    }

    /// Advances the dialogue's time by `delta`, e.g. the time since the last frame.
    ///
    /// The dialogue never reads the wall clock: typing, fast-forward and choice timeouts
    /// only progress by this. Call [`Runner::update_view`] afterwards to see the effect.
    pub fn advance_time(&mut self, delta: std::time::Duration) {
        self.store.data.borrow_mut().clock.advance(delta);
    }

    /// The dialogue's current time: the sum of every [`Runner::advance_time`].
    pub fn now(&self) -> Timestamp {
        self.store.data.borrow().clock.now()
    }

    pub fn update_view(&mut self) -> Option<&View> {
        let mut data = self.store.data.borrow_mut();

        let updated = self
            .view
            .update(&self.store.engine, &mut data, &self.dialogue.nodes());

        updated.then_some(&self.view)
    }

    pub fn dispatch(&mut self, action: Action) -> bool {
        Self::settle_message(
            &self.store.engine,
            &mut self.store.data.borrow_mut(),
            &self.dialogue.nodes(),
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
        };

        match result {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("Error handling action {:?}: {}", action, e);
                false
            }
        }
    }
}

impl Runner {
    fn init(mut self) -> Result<Self, Box<dyn std::error::Error>> {
        let mut data = self.store.data.borrow_mut();

        let actor_count = data.dialogue_ctx.actors().count();
        if self.dialogue.actor_count() != actor_count {
            return Err(format!(
                "Dialogue expects {} actors, but DialogueCtx has {} actors",
                self.dialogue.actor_count(),
                actor_count
            )
            .into());
        }

        if !data.dialogue_ctx.allows_system_messages() && self.dialogue.has_system_messages() {
            return Err("Dialogue has system messages, but DialogueCtx does not allow them".into());
        }

        let language = self.store.engine.config().language().clone();
        self.boa_ctx
            .define_properties(self.store.data.clone(), language)?;

        let types = std::rc::Rc::new(self.dialogue.types().clone());
        let args = data
            .dialogue_ctx
            .args_state(self.dialogue.params(), types)?;
        // Only defines properties; no JS is evaluated while `data` is locked here.
        args.register_in_boa_context(&mut self.boa_ctx, &self.store.data)?;
        data.args = args;

        data.start_main(self.dialogue.nodes())?;
        drop(data);
        self.advance()?;

        Ok(self)
    }

    /// Runs lines until one waits for the player or the dialogue ends.
    ///
    /// Fails if more than [`MAX_LINES_WITHOUT_WAITING`] lines run first: a loop of lines that
    /// never wait (such as `eval` and `goto: 0`) would otherwise never give control back.
    fn advance(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let mut skipped: Option<()> = None;
        let mut lines_run = 0;

        loop {
            let mut data = self.store.data.borrow_mut();
            if data.call_stack.is_empty() {
                tracing::debug!("Call stack is empty, dialogue execution finished");
                break Ok(());
            }

            if let None = skipped.take() {
                if let Err(e) = Self::try_commit_fast_forward(
                    &self.store.engine,
                    &mut data,
                    &self.dialogue.nodes(),
                    true,
                ) {
                    tracing::debug!("Failed to commit fast forward: {}", e);
                };
            }

            if data.has_no_next_line(&self.dialogue.nodes()) {
                tracing::debug!("Cannot advance further, returning to caller");
                // Ending without a `return` line run in this call returns `undefined`.
                data.ret(JsValue::undefined());
                continue;
            }
            data.call_stack.advance();
            drop(data);

            match self.evaluate(&mut lines_run)? {
                ControlFlow::Continue(ContinueReason::Skip) => skipped = Some(()),
                ControlFlow::Continue(ContinueReason::ControlLine) => (),
                ControlFlow::Break(_) => break Ok(()),
            }
        }
    }

    /// Runs the current line, and those `goto` jumps to, counting each in `lines_run`.
    fn evaluate(
        &mut self,
        lines_run: &mut usize,
    ) -> Result<ControlFlow<(), ContinueReason>, Box<dyn std::error::Error>> {
        loop {
            *lines_run += 1;
            if *lines_run > MAX_LINES_WITHOUT_WAITING {
                let data = self.store.data.borrow();
                let cursor = data.call_stack.cursor();
                let index = cursor.line_position.index().unwrap_or_default();
                return Err(format!(
                    "{MAX_LINES_WITHOUT_WAITING} lines ran without waiting for the player \
                     (the last at {}[{index}]): the dialogue may loop forever",
                    cursor.node_key
                )
                .into());
            }

            let line_if = {
                self.store
                    .data
                    .borrow()
                    .current_line_if(&self.dialogue.nodes())
            };
            let line_if_result = match line_if {
                Some(line_if) => {
                    self.store.data.borrow_mut().evaluating_if = true;
                    let result = self.boa_ctx.eval_if(line_if);
                    self.store.data.borrow_mut().evaluating_if = false;
                    result?
                }
                None => true,
            };

            if !line_if_result {
                tracing::debug!("Line if condition evaluated to false, skipping line");
                break Ok(ControlFlow::Continue(ContinueReason::Skip));
            }

            let data = self.store.data.borrow();
            let line_type = data
                .current_line_type(&self.dialogue.nodes())
                .expect("Current line type should exist");
            drop(data);

            let ctx = &mut self.boa_ctx;

            let evaluated_line = {
                match line_type {
                    LineType::Message(message) => {
                        EvaluatedLine::Message(ctx.eval_texts(&message.texts)?)
                    }
                    LineType::Confirm(confirm) => {
                        let texts = ctx.eval_texts(&confirm.message.texts)?;
                        let response_texts = confirm
                            .response()
                            .map(|response_texts| {
                                Ok::<_, boa_engine::JsError>(EvaluatedResponse {
                                    yes: ctx.eval_texts(&response_texts.yes)?,
                                    no: ctx.eval_texts(&response_texts.no)?,
                                })
                            })
                            .transpose()?;
                        EvaluatedLine::Confirm(texts, response_texts)
                    }
                    LineType::Choice(choice) => {
                        let choice_texts = match &choice.items {
                            Items::Fixed(texts) => ctx.eval_choice_texts(texts)?,
                            Items::Expression(source) => {
                                eval_items::eval_choice_items(ctx, choice, source)?
                            }
                        };
                        let texts = choice
                            .message()
                            .map(|message| ctx.eval_texts(&message.texts))
                            .transpose()?;
                        EvaluatedLine::Choice(choice_texts, texts)
                    }
                    LineType::Selection(selection) => {
                        let texts = selection
                            .message()
                            .map(|message| ctx.eval_texts(&message.texts))
                            .transpose()?;
                        let (items, bounds) = eval_selection::eval_selection(ctx, selection)?;
                        EvaluatedLine::Selection(items, texts, bounds)
                    }
                    LineType::Eval(eval) => {
                        tracing::debug!("Evaluating Eval line: {}", eval.script);
                        EvaluatedLine::Eval(ctx.eval_script(&eval.script)?)
                    }
                    LineType::Goto(goto) => {
                        let target = match &goto.value {
                            GotoValue::Target(target) => target.clone(),
                            GotoValue::Template(template) => {
                                ctx.eval_template(template)?.parse()?
                            }
                        };
                        let data = self.store.data.borrow();
                        let node_key = data.call_stack.current_node_key();
                        let node = self
                            .dialogue
                            .nodes()
                            .get(node_key)
                            .expect("Current node should exist");
                        let line_index = target.resolve(node).ok_or_else(|| {
                            format!("goto target '{target}' is not a line of node '{node_key}'")
                        })?;
                        EvaluatedLine::Goto(target, line_index)
                    }
                    LineType::Call(call) => {
                        let node_key: NodeKey = match &call.target {
                            CallTarget::Node(node_key) => node_key.clone(),
                            CallTarget::Template(template) => {
                                NodeKey::try_from(ctx.eval_template(template)?)
                                    .map_err(|e| format!("call target '{template}': {e}"))?
                            }
                        };
                        let Some(called) = self.dialogue.nodes().get(&node_key) else {
                            return Err(format!("call target '{node_key}' is not a node").into());
                        };
                        let types = self.dialogue.types();
                        let params =
                            Self::eval_call_args(ctx, types, &node_key, called, &call.args)?;
                        EvaluatedLine::Call(node_key, params)
                    }
                    LineType::Return(r#return) => {
                        EvaluatedLine::Return(ctx.eval_expression(&r#return.expression)?)
                    }
                    LineType::Exit(exit) => {
                        use dialogue::ExitValue;
                        let code = match &exit.value {
                            ExitValue::Expression(source) => {
                                let value = ctx.eval_expression(source)?;
                                exit_code_of(&value).ok_or_else(|| {
                                    format!(
                                        "an exit code must be an integer from 0 to 255, \
                                         but '{source}' evaluated to {}",
                                        value.display()
                                    )
                                })?
                            }
                            ExitValue::ExitCode(code) => *code,
                        };
                        self.store.data.borrow_mut().exit(code);
                        break Ok(ControlFlow::Continue(ContinueReason::ControlLine));
                    }
                }
            };

            // What a control line does is taken from its evaluation here, not read back
            // from the visit history.
            let jump = match &evaluated_line {
                EvaluatedLine::Goto(_, line_index) => Jump::Goto(*line_index),
                EvaluatedLine::Call(target, params) => Jump::Call(target.clone(), params.clone()),
                EvaluatedLine::Return(value) => Jump::Return(value.clone()),
                _ => Jump::None,
            };

            let mut data = self.store.data.borrow_mut();
            let visit_index = data.visit_line(evaluated_line);

            match jump {
                Jump::Goto(line_index) => data.goto(line_index),
                Jump::Call(target, params) => {
                    let visit_index = visit_index.expect("A call line keeps its visits");
                    data.call(target, params, visit_index, self.dialogue.nodes())?;
                }
                Jump::Return(value) => data.ret(value),
                Jump::None => (),
            }

            match line_type {
                LineType::Goto(_) => continue,
                LineType::Eval(_) | LineType::Call(_) | LineType::Return(_) => {
                    break Ok(ControlFlow::Continue(ContinueReason::ControlLine));
                }
                _ => break Ok(ControlFlow::Break(())),
            }
        }
    }

    /// Evaluates the `args` of a call of `called` (named `node_key`), in the order written, and
    /// gives each param its value, in the order the node declares them. A call to a fixed node
    /// was checked when the dialogue was parsed; one to a template is checked here, once its
    /// target is known.
    fn eval_call_args(
        ctx: &mut BoaCtx,
        types: &dialogue::Types,
        node_key: &NodeKey,
        called: &Node,
        args: &CallArgs,
    ) -> Result<CallParams, Box<dyn std::error::Error>> {
        let params = called.params();
        if let Some(arg) = args.keys().find(|arg| !params.contains_key(arg)) {
            return Err(format!(
                "call of '{node_key}' gives arg '{arg}', which is not one of its params"
            )
            .into());
        }
        if let Some(param) = params.keys().find(|param| args.get(param).is_none()) {
            return Err(
                format!("call of '{node_key}' gives no arg for its param '{param}'").into(),
            );
        }

        let mut values = Vec::with_capacity(args.len());
        for (name, expression) in args {
            let value = ctx.eval_expression(expression)?;
            let param_type = params.get(name).expect("every arg is a param").param_type();
            let value = ArgValue::from_js(&value, param_type, types, ctx)?
                .map_err(|error| format!("arg '{name}' of the call of '{node_key}' {error}"))?;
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
    fn settle_message(engine: &Engine, data: &mut super::data::Data, nodes: &dialogue::Nodes) {
        // No line has been visited yet (or none is left), so no message is shown.
        if data.current_message_state_mut(nodes).is_none() {
            return;
        }
        let completed_at = View::new(engine, data, nodes)
            .as_message()
            .and_then(|message| message.completed_at());
        if let Some(completed_at) = completed_at {
            if let Some(message_state) = data.current_message_state_mut(nodes) {
                if !message_state.is_completed() {
                    message_state.complete(completed_at);
                }
            }
        }
    }

    fn try_commit_fast_forward(
        engine: &Engine,
        data: &mut super::data::Data,
        nodes: &dialogue::Nodes,
        re_enter: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        Self::settle_message(engine, data, nodes);
        let now = data.clock.now();
        // Re-entering keeps fast forward on, counting from `now`; otherwise it is released.
        let start = if re_enter {
            data.playback.restart_fast_forward(now)
        } else {
            data.playback.release_fast_forward()
        }
        .ok_or("Not in fast forward state")?;
        let elapsed = now.since(start);

        let msg = "No current line to commit fast forward. Probably the first line has not been visited yet";
        let current_line_type = data.current_line_type(nodes).ok_or(msg)?;

        match current_line_type {
            LineType::Message(_) => data
                .visiting_state_mut::<MessageState>()
                .map(|message_state| message_state.commit_fast_forward(elapsed))
                .ok_or("No message visiting state found"),
            LineType::Confirm(_) => data
                .visiting_state_mut::<ConfirmState>()
                .map(|cs| cs.message_state.commit_fast_forward(elapsed))
                .ok_or("No confirm visiting state found"),
            LineType::Choice(_) => data
                .visiting_state_mut::<ChoiceState>()
                .map(|cs| cs.message_mut().commit_fast_forward(elapsed))
                .ok_or("No choice visiting state found"),
            LineType::Selection(_) => data
                .visiting_state_mut::<SelectionState>()
                .map(|ss| ss.message_mut().commit_fast_forward(elapsed))
                .ok_or("No selection visiting state found"),
            _ => Err("Cannot commit fast forward on non-message line".into()),
        }?;

        Ok(())
    }
}

/// How many lines may run, each `goto` jump counted, before one waits for the player.
const MAX_LINES_WITHOUT_WAITING: usize = 10_000;

/// Where a visited line moves execution, besides on to the next line.
enum Jump {
    None,
    Goto(usize),
    Call(NodeKey, CallParams),
    Return(JsValue),
}

#[derive(Debug)]
enum ContinueReason {
    Skip,
    ControlLine,
}

/// The exit code `value` names, if it is a number that is an integer from 0 to 255.
///
/// Stricter than JavaScript's `ToUint8`, which wraps 300 to 44 and turns `undefined` or `NaN`
/// into 0: a mistake in an `exit` expression would end the dialogue as if it had succeeded.
fn exit_code_of(value: &boa_engine::JsValue) -> Option<u8> {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line_state::TotalRange;
    use crate::visiting_states::VisitingCounting;
    use crate::{ArgError, Dialogue, DialogueCtx, Engine};
    use boa_engine::JsValue;
    use dialogue::MessageKind;

    fn runner_with_args(
        raw_dialogue: &str,
        args: &str,
    ) -> Result<Runner, Box<dyn std::error::Error>> {
        let dialogue: Dialogue = raw_dialogue.parse().unwrap();
        let ctx = DialogueCtx::builder().args(Some(args)).unwrap().build();
        Runner::new(Engine::default(), dialogue, ctx)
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
  - eval: count = count + 1
  - eval: count = count + 1
  - eval: name = "changed"
  - confirm: OK?
  - eval: count = 10
  - eval: count = 10
"#,
            r#"{"count": 1, "name": "a"}"#,
        )
        .unwrap();

        // instantiate で confirm まで進む。2 回の代入は 1 件にまとめられ、
        // immutable な name への代入 (sloppy mode) は無視される
        assert_eq!(
            runner.take_arg_changes(),
            vec![ArgChange {
                key: "count".into(),
                old: ArgValue::from(1),
                new: ArgValue::from(3),
            }]
        );
        assert!(runner.take_arg_changes().is_empty());

        runner.dispatch(Action::Skip);
        runner.dispatch(Action::Confirm(true));
        assert_eq!(
            runner.take_arg_changes(),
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

    #[test]
    fn test_mut_maps_and_records_are_written_into() {
        let mut runner = runner_with_args(
            r#"
types:
  Quest:
    id: string
    reward: integer
    due?: integer
  Player:
    name: string
    bag: map<integer>
    quests: list<Quest>
params:
  player: mut Player
  fixed: map<integer>
nodes:
  main:
  - eval: |
      globalThis.same = player === player && player.bag === player.bag;
      globalThis.bag = player.bag;
      player.bag.potion -= 1;
      player.bag.ether = 3;
      delete player.bag.herb;
      player.quests[0].due = 5;
      player.quests[0].reward = 20;
      fixed.potion = 0;
  - call: show
    args:
      quest: player.quests[0]
  - confirm: OK?
  show:
    params:
      quest: Quest
    lines:
    - eval: globalThis.shown = JSON.stringify(params.quest)
"#,
            r#"{"player": {"name": "a", "bag": {"potion": 2, "herb": 1}, "quests": [{"id": "q", "reward": 10}]}, "fixed": {"potion": 2}}"#,
        )
        .unwrap();

        runner.boa_ctx.eval_for_assert(
            r#"
            function throws(f, text) {
                try { f(); } catch (e) { return e instanceof TypeError && e.message.includes(text); }
                return false;
            }
            assert(same, "reading a value twice gives the same object");
            assert_eq(Object.keys(player.bag).join(), "potion,ether", "keys");
            assert_eq(bag.potion, 1, "a proxy read before shows the current value");
            assert_eq(JSON.stringify(player.quests), '[{"id":"q","reward":20,"due":5}]', "fields in declared order");
            assert_eq(shown, '{"id":"q","reward":20,"due":5}', "a proxy given as a call arg");
            assert(Array.isArray(player.quests), "a list is an array");
            assert_eq(player.quests.map(q => q.id).join(), "q", "array methods");
            assert_eq([...player.quests].length, 1, "iterable");
            assert_eq(Object.getPrototypeOf(player), null, "no prototype");
            assert_eq("ether" in player.bag, true, "in");
            assert_eq(fixed.potion, 2, "an immutable map is not written into");
            assert(Object.isFrozen(fixed), "an immutable map is frozen");

            assert(throws(() => player.quests.push({ id: "x", reward: 1 }),
                "arg 'player' at .quests cannot be changed by writing into a list"), "push");
            assert(throws(() => { player.quests[0] = { id: "x", reward: 1 }; }, "writing into a list"), "index");
            assert(throws(() => { player.quests.length = 0; }, "writing into a list"), "length");
            assert(throws(() => { player.bag.potion = "1"; },
                "arg 'player' at .bag.potion expects a safe integer, got string"), "type");
            assert(throws(() => { player.bag["a b"] = 1; }, "at .bag has a key that is no name"), "key");
            assert(throws(() => { player.level = 1; },
                "arg 'player' has field 'level', which type Player does not declare"), "field");
            assert(throws(() => { delete player.name; }, "lacks field 'name' of type Player"), "delete");
            assert(throws(() => Object.freeze(player.bag), "cannot be changed by defining"), "freeze");
            assert_eq(player.bag.potion, 1, "a refused write changes nothing");
            "#,
        );

        let player = |json: &str| {
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            let types = runner_types();
            ArgValue::from_json(&value, &"Player".parse().unwrap(), &types).unwrap()
        };
        assert_eq!(
            runner.take_arg_changes(),
            vec![ArgChange {
                key: "player".into(),
                old: player(
                    r#"{"name": "a", "bag": {"potion": 2, "herb": 1}, "quests": [{"id": "q", "reward": 10}]}"#
                ),
                new: player(
                    r#"{"name": "a", "bag": {"potion": 1, "ether": 3}, "quests": [{"id": "q", "reward": 20, "due": 5}]}"#
                ),
            }]
        );

        // Assigning the whole arg keeps its proxy, which shows the new value.
        runner.boa_ctx.eval_for_assert(
            r#"
            const before = player;
            player = { ...player, name: "b", quests: [] };
            assert(before === player, "the same proxy");
            assert_eq(before.name, "b", "it shows the new value");
            assert_eq(before.bag.potion, 1, "the map was copied");
            "#,
        );
        assert_eq!(
            runner.args_json(),
            r#"{"player":{"name":"b","bag":{"potion":1,"ether":3},"quests":[]},"fixed":{"potion":2}}"#
        );
        runner
            .set_args(r#"{"player": {"name": "c", "bag": {}, "quests": []}}"#)
            .unwrap();
        runner
            .boa_ctx
            .eval_for_assert(r#"assert_eq(JSON.stringify(player.bag), "{}", "the host's value");"#);
    }

    /// The types of [`test_mut_maps_and_records_are_written_into`].
    fn runner_types() -> dialogue::Types {
        let dialogue: Dialogue =
            "types:\n  Quest:\n    id: string\n    reward: integer\n    due?: integer\n  Player:\n    name: string\n    bag: map<integer>\n    quests: list<Quest>\nnodes:\n  main: []\n"
                .parse()
                .unwrap();
        dialogue.types().clone()
    }

    #[test]
    fn test_compound_args_are_checked_when_assigned() {
        for (script, expected) in [
            (
                "quests = [{ id: 1, reward: 1 }]",
                "arg 'quests' at [0].id expects a string, got number",
            ),
            (
                "quests = [{ id: 'a' }]",
                "arg 'quests' at [0] lacks field 'reward' of type Quest",
            ),
            ("quests = {}", "arg 'quests' expects an array, got object"),
        ] {
            let error = runner_with_args(
                &format!(
                    "types:\n  Quest:\n    id: string\n    reward: integer\nparams:\n  quests: mut list<Quest>\nnodes:\n  main:\n  - eval: \"{script}\"\n"
                ),
                r#"{"quests": []}"#,
            )
            .err()
            .expect("the assignment should fail");
            assert!(error.to_string().contains(expected), "{script}: {error}");
        }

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
        let error = error
            .downcast::<ArgsError>()
            .expect("an args error is an ArgsError");
        assert!(
            matches!(*error, ArgsError::Invalid(ref errors) if errors == &[ArgError::Missing("hp".into())]),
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

        assert!(runner.dispatch(Action::ToggleFastForward));
        runner.advance_time(std::time::Duration::from_secs(60));
        assert!(runner.dispatch(Action::Advance));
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
            runner.dispatch(Action::ToggleFastForward),
            "entering fast forward"
        );
        assert!(runner.store.data.borrow().playback.is_fast_forward());
        assert!(
            runner.dispatch(Action::ToggleFastForward),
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
        assert!(!runner.dispatch(Action::SetSelected(key("sword"), true)));
        assert!(runner.dispatch(Action::Skip));
        assert_eq!(selected(&mut runner), ["potion"]);
        runner
            .boa_ctx
            .eval_for_assert(r#"assert_eq(lines.pick.selected, undefined, "not committed yet");"#);

        assert!(runner.dispatch(Action::SetSelected(key("sword"), true)));
        // `max` is 2.
        assert!(!runner.dispatch(Action::SetSelected(key("shield"), true)));
        assert!(!runner.dispatch(Action::SetSelected(key("axe"), true)));
        // Not committed, so the line waits.
        assert!(!runner.dispatch(Action::Advance));
        assert!(runner.dispatch(Action::SetSelected(key("potion"), false)));
        assert!(runner.dispatch(Action::SetSelected(key("potion"), false)));
        assert!(runner.dispatch(Action::SetSelected(key("shield"), true)));
        assert_eq!(selected(&mut runner), ["sword", "shield"]);
        {
            let view = runner.view.as_selection().unwrap();
            assert!(view.can_commit());
            assert!(!view.can_select_more());
        }

        assert!(runner.dispatch(Action::Commit));
        runner.update_view();
        assert!(matches!(runner.view, View::Message(_)), "{:?}", runner.view);
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(JSON.stringify(prev.selected), '["sword","shield"]', "committed keys");
            assert_eq(prev.selected_at instanceof Date, true, "selected_at is a Date");
            assert_eq(JSON.stringify(prev.quantities), '{"sword":1,"shield":1}', "each is 1");
        "#,
        );
        assert!(!runner.dispatch(Action::Commit));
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

        assert!(runner.dispatch(Action::SetQuantity(key("potion"), -20)));
        assert!(!runner.dispatch(Action::SetQuantity(key("potion"), -21)));
        assert!(!runner.dispatch(Action::SetQuantity(key("ether"), -1)));
        assert!(runner.dispatch(Action::SetQuantity(key("ether"), 5)));
        assert!(runner.dispatch(Action::SetQuantity(key("ether"), 5)));
        // Selecting an item that has a quantity keeps it.
        assert!(runner.dispatch(Action::SetSelected(key("ether"), true)));
        assert!(runner.dispatch(Action::SetSelected(key("elixir"), true)));
        assert!(runner.dispatch(Action::SetQuantity(key("elixir"), 0)));

        runner.update_view();
        {
            let view = runner.view.as_selection().unwrap();
            assert!(!view.can_increase(&key("ether")));
            assert!(!view.can_decrease(&key("potion")));
        }
        assert!(runner.dispatch(Action::Commit));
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
        assert!(!runner.dispatch(Action::Commit));
        assert!(runner.dispatch(Action::SetSelected("1".parse().unwrap(), true)));
        assert!(runner.dispatch(Action::Commit));
        runner.update_view();
        let message = runner.view.as_message().expect("a message is shown");
        assert_eq!(message.text(), "b", "prev.selected has \"1\"");
    }

    #[test]
    fn test_selection_total_and_valid_decide_the_commit() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'var gold = 100; var room = 4'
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
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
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
        assert!(!runner.dispatch(Action::Commit));
        // Over the total's max.
        assert!(!runner.dispatch(Action::SetQuantity(key("potion"), 5)));
        assert!(runner.dispatch(Action::SetQuantity(key("potion"), 4)));

        // 4 potions cost 200: refused, and the selection stays open.
        runner.update_view();
        assert!(runner.view.as_selection().unwrap().can_commit());
        assert!(runner.dispatch(Action::Commit));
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
        assert!(runner.dispatch(Action::SetQuantity(key("ether"), -1)));
        runner.update_view();
        assert!(!runner.view.as_selection().unwrap().is_rejected());
        assert!(runner.dispatch(Action::SetQuantity(key("potion"), 5)));
        assert!(runner.dispatch(Action::Commit));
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

        let mut runner = run("      valid: '1'").unwrap();
        assert!(!runner.dispatch(Action::Commit));
        runner.update_view();
        let view = runner.view.as_selection().expect("still the selection");
        assert!(!view.is_committed() && !view.is_rejected());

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
    fn test_choice_items_come_from_an_expression_each_visit() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'var quests = [{ id: "wolves", title: { en: "Wolves", ja: "狼退治" } }]'
  - id: board
    choice: '[...quests.map(q => ({ key: q.id, text: q.title })), { key: "later", text: "Later" }]'
    options:
      default: later
      timeout: 2.0
  - if: lines.board.selected === "later"
    exit: 1
  - eval: 'quests.push({ id: "bandits", title: "Bandits" })'
  - goto: board
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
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
        assert!(runner.dispatch(Action::Select("wolves".parse().unwrap())));
        assert_eq!(
            choices(&mut runner),
            [
                pair("wolves", "Wolves"),
                pair("bandits", "Bandits"),
                pair("later", "Later")
            ]
        );
        // The default is picked when the time is up.
        runner.advance_time(std::time::Duration::from_secs(3));
        runner.update_view();
        assert!(runner.dispatch(Action::Advance));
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
                "item [0] has 'max', which is not one of key, text",
            ),
            (
                "'[{ key: \"a\", text: \"A\" }]'",
                "      default: b",
                "have no 'b', which options.default names",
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
    fn test_selection_items_come_from_an_expression_each_visit() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: |
      var bag = [
        { id: 'potion', name: 'Potion', count: 3 },
        { id: 'ether', name: { en: 'Ether', ja: 'エーテル' }, count: 1 },
      ]
  - id: sell
    selection: 'bag.map(item => ({ key: item.id, text: item.name, min: -item.count, initial: item.id === "ether" ? -1 : 0 }))'
    options:
      quantity:
        max: 0
  - eval: 'var sold = JSON.stringify(lines.sell.quantities); bag.push({ id: "elixir", name: "Elixir", count: 2 })'
  - goto: sell
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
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
        assert!(runner.dispatch(Action::SetQuantity(key("potion"), -3)));
        assert!(!runner.dispatch(Action::SetQuantity(key("elixir"), -1)));
        assert!(runner.dispatch(Action::Commit));
        runner
            .boa_ctx
            .eval_for_assert(r#"assert_eq(sold, '{"potion":-3,"ether":-1}', "quantities");"#);

        // Reached again, with what the bag holds then.
        let keys: Vec<String> = items(&mut runner).into_iter().map(|item| item.0).collect();
        assert_eq!(keys, ["potion", "ether", "elixir"]);
        assert!(runner.dispatch(Action::SetQuantity(key("elixir"), -2)));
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
        assert!(runner.dispatch(Action::Commit));
        runner.update_view();
        assert_eq!(runner.view, View::Terminated(3));
    }

    #[test]
    fn test_selection_bounds_are_evaluated_each_visit() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'var stock = 2; var gold = 120'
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
  - eval: 'stock = 5'
  - goto: shop
"#
        .parse()
        .unwrap();
        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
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
        assert!(!runner.dispatch(Action::SetQuantity(key("ether"), 3)));
        assert!(runner.dispatch(Action::Commit));

        // Reached again, with more in stock.
        assert_eq!(range(&mut runner, "potion"), (-5, 20, -3));
        assert!(runner.dispatch(Action::SetQuantity(key("potion"), -5)));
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
    fn test_arg_mutation_type_error() {
        let result = runner_with_args(
            "params:\n  count: mut integer\nnodes:\n  main:\n  - eval: count = 'x'\n",
            r#"{"count": 1}"#,
        );
        let err = result
            .err()
            .expect("assigning a string to an integer must fail");
        assert!(err.to_string().contains("expects a safe integer"), "{err}");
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
        runner.dispatch(Action::Skip);
        runner.dispatch(Action::Confirm(true));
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
            runner.dispatch(Action::Skip);
            if !runner.dispatch(Action::Confirm(true)) {
                runner.dispatch(Action::Advance);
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
            runner.dispatch(Action::Skip);
            runner.update_view();
            texts.push(runner.view().message().unwrap().to_owned());
            runner.dispatch(Action::Advance);
        }
        panic!("the dialogue did not end: {texts:?}");
    }

    #[test]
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
    eval: actors[1].name = "changed"; actors[1].data.portrait = "changed"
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
        runner.advance_time(elapsed);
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
  foo:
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
            assert(lines[0].returned_at instanceof Date, "returned_at should be a Date");
            assert(lines[1].returned_at instanceof Date, "returned_at should be a Date");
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
nodes:
  main:
  - eval: 'globalThis.n = 0'
  - call: foo
  - call: foo
  - message: end
  foo:
  - eval: 'n += 1'
  - if: n === 1
    return: 42
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines[1].returned, 42, "The first call ran the return line");
            assert_eq(lines[2].returned, undefined, "The second call ended without returning");
            assert(lines[2].returned_at instanceof Date, "The second call has returned");
            "#,
        );
    }

    /// An `eval` line's `value` is its script's value on the latest visit, and `undefined`
    /// before the line is visited.
    #[test]
    fn eval_value_is_visible_to_js() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - id: count
    eval: 'globalThis.n = (globalThis.n ?? 0) + 1; n * 10'
  - if: n < 3
    goto: count
  - if: lines.count.value === 30
    message: ok
  - id: later
    eval: '"never yet"'
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(lines.count.value, 30, "The latest visit's value");
            assert_eq(lines.later.value, undefined, "An eval line not visited yet");
            assert_eq(lines[1].value, undefined, "A goto has no value");
            "#,
        );
    }

    #[test]
    fn a_called_node_reads_its_params() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'globalThis.seen = []; globalThis.name = "Alice"'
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
    lines:
    - eval: 'params.name = "changed"; seen.push(`${params.name}x${params.times}`)'
    - return: Object.keys(params).join()
  count:
    params:
      n: integer
    lines:
    - eval: 'seen.push(params.n)'
    - if: params.n > 1
      call: count
      args:
        n: params.n - 1
    - eval: 'seen.push(params.n)'
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // Params are read-only and in declaration order; each call of `count` keeps its own.
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(JSON.stringify(seen), '["Alicex2",3,2,1,1,2,3]', "seen");
            assert_eq(lines[1].returned, "name,times", "params in declaration order");
            assert_eq(Object.keys(params).length, 0, "main has no params");
            "#,
        );
    }

    #[test]
    fn a_call_line_keeps_the_args_it_gave() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'globalThis.seen = []; globalThis.before = lines[3].args'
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
    lines:
    - if: params.n > 1
      call: count
      args:
        n: params.n - 1
    - eval: 'seen.push(lines[0].args.n)'
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // `args` holds the values the params got, coerced and in declaration order, frozen
        // like `params`. A node with no params gets an empty object; a line not visited yet
        // has none. Like `returned`, it comes from the latest visit the call can see: the
        // innermost `count` (n = 1) skips its `call` line and sees its caller's visit.
        runner.boa_ctx.eval_for_assert(
            r#"
            assert_eq(before, undefined, "a call line not visited yet has no args");
            assert_eq(JSON.stringify(lines[1].args), '{"name":"Alice","times":2}', "greet");
            assert(Object.isFrozen(lines[1].args), "args are frozen");
            assert_eq(Object.getPrototypeOf(lines[1].args), null, "args have no prototype");
            assert_eq(JSON.stringify(lines[2].args), '{}', "a node with no params");
            assert_eq(lines[3].args.n, 2, "count");
            assert_eq(JSON.stringify(seen), '[1,1]', "seen");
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
        *parts.nodes.main_mut() = dialogue::Node::new(params, Vec::new()).unwrap();
        let dialogue = Dialogue::from_parts(parts).unwrap();
        let error = Runner::new(Engine::default(), dialogue, DialogueCtx::default())
            .err()
            .expect("main with params should be refused");
        assert!(error.to_string().contains("cannot take params"), "{error}");
    }

    #[test]
    fn a_loop_that_never_waits_is_an_error() {
        for lines in [
            "  - eval: x = 1\n  - goto: 0\n",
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
        // 3000 times `eval` and `goto` before each message: 6000 lines each time.
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'globalThis.n = 0'
  - id: loop
    eval: 'n += 1'
  - if: n % 3000 !== 0
    goto: loop
  - message: '${n}'
  - if: n < 9000
    goto: loop
  - exit: 0
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        for _ in 0..3 {
            runner.update_view();
            assert!(
                matches!(runner.view(), View::Message(_)),
                "{:?}",
                runner.view()
            );
            runner.dispatch(Action::Skip);
            runner.dispatch(Action::Advance);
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
nodes:
  main:
  - eval: 'globalThis.depth = 0'
  - call: foo
  - message: done
  foo:
  - eval: 'depth += 1'
  - if: depth < 3
    call: foo
  - return: (depth -= 1, (depth + 1) * 10)
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));

        let data = runner.store.data.borrow();
        let returned = |node_key: &NodeKey, line: usize| -> Vec<Option<JsValue>> {
            let visits = data.visiting_states.line_visits(node_key).unwrap();
            let VisitingCounting::Call(states) = &visits[line].1 else {
                panic!("line {line} of {node_key} should be a call");
            };
            states
                .iter()
                .map(|s| s.returned().map(|r| r.value.clone()))
                .collect()
        };
        // foo runs at depths 1 to 3 and returns depth * 10. The first `call: foo` visit (at
        // depth 1) called depth 2, and the second (at depth 2) called depth 3.
        assert_eq!(
            returned(&"foo".parse().unwrap(), 1),
            vec![Some(JsValue::from(20)), Some(JsValue::from(30))]
        );
        assert_eq!(returned(&NodeKey::main(), 1), vec![Some(JsValue::from(10))]);
    }

    #[test]
    fn recursive_calls_see_their_own_visits_in_js() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'globalThis.depth = 0; globalThis.seen = []'
  - call: foo
  - message: done
  foo:
  - eval: 'depth += 1'
  - if: depth < 3
    call: foo
  - eval: 'seen.push(`${depth}:${lines[1].returned}:${lines[1].visited_count}:${lines[1].visited_count_in_call}`)'
  - return: (depth -= 1, (depth + 1) * 10)
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // Depth 3 does not visit line 1, so it sees depth 2's visit, which has not returned
        // yet. Depths 2 and 1 see their own visit, not a nested one. visited_count counts
        // every visit of the line, nested ones included; visited_count_in_call only the
        // call's own.
        runner.boa_ctx.eval_for_assert(
            r#"assert_eq(JSON.stringify(seen), '["3:undefined:2:0","2:30:2:1","1:20:2:1"]', "seen");"#,
        );
    }

    #[test]
    fn visits_in_call_count_only_the_current_call() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'globalThis.seen = []'
  - call: foo
  - call: foo
  - message: done
  foo:
  - eval: 'globalThis.n = 0'
  - id: loop
    eval: 'n += 1; globalThis.entered = self.entered_count_in_call'
  - if: n < 3
    goto: loop
  - eval: >-
      seen.push([lines.loop.visited_count, lines.loop.visited_in_call,
      lines.loop.visited_count_in_call, entered,
      lines[3].visited_in_call].join())
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        // A goto loop visits `loop` three times in each call; the second call does not count
        // the first call's visits, and its third entering is the third in the call. Line 3 is
        // the one running, not visited yet.
        runner.boa_ctx.eval_for_assert(
            r#"assert_eq(JSON.stringify(seen), '["3,true,3,3,false","6,true,3,3,false"]', "seen");"#,
        );
    }

    #[test]
    fn a_later_call_sees_visits_of_an_earlier_call() {
        let dialogue: Dialogue = r#"
nodes:
  main:
  - eval: 'globalThis.seen = []'
  - call: foo
  - call: foo
  - message: done
  foo:
  - eval: 'seen.push(String(lines[1].returned))'
  - call: bar
  bar:
  - return: 7
"#
        .parse()
        .unwrap();

        let mut runner = Runner::new(Engine::default(), dialogue, DialogueCtx::default()).unwrap();
        runner.update_view();
        assert!(matches!(runner.view(), View::Message(_)));
        runner
            .boa_ctx
            .eval_for_assert(r#"assert_eq(JSON.stringify(seen), '["undefined","7"]', "seen");"#);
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

        let dialogue3: Dialogue = "nodes:\n  main:".parse().unwrap();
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
            // A script may still hold statements.
            ("  - eval: 'let a = 4; a'\n  - exit: 'a'\n", 4),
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

        runner.dispatch(Action::Select("foo".parse().unwrap()));
        runner.dispatch(Action::Advance);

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
            runner.advance_time(step);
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
        runner.advance_time(std::time::Duration::from_secs(60));
        assert!(runner.dispatch(Action::Advance));
        runner.update_view();
        assert_eq!(runner.view().message(), Some(""));
    }

    #[test]
    fn a_message_completes_when_it_typed_out_however_often_the_view_is_updated() {
        use std::time::Duration;
        let at_once = typed_out_at(|runner| runner.advance_time(Duration::from_secs(60)));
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
                assert!(runner.dispatch(Action::ToggleFastForward));
                tick(runner, Duration::from_secs(60), step);
                assert!(runner.dispatch(Action::ToggleFastForward));
            }
        };
        let at_once = typed_out_at(fast_forward(Duration::from_secs(60)));
        let by_frame = typed_out_at(fast_forward(Duration::from_millis(1)));
        assert!(close(at_once, by_frame), "{at_once:?} != {by_frame:?}");
        let without = typed_out_at(|runner| runner.advance_time(Duration::from_secs(60)));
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
        runner.advance_time(std::time::Duration::from_secs(10));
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
        runner.advance_time(std::time::Duration::from_secs(2));
        runner.update_view();
        let choice = runner.view().as_choice().expect("a choice is shown");
        assert!(!choice.is_available(), "the message should still be typing");
        assert!(!choice.is_expired());
        assert_eq!(choice.selected(), None);
        assert_eq!(choice.remaining_time(), std::time::Duration::from_secs(1));
        assert!(!runner.dispatch(Action::Advance));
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

        runner.advance_time(std::time::Duration::from_secs(2));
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
        assert!(!runner.dispatch(Action::Select("a".parse().unwrap())));
        assert!(runner.dispatch(Action::Advance));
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
}

//! The JavaScript engine: evaluates a dialogue's expressions and texts, and gives them the
//! dialogue's state to read.
//!
//! Only this module knows the engine, Boa: what it gives the rest of the crate is plain Rust data.

mod arg_value;
mod args;
mod clock;
mod copy_cache;
mod error;
mod evaluated;
mod freeze;
mod items;
mod kept;
mod plain_value;

pub(crate) use error::ScriptError;
pub(crate) use evaluated::{
    EvaluatedChoiceItem, EvaluatedChoiceTexts, EvaluatedResponse, EvaluatedTexts,
};
pub(crate) use items::GivenItem;
pub(crate) use kept::NotData;
pub(crate) use plain_value::PlainValue;

use super::arg_value::{ArgValue, PathError};
use super::clock::Clock;
use super::data::{Data, Evaluating};
use super::engine::Engine;
use super::files::FileId;
use super::kept_value::KeptValue;
use super::random::Random;
use super::visit::EventVisit;
use crate::marked_text::{MarkedText, SpanKind};
use dialogue::{
    ChoiceTexts, GotoTarget, JsExpression, LineIf, Markup, MarkupNode, ParamName, ParamType,
    TemplateText, Text, Texts, TypeScope,
};

use boa_engine::context::HostHooks;
use boa_engine::object::builtins::JsArray;
use boa_engine::object::{FunctionObjectBuilder, IntegrityLevel, ObjectInitializer};
use boa_engine::property::PropertyDescriptor;
use boa_engine::realm::Realm;
use boa_engine::{
    Context, JsError, JsNativeError, JsObject, JsResult, JsString, JsValue, NativeFunction, Source,
    js_string,
};
use language_tags::LanguageTag;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Keeps JavaScript from making more JavaScript, with `eval` or `Function`: the dialogue's own is
/// checked when it is parsed, to hold only expressions that change nothing.
struct Hooks;

impl HostHooks for Hooks {
    fn ensure_can_compile_strings(
        &self,
        _realm: Realm,
        _parameters: &[JsString],
        _body: &JsString,
        _direct: bool,
        _context: &mut Context,
    ) -> JsResult<()> {
        Err(JsNativeError::typ()
            .with_message("a dialogue cannot run code from a string")
            .into())
    }
}

/// Frees what the engine no longer uses, which it otherwise does as it sees fit.
#[cfg(test)]
pub(crate) fn collect_garbage() {
    boa_engine::gc::force_collect();
}

#[derive(Debug)]
pub(crate) struct BoaCtx {
    context: Context,
    /// The language of the text being evaluated, while [`BoaCtx::eval_texts`] evaluates the
    /// text of one language: `actors` gives names in it.
    text_language: Rc<RefCell<Option<LanguageTag>>>,
    /// The file whose JavaScript runs.
    file: FileId,
    /// The global objects of each file entered so far. Each has its own, so that an imported
    /// file sees no arg or variable of the file that calls it, nor the other way round.
    realms: HashMap<FileId, Realm>,
    /// What `Math.random()` gives, in every file.
    random: Random,
    /// Whether the expression being evaluated may read what differs each time, a random number
    /// or the real time: only that of a `compute` line, which keeps what it read.
    may_vary: Rc<Cell<bool>>,
}

impl BoaCtx {
    /// A context whose `Date` and `Temporal` read the time of `clock`, the dialogue's, and whose
    /// `Math.random` gives the numbers of `random`, or ones of a seed of its own.
    pub(crate) fn new(clock: Clock, random: Option<Random>) -> Self {
        let mut context = Context::builder()
            .clock(Rc::new(clock))
            .host_hooks(Rc::new(Hooks))
            .build()
            .expect("a context with the default intrinsics builds");
        let realm = context.realm().clone();
        let random = random.unwrap_or_else(|| Random::new(Self::random_seed(&mut context)));
        Self {
            context,
            text_language: Rc::default(),
            file: FileId::MAIN,
            realms: HashMap::from([(FileId::MAIN, realm)]),
            random,
            may_vary: Rc::default(),
        }
    }

    /// A seed that differs each time, from the engine's own `Math.random`, which also works on
    /// the web.
    fn random_seed(context: &mut Context) -> u64 {
        let mut bits = || {
            let number = context
                .eval(Source::from_bytes("Math.random()"))
                .expect("the engine's own Math.random runs")
                .as_number()
                .expect("Math.random gives a number");
            (number * (1_u64 << 32) as f64) as u64
        };
        (bits() << 32) | bits()
    }

    /// The dialogue's random numbers.
    pub(crate) fn random(&self) -> &Random {
        &self.random
    }

    /// Fails if `kept`, which was read, cannot be given to JavaScript: a value of `Temporal` may
    /// be none.
    pub(crate) fn check_kept(&mut self, kept: &KeptValue) -> Result<(), ScriptError> {
        kept::to_js(kept, &mut self.context)?;
        Ok(())
    }

    /// Makes `file` the one whose JavaScript runs, before the first line of a node in it. The
    /// first time, its runtime globals are defined, but no args: those are the dialogue's own.
    pub(crate) fn enter_file(
        &mut self,
        file: FileId,
        data: &Rc<RefCell<Data>>,
        engine: &Engine,
    ) -> Result<(), ScriptError> {
        if self.file == file {
            return Ok(());
        }
        self.file = file;
        if let Some(realm) = self.realms.get(&file) {
            self.context.enter_realm(realm.clone());
            return Ok(());
        }
        let realm = self.context.create_realm()?;
        self.realms.insert(file, realm.clone());
        self.context.enter_realm(realm);
        self.define_properties(data, engine)?;
        self.freeze_globals()
    }

    /// Freezes the current file's global object and all it leads to, once its globals are
    /// defined: from then on no expression can change anything that another one reads.
    pub(crate) fn freeze_globals(&mut self) -> Result<(), ScriptError> {
        Ok(freeze::freeze_globals(&mut self.context)?)
    }

    /// Evaluates a line's `if`. Only `true` and `false` are accepted: any other value, truthy
    /// or falsy, is a `TypeError`.
    pub(crate) fn eval_if(&mut self, line_if: &LineIf) -> Result<bool, ScriptError> {
        self.eval_boolean(line_if.expression())?.map_err(|given| {
            let message =
                format!("if must evaluate to a boolean, but `{line_if}` evaluated to {given}");
            JsError::from(JsNativeError::typ().with_message(message)).into()
        })
    }

    /// Evaluates `expression`, which should give a boolean: `Err` tells the value it gave
    /// instead and its type, for the caller to say what it was for.
    pub(crate) fn eval_boolean(
        &mut self,
        expression: &JsExpression,
    ) -> Result<Result<bool, String>, ScriptError> {
        let value = self.eval_expression(expression)?;
        Ok(value
            .as_boolean()
            .ok_or_else(|| format!("{} ({})", value.display(), value.type_of())))
    }

    /// Evaluates `expression`, which should give a number or a boolean.
    pub(crate) fn eval_plain(
        &mut self,
        expression: &JsExpression,
    ) -> Result<PlainValue, ScriptError> {
        Ok(PlainValue::new(&self.eval_expression(expression)?))
    }

    /// Evaluates `expression`, which should give a value of type `ty`, whose record types are
    /// named in `types`.
    pub(crate) fn eval_arg(
        &mut self,
        expression: &JsExpression,
        ty: &ParamType,
        types: &TypeScope,
    ) -> Result<Result<ArgValue, PathError>, ScriptError> {
        let value = self.eval_expression(expression)?;
        Ok(arg_value::from_js(&value, ty, types, &mut self.context)?)
    }

    /// Evaluates `expression`, which should give data, to be kept.
    pub(crate) fn eval_data(
        &mut self,
        expression: &JsExpression,
    ) -> Result<Result<KeptValue, NotData>, ScriptError> {
        let value = self.eval_expression(expression)?;
        Ok(kept::from_js(&value, &mut self.context)?)
    }

    /// Evaluates `expression`, which should give an array of items: objects with a `key` and a
    /// `text`, and of the other properties only `others`. The keys must be unique. `Err` says
    /// what is wrong with them.
    pub(crate) fn eval_items(
        &mut self,
        expression: &JsExpression,
        others: &'static [&'static str],
    ) -> Result<Result<Vec<GivenItem>, String>, ScriptError> {
        let value = self.eval_expression(expression)?;
        Ok(items::read_items(&mut self.context, &value, others))
    }

    /// Evaluates `expression` as one expression: `{a: 1}` is an object, not a block.
    fn eval_expression(&mut self, expression: &JsExpression) -> JsResult<JsValue> {
        let source = expression.source();
        self.context.eval(Source::from_bytes(source.as_bytes()))
    }

    /// Evaluates the expression of a `compute` line, as [`BoaCtx::eval_data`] does. It alone may
    /// read a random number or the real time.
    pub(crate) fn eval_compute(
        &mut self,
        expression: &JsExpression,
    ) -> Result<Result<KeptValue, NotData>, ScriptError> {
        self.may_vary.set(true);
        let value = self.eval_expression(expression);
        self.may_vary.set(false);
        Ok(kept::from_js(&value?, &mut self.context)?)
    }

    /// An error if `name` is read by an expression that may not (see [`BoaCtx::may_vary`]).
    fn check_may_vary(may_vary: &Cell<bool>, name: &str) -> JsResult<()> {
        if may_vary.get() {
            return Ok(());
        }
        Err(JsNativeError::typ()
            .with_message(format!(
                "`{name}` can be used only in a `compute` line, which keeps what it gives: \
                 read it as `lines.<id>.value`"
            ))
            .into())
    }

    /// Evaluates every language's text. Taking only the dialogue's [`Texts`], it cannot be
    /// given texts it has already evaluated.
    ///
    /// The text of one language is evaluated in it: `actors[i].name` is the name in that
    /// language. A text for every language is evaluated in the engine's.
    pub(crate) fn eval_texts(
        &mut self,
        texts: &Texts,
    ) -> Result<EvaluatedTexts<String>, ScriptError> {
        Ok(self.eval_each(texts, Self::eval_text)?)
    }

    /// Evaluates every language's text, which may have tags, as [`BoaCtx::eval_texts`] does.
    pub(crate) fn eval_markups(
        &mut self,
        texts: &Texts<Markup>,
    ) -> Result<EvaluatedTexts, ScriptError> {
        Ok(self.eval_each(texts, |ctx, markup| {
            let mut marked = MarkedText::default();
            ctx.eval_nodes(markup.nodes(), &mut marked)?;
            Ok(marked)
        })?)
    }

    /// Evaluates `nodes` in order, adding them to `marked`. What an expression gives is added as
    /// it is, so nothing in it is a tag.
    fn eval_nodes(&mut self, nodes: &[MarkupNode], marked: &mut MarkedText) -> JsResult<()> {
        for node in nodes {
            match node {
                MarkupNode::Text(text) => marked.push_str(&self.eval_text(text)?),
                MarkupNode::Pause(duration) => marked.push_pause(*duration),
                MarkupNode::Emphasis { kind, inner } => {
                    // By the name it is declared with, whatever the import is called.
                    let kind = kind.as_ref().map(|kind| kind.name.clone());
                    marked.push_span(SpanKind::Emphasis { kind }, |marked| {
                        self.eval_nodes(inner, marked)
                    })?;
                }
                MarkupNode::Ruby { reading, base } => {
                    let reading = reading.clone();
                    marked.push_span(SpanKind::Ruby { reading }, |marked| {
                        self.eval_nodes(base, marked)
                    })?;
                }
            }
        }
        Ok(())
    }

    fn eval_each<T, U>(
        &mut self,
        texts: &Texts<T>,
        eval: impl Fn(&mut Self, &T) -> JsResult<U>,
    ) -> JsResult<EvaluatedTexts<U>> {
        Ok(match texts {
            Texts::Universal(text) => EvaluatedTexts::Universal(eval(self, text)?),
            Texts::Multilingual(lang_texts) => {
                let evaluated = lang_texts.try_map(|language, text| {
                    *self.text_language.borrow_mut() = Some(language.clone());
                    eval(self, text)
                });
                *self.text_language.borrow_mut() = None;
                EvaluatedTexts::Multilingual(evaluated?)
            }
        })
    }

    pub(crate) fn eval_choice_texts(
        &mut self,
        texts: &ChoiceTexts,
    ) -> Result<EvaluatedChoiceTexts, ScriptError> {
        let evaluated = texts
            .iter()
            .map(|(key, texts)| Ok((key.clone(), self.eval_markups(texts)?)))
            .collect::<Result<Vec<_>, ScriptError>>()?;
        Ok(EvaluatedChoiceTexts::new(evaluated))
    }

    /// The value of `text`: a literal's as parsed, a template's by running it.
    fn eval_text(&mut self, text: &Text) -> JsResult<String> {
        match text {
            Text::Literal(literal) => Ok(literal.value().to_owned()),
            Text::Template(template) => self.run_template(template),
        }
    }

    /// Runs `template` as a template literal. The dialogue checked when it was loaded that
    /// the template is one template literal and nothing else.
    pub(crate) fn eval_template(&mut self, template: &TemplateText) -> Result<String, ScriptError> {
        Ok(self.run_template(template)?)
    }

    fn run_template(&mut self, template: &TemplateText) -> JsResult<String> {
        tracing::debug!("Evaluating template: {}", template);
        let result = self
            .context
            .eval(Source::from_bytes(template.source().as_bytes()))?;
        Ok(result
            .as_string()
            .expect("a template literal should evaluate to a string")
            .to_std_string_escaped())
    }

    /// Runs `source`, which may read anything, with `assert` and `assert_eq`.
    #[cfg(test)]
    pub(crate) fn eval_for_assert(&mut self, source: &str) {
        let assert_fn = r#"
            function assert(condition, message) {
                if (!condition) {
                    throw new Error(`assertion failed: ${condition}`);
                }
            }
            function assert_eq(lhs, rhs, message) {
                if (lhs !== rhs) {
                    const msg = [
                        `assertion \`left == right\` failed: ${message}`,
                        `  left: ${lhs}`,
                        ` right: ${rhs}`,
                    ].join('\n');
                    throw new Error(msg);
                }
            }
        "#;
        // In a function, as the frozen global object takes no more names.
        let source = format!("(() => {{ {assert_fn}\n{source}\n }})()");
        self.may_vary.set(true);
        let result = self.context.eval(Source::from_bytes(source.as_bytes()));
        self.may_vary.set(false);
        result
            .map_err(|e| {
                e.into_opaque(&mut self.context)
                    .and_then(|value| value.to_string(&mut self.context))
                    .unwrap()
                    .to_std_string_escaped()
            })
            .expect("Boa script should run without errors");
    }

    /// Defines the runtime globals of the current file. `actors` gives names in the engine's
    /// language, but in the text of another language, as [`BoaCtx::eval_texts`] evaluates, in
    /// that one.
    /// `realtime` reads the real time from `engine`'s wall clock. `Math.random` is replaced by one
    /// that gives the dialogue's own numbers.
    pub(crate) fn define_properties(
        &mut self,
        data: &Rc<RefCell<Data>>,
        engine: &Engine,
    ) -> Result<(), ScriptError> {
        let language = engine.config().language().clone();
        // Shared, so that `self.value === lines.a.value` where they are of the same line.
        let copies = JsObject::with_null_proto();
        let lines_getter = Self::lines_getter(data.clone(), false, copies.clone());
        // Only `self` has `entered_count`, so it reads lines built with it.
        let self_lines_getter = Self::lines_getter(data.clone(), true, copies);
        let self_getter = Self::line_getter(data.clone(), self_lines_getter, 0);
        let prev_getter = Self::line_getter(data.clone(), lines_getter.clone(), -1);
        let next_getter = Self::line_getter(data.clone(), lines_getter.clone(), 1);
        let actors_getter = Self::actors_getter(data.clone(), language, self.text_language.clone());
        let params_getter = Self::params_getter(data.clone());

        // The names come from `dialogue`, which keeps params from taking them.
        let [lines, self_, prev, next, actors, params, realtime] = dialogue::RUNTIME_GLOBALS;
        Self::define_property(&mut self.context, lines, lines_getter)?;
        Self::define_property(&mut self.context, self_, self_getter)?;
        Self::define_property(&mut self.context, prev, prev_getter)?;
        Self::define_property(&mut self.context, next, next_getter)?;
        Self::define_property(&mut self.context, actors, actors_getter)?;
        Self::define_property(&mut self.context, params, params_getter)?;
        self.define_realtime(realtime, engine.clone())?;
        self.define_random()?;

        Ok(())
    }

    /// Replaces `Math.random` with one that gives the numbers of the dialogue's seed, and only to
    /// an expression that keeps them.
    fn define_random(&mut self) -> JsResult<()> {
        let (random, may_vary) = (self.random.clone(), self.may_vary.clone());
        // SAFETY: the closure holds no GC-managed value.
        let function = unsafe {
            NativeFunction::from_closure(move |_, _, _| {
                Self::check_may_vary(&may_vary, "Math.random")?;
                Ok(random.next_f64().into())
            })
        };
        let function = FunctionObjectBuilder::new(self.context.realm(), function)
            .name(js_string!("random"))
            .length(0)
            .build();
        let math = self
            .context
            .global_object()
            .get(js_string!("Math"), &mut self.context)?
            .to_object(&mut self.context)?;
        math.set(js_string!("random"), function, true, &mut self.context)?;
        Ok(())
    }

    /// `realtime`: a frozen object whose `now()` gives the real time, as the host's
    /// [`WallClock`](crate::WallClock) tells it, as a `Temporal.Instant` (in milliseconds, as
    /// `Temporal.Now.instant()`). Unlike the dialogue's time, it moves while a script runs.
    fn define_realtime(&mut self, name: &str, engine: Engine) -> JsResult<()> {
        let may_vary = self.may_vary.clone();
        // SAFETY: the closure holds no GC-managed value, only the engine and the flag.
        let now = unsafe {
            NativeFunction::from_closure(
                move |_this: &JsValue,
                      _args: &[JsValue],
                      context: &mut Context|
                      -> JsResult<JsValue> {
                    Self::check_may_vary(&may_vary, "realtime")?;
                    let now = crate::clock::epoch_millis(engine.wall_clock().now());
                    Self::create_instant(now, context)
                },
            )
        };
        let realtime = ObjectInitializer::new(&mut self.context)
            .function(now, js_string!("now"), 0)
            .build();
        realtime.set_integrity_level(IntegrityLevel::Frozen, &mut self.context)?;
        self.context.global_object().define_property_or_throw(
            js_string!(name),
            PropertyDescriptor::builder()
                .value(realtime)
                .writable(false)
                .enumerable(true)
                .configurable(false)
                .build(),
            &mut self.context,
        )?;
        Ok(())
    }

    /// `params`: the value each param of the running node got from its `call`, as a frozen
    /// object with no prototype, so `params.<name>` reads only a param. `main` has none.
    fn params_getter(data: Rc<RefCell<Data>>) -> NativeFunction {
        unsafe {
            NativeFunction::from_closure(
                move |_this: &JsValue,
                      _args: &[JsValue],
                      context: &mut Context|
                      -> JsResult<JsValue> {
                    let data = data.borrow();
                    Ok(Self::params_object(data.call_stack.current_params(), context)?.into())
                },
            )
        }
    }

    /// The values of a call's params as a frozen object with no prototype, in the order the
    /// node declares them: `params`, and a `call` line's `args`.
    fn params_object(
        params: &[(ParamName, ArgValue)],
        context: &mut Context,
    ) -> JsResult<JsObject> {
        let object = JsObject::with_null_proto();
        for (name, value) in params {
            let value = arg_value::to_js(value, context)?;
            object.set(js_string!(name.as_str()), value, true, context)?;
        }
        object.set_integrity_level(IntegrityLevel::Frozen, context)?;
        Ok(object)
    }

    /// `actors`: the actors the host gave, by actor ID, each a frozen `{id, name, data}`.
    /// `name` is in the language of the text being evaluated, or the engine's outside a text
    /// of one language; `data` is the host's own data, and absent if it gave none.
    fn actors_getter(
        data: Rc<RefCell<Data>>,
        language: LanguageTag,
        text_language: Rc<RefCell<Option<LanguageTag>>>,
    ) -> NativeFunction {
        unsafe {
            NativeFunction::from_closure(
                move |_this: &JsValue,
                      _args: &[JsValue],
                      context: &mut Context|
                      -> JsResult<JsValue> {
                    let data = data.borrow();
                    let text_language = text_language.borrow();
                    let language = text_language.as_ref().unwrap_or(&language);
                    let actors = JsArray::new(context)?;
                    for actor in data.dialogue_ctx.actors().iter() {
                        let object = JsObject::with_object_proto(context.intrinsics());
                        object.set(js_string!("id"), actor.id().get(), true, context)?;
                        object.set(
                            js_string!("name"),
                            js_string!(actor.name(language)),
                            true,
                            context,
                        )?;
                        if let Some(value) = actor.data() {
                            let value = JsValue::from_json(value, context)?;
                            if let Some(value) = value.as_object() {
                                value.set_integrity_level(IntegrityLevel::Frozen, context)?;
                            }
                            object.set(js_string!("data"), value, true, context)?;
                        }
                        object.set_integrity_level(IntegrityLevel::Frozen, context)?;
                        actors.push(object, context)?;
                    }
                    actors.set_integrity_level(IntegrityLevel::Frozen, context)?;
                    Ok(actors.into())
                },
            )
        }
    }

    fn define_property(
        context: &mut Context,
        name: &str,
        getter: NativeFunction,
    ) -> JsResult<bool> {
        context.global_object().define_property_or_throw(
            js_string!(name),
            PropertyDescriptor::builder()
                .get(getter.to_js_function(context.realm()))
                .enumerable(true)
                .configurable(false)
                .build(),
            context,
        )
    }

    fn line_getter(
        data: Rc<RefCell<Data>>,
        lines_getter: NativeFunction,
        offset: isize,
    ) -> NativeFunction {
        // SAFETY: `Data` holds no GC-managed value, and `lines_getter` is a traced capture: it leads
        // to the engine's objects, which untraced would never be freed.
        unsafe {
            NativeFunction::from_closure_with_captures(
                move |_this: &JsValue,
                      _args: &[JsValue],
                      lines_getter: &NativeFunction,
                      context: &mut Context|
                      -> JsResult<JsValue> {
                    let property_name = match offset {
                        -1 => "prev",
                        0 => "self",
                        1 => "next",
                        _ => unreachable!(),
                    };
                    tracing::debug!("Accessing {property_name} property from BoaCtx");
                    let lines = lines_getter.call(&JsValue::undefined(), &[], context)?;
                    // Before the first line, `next` is line 0 and `self`/`prev` do not exist.
                    let line_position = data.borrow().call_stack.current_line_position();
                    let idx = match line_position.index() {
                        Some(index) => index as isize,
                        None => -1,
                    };
                    lines
                        .as_object()
                        .unwrap()
                        .get(idx + offset, context)
                        .or(Ok(JsValue::undefined()))
                },
                lines_getter,
            )
        }
    }

    /// A getter for `self.<name>` that throws: read in the line's `if`, the count would
    /// include a visit that may not happen.
    fn not_in_if_getter(name: &'static str) -> NativeFunction {
        let visited_name = name.replace("entered", "visited");
        Self::throwing_getter(format!(
            "self.{name} is not available in if, \
             since the line has not been entered yet: use self.{visited_name}"
        ))
    }

    /// A getter that throws a `TypeError` with `message`.
    fn throwing_getter(message: String) -> NativeFunction {
        // SAFETY: the closure holds no GC-managed value, only the message.
        unsafe {
            NativeFunction::from_closure(move |_, _, _| {
                Err(JsNativeError::typ().with_message(message.clone()).into())
            })
        }
    }

    /// Sets what an `emit` or an `await` line tells of `visit`, its latest: `None` before the
    /// first.
    fn set_event_properties(
        line_obj: &JsObject,
        visit: Option<&EventVisit>,
        clock: &Clock,
        context: &mut Context,
    ) -> JsResult<()> {
        let completed = visit.and_then(EventVisit::completed);
        line_obj.set(js_string!("completed"), completed.is_some(), true, context)?;
        let Some(visit) = visit else {
            return Ok(());
        };

        let args = Self::params_object(visit.args(), context)?;
        line_obj.set(js_string!("args"), args, true, context)?;

        let Some(completed) = completed else {
            // `undefined` could go unnoticed: say that there is no result yet instead.
            let message = format!(
                "result of event '{}' is not available before the event is completed: \
                 send it with `await`, or check `completed` first",
                visit.event()
            );
            line_obj.define_property_or_throw(
                js_string!("result"),
                PropertyDescriptor::builder()
                    .get(Self::throwing_getter(message).to_js_function(context.realm()))
                    .enumerable(true)
                    .configurable(false)
                    .build(),
                context,
            )?;
            return Ok(());
        };

        let completed_at =
            Self::create_instant(clock.epoch_millis(completed.completed_at), context)?;
        line_obj.set(js_string!("completed_at"), completed_at, true, context)?;
        if let Some(result) = &completed.result {
            let result = arg_value::to_js(result, context)?;
            line_obj.set(js_string!("result"), result, true, context)?;
        }
        Ok(())
    }

    /// With `with_entered_count`, the current line gets `entered_count` and
    /// `entered_count_in_call`, for `self`. `copies` caches the JS copies of the values that
    /// lines keep.
    fn lines_getter(
        data: Rc<RefCell<Data>>,
        with_entered_count: bool,
        copies: JsObject,
    ) -> NativeFunction {
        // SAFETY: `Data` holds no GC-managed value, and `copies` is a traced capture.
        unsafe {
            NativeFunction::from_closure_with_captures(
                move |_this: &JsValue,
                      _args: &[JsValue],
                      copies: &JsObject,
                      context: &mut Context|
                      -> JsResult<JsValue> {
                    tracing::debug!("Accessing 'lines' property from BoaCtx");
                    let data = data.borrow();
                    let node_visits = data.node_visits_or_panic();
                    // Each line shows what this call of the node did there, and not what earlier
                    // or nested ones did: only the counts tell of those.
                    let frame = data.call_stack.current_frame_id();
                    let node = data.call_stack.current_node();
                    let current_index = data.call_stack.current_line_position().index();
                    let lines_obj = JsObject::with_object_proto(context.intrinsics());

                    for (index, (line_id, line_visits)) in node_visits.iter().enumerate() {
                        let line_obj = JsObject::with_object_proto(context.intrinsics());

                        let key = js_string!("id");
                        let value = match line_id {
                            Some(line_id) => JsValue::from(js_string!(line_id.as_str())),
                            None => JsValue::null(),
                        };
                        line_obj.set(key, value, true, context)?;

                        let key = js_string!("visited");
                        let value = line_visits.is_visited();
                        line_obj.set(key, value, true, context)?;

                        let key = js_string!("visited_count");
                        let value = line_visits.visited_count();
                        line_obj.set(key, value, true, context)?;

                        // The same, counting only this call's own visits.
                        let visited_count_in_call = line_visits.visited_count_in(frame);

                        let key = js_string!("visited_in_call");
                        line_obj.set(key, visited_count_in_call > 0, true, context)?;

                        let key = js_string!("visited_count_in_call");
                        line_obj.set(key, visited_count_in_call, true, context)?;

                        if with_entered_count && current_index == Some(index) {
                            let entered_counts = [
                                ("entered_count", line_visits.visited_count()),
                                ("entered_count_in_call", visited_count_in_call),
                            ];
                            for (name, visited_count) in entered_counts {
                                let key = js_string!(name);
                                let entered_count = match data.evaluating {
                                    Evaluating::If => {
                                        // The `if` decides whether the line is entered at all, so
                                        // nothing has been entered yet: reading the count is an
                                        // error.
                                        line_obj.define_property_or_throw(
                                            key,
                                            PropertyDescriptor::builder()
                                                .get(
                                                    Self::not_in_if_getter(name)
                                                        .to_js_function(context.realm()),
                                                )
                                                .enumerable(true)
                                                .configurable(false)
                                                .build(),
                                            context,
                                        )?;
                                        continue;
                                    }
                                    // The visit is recorded once the line is evaluated, so the
                                    // line being entered counts that visit itself.
                                    Evaluating::Line => visited_count + 1,
                                    // The visit is among the recorded ones.
                                    Evaluating::Answered => visited_count,
                                };
                                line_obj.set(key, entered_count, true, context)?;
                            }
                        }

                        // A line has the same object for what it kept until another visit's
                        // is read.
                        let kept_to_js = |visit: usize, kept: &KeptValue, context: &mut _| {
                            let name = format!("{node}/{index}");
                            copy_cache::get_or_make(
                                copies,
                                &name,
                                visit as u64,
                                context,
                                |context| kept::to_js(kept, context),
                            )
                        };

                        use super::visit_log::LineVisits;

                        match line_visits {
                            LineVisits::Message(_) | LineVisits::Set(_) => {}
                            LineVisits::Confirm(state) => {
                                if let Some(approved) = state.confirmed(frame) {
                                    let key = js_string!("approved");
                                    line_obj.set(key, approved, true, context)?;
                                    let key = js_string!("rejected");
                                    line_obj.set(key, !approved, true, context)?;
                                }
                            }
                            LineVisits::Choice(state) => {
                                if let Some(selected) = state.selected(frame) {
                                    let key = js_string!("selected");
                                    let value = js_string!(selected.choice_key.as_str());
                                    line_obj.set(key, value, true, context)?;

                                    let key = js_string!("selected_at");
                                    let value = Self::create_instant(
                                        data.clock.epoch_millis(selected.selected_at),
                                        context,
                                    )?;

                                    line_obj.set(key, value, true, context)?;
                                }
                            }
                            // Only once committed: the keys selected while waiting are not the
                            // line's answer yet.
                            LineVisits::Selection(state) => {
                                if let Some(committed) = state.committed(frame) {
                                    let keys = committed
                                        .keys()
                                        .map(|key| JsValue::from(js_string!(key.as_str())));
                                    let value = JsArray::from_iter(keys, context);
                                    line_obj.set(js_string!("selected"), value, true, context)?;

                                    // Only the selected items, in the order of the items.
                                    let quantities =
                                        JsObject::with_object_proto(context.intrinsics());
                                    for (key, quantity) in &committed.items {
                                        // A quantity is within ±2^53 - 1, so this is exact.
                                        let value = JsValue::from(*quantity as f64);
                                        // Defined, not set: a key may be the name of a
                                        // property all objects have (`constructor`), which is
                                        // frozen.
                                        quantities.create_data_property_or_throw(
                                            js_string!(key.as_str()),
                                            value,
                                            context,
                                        )?;
                                    }
                                    let key = js_string!("quantities");
                                    line_obj.set(key, quantities, true, context)?;

                                    let key = js_string!("selected_at");
                                    let value = Self::create_instant(
                                        data.clock.epoch_millis(committed.committed_at),
                                        context,
                                    )?;
                                    line_obj.set(key, value, true, context)?;
                                }
                            }
                            LineVisits::Input(state) => {
                                if let Some(answer) = state.answer(frame) {
                                    let value = js_string!(answer);
                                    line_obj.set(js_string!("value"), value, true, context)?;
                                }
                            }
                            LineVisits::Compute(state) => {
                                if let Some((visit, value)) = state.value(frame) {
                                    let key = js_string!("value");
                                    let value = kept_to_js(visit, value, context)?;
                                    line_obj.set(key, value, true, context)?;
                                }
                            }
                            LineVisits::Goto(state) => {
                                // As written in a dialogue file: a number for an index, a
                                // string for an id, so `lines[target]` is the line jumped to.
                                if let Some(target) = state.target(frame) {
                                    let key = js_string!("target");
                                    let value = match target {
                                        GotoTarget::Index(index) => JsValue::from(*index),
                                        GotoTarget::Id(id) => {
                                            JsValue::from(js_string!(id.to_string()))
                                        }
                                    };
                                    line_obj.set(key, value, true, context)?;
                                }
                            }
                            LineVisits::Call(state) => {
                                if let Some(target) = state.target(frame) {
                                    let key = js_string!("target");
                                    let value = js_string!(target.to_string());
                                    line_obj.set(key, value, true, context)?;
                                }

                                if let Some(args) = state.args(frame) {
                                    let key = js_string!("args");
                                    let value = Self::params_object(args, context)?;
                                    line_obj.set(key, value, true, context)?;
                                }

                                if let Some((visit, returned)) = state.returned(frame) {
                                    let key = js_string!("returned");
                                    let value = kept_to_js(visit, &returned.value, context)?;
                                    line_obj.set(key, value, true, context)?;

                                    let key = js_string!("returned_at");
                                    let value = Self::create_instant(
                                        data.clock.epoch_millis(returned.returned_at),
                                        context,
                                    )?;
                                    line_obj.set(key, value, true, context)?;
                                }
                            }
                            LineVisits::Event(state) => Self::set_event_properties(
                                &line_obj,
                                state.latest(frame),
                                &data.clock,
                                context,
                            )?,
                            LineVisits::Wait(_state) => {}
                            LineVisits::Return(_state) => {}
                            LineVisits::Exit => {}
                        }

                        line_obj.set_integrity_level(IntegrityLevel::Frozen, context)?;

                        lines_obj.set(index, line_obj, true, context)?;
                        let Some(line_id) = line_id else {
                            continue;
                        };
                        lines_obj.define_property_or_throw(
                            js_string!(line_id.as_str()),
                            PropertyDescriptor::builder()
                                .get(
                                    NativeFunction::from_copy_closure(move |this, _, ctx| {
                                        this.as_object().unwrap().get(index, ctx)
                                    })
                                    .to_js_function(context.realm()),
                                )
                                .enumerable(true)
                                .configurable(false)
                                .build(),
                            context,
                        )?;
                    }

                    lines_obj.set_integrity_level(IntegrityLevel::Frozen, context)?;
                    Ok(lines_obj.into())
                },
                copies,
            )
        }
    }

    /// A JS `Temporal.Instant` of `epoch_millis`, the milliseconds since the Unix epoch: the
    /// same precision as `Temporal.Now.instant()`, so an instant taken now equals it.
    fn create_instant(epoch_millis: i64, context: &mut Context) -> JsResult<JsValue> {
        let instant = context
            .global_object()
            .get(js_string!("Temporal"), context)?
            .to_object(context)?
            .get(js_string!("Instant"), context)?
            .to_object(context)?;
        let from_epoch_millis = instant
            .get(js_string!("fromEpochMilliseconds"), context)?
            .as_callable()
            .expect("Temporal.Instant.fromEpochMilliseconds is a function");
        from_epoch_millis.call(
            &instant.into(),
            &[JsValue::from(epoch_millis as f64)],
            context,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boa_engine::property::PropertyKey;

    /// `dialogue` keeps args from taking a global the engine defines; its list must cover
    /// every property of Boa's global object.
    #[test]
    fn no_arg_can_take_a_builtin_global() {
        let mut context = Context::default();
        let keys = context
            .global_object()
            .own_property_keys(&mut context)
            .unwrap();
        let names: Vec<String> = keys
            .iter()
            .filter_map(|key| match key {
                PropertyKey::String(name) => Some(name.to_std_string_escaped()),
                _ => None,
            })
            .collect();
        assert!(names.iter().any(|name| name == "Date"), "{names:?}");
        let accepted: Vec<&String> = names
            .iter()
            .filter(|name| name.parse::<dialogue::ParamName>().is_ok())
            .collect();
        assert!(
            accepted.is_empty(),
            "add these to dialogue::JS_BUILTIN_GLOBALS: {accepted:?}"
        );
    }

    #[test]
    fn runtime_globals_are_defined() {
        let mut boa_ctx = BoaCtx::new(Clock::default(), None);
        boa_ctx
            .define_properties(&Rc::new(RefCell::new(Data::default())), &Engine::default())
            .unwrap();
        for name in dialogue::RUNTIME_GLOBALS {
            let defined = boa_ctx
                .context
                .global_object()
                .has_own_property(js_string!(name), &mut boa_ctx.context)
                .unwrap();
            assert!(defined, "{name}");
        }
    }
}

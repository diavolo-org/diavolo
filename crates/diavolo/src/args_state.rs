//! Runtime state of dialogue args, shared between Rust and the Boa context.
//!
//! Values live in [`Data`] (as [`ArgValue`]) rather than inside JS closures, so the host can
//! read them and detect changes made by `mut` args' setters.
//!
//! Change detection is pull-based: JS only runs synchronously inside `Runner` calls, so the
//! setter just records the change, and the host collects it afterwards with
//! [`ArgsState::take_changes`] (exposed through `Runner::take_outputs`).

use super::arg_proxy::arg_proxy;
use super::arg_value::{ArgValue, PathError, Step, path_string, type_at};
use super::data::Data;
use dialogue::{ParamType, ParamVar, TypeScope};

use boa_engine::property::PropertyDescriptor;
use boa_engine::{Context, JsNativeError, JsObject, JsResult, JsValue, NativeFunction, js_string};
use indexmap::IndexMap;

use std::cell::RefCell;
use std::rc::Rc;

/// A change of a single `mut` arg, coalesced since the last
/// [`Output::ArgsChanged`](crate::Output::ArgsChanged).
#[derive(Debug, Clone, PartialEq)]
pub struct ArgChange {
    pub key: String,
    /// The value at the previous `take_changes` (or at load time).
    pub old: ArgValue,
    /// The current value.
    pub new: ArgValue,
}

/// Why one arg given by the host, or assigned from JS, was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgError {
    /// The dialogue declares no arg of this name.
    #[error("arg '{0}' is not defined")]
    Undefined(String),
    /// The host gave no value to this declared arg when starting the dialogue.
    #[error("arg '{0}' is not given")]
    Missing(String),
    /// The value is not of the arg's declared type: `error` says where in it, and how.
    #[error("arg '{key}' {error}")]
    TypeMismatch { key: String, error: PathError },
}

/// Why args given by the host were rejected.
#[derive(Debug, thiserror::Error)]
pub enum ArgsError {
    #[error("args are not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("args must be a JSON object")]
    NotObject,
    /// Every arg that was rejected: undefined args first, in name order, then the declared
    /// args in declaration order.
    #[error("{}", join_errors(.0))]
    Invalid(Vec<ArgError>),
}

fn join_errors(errors: &[ArgError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone)]
struct ArgSlot {
    var: ParamVar,
    /// Always the variant of `var`'s type, down to the values of a list, a map or a record, so
    /// that equal values compare equal however they were given (`1` or `1.0`, from the host or
    /// from JS).
    value: ArgValue,
    /// Counts the changes of `value`, so that JS gets the same object for a list, a map or a
    /// record until it changes (see [`ArgsState::register_accessor`]).
    revision: u64,
}

#[derive(Debug, Default)]
pub(crate) struct ArgsState {
    slots: IndexMap<String, ArgSlot>,
    /// What the args' types name.
    types: TypeScope,
    /// Keys changed since the last `take_changes`, with their value before the first change.
    /// Insertion order is the order in which keys were first changed.
    pending: IndexMap<String, ArgValue>,
}

impl ArgsState {
    /// Builds the args' initial state from the values the host gives when a dialogue starts.
    ///
    /// `values` must be a JSON object giving a value of the declared type to every arg of
    /// `declared`, and nothing else. Every rejected arg is reported, not only the first.
    pub(crate) fn from_host(
        declared: &dialogue::Params,
        types: TypeScope,
        values: &serde_json::Value,
    ) -> Result<Self, ArgsError> {
        let map = values.as_object().ok_or(ArgsError::NotObject)?;

        let mut errors = undefined_args(map, |key| declared.contains_key(key));
        let mut slots = IndexMap::with_capacity(declared.len());
        for (name, var) in declared.iter() {
            let key = name.as_str();
            let Some(value) = map.get(key) else {
                errors.push(ArgError::Missing(key.to_owned()));
                continue;
            };
            match json_to_arg(key, var.param_type(), &types, value) {
                Ok(value) => {
                    let var = var.clone();
                    let slot = ArgSlot {
                        var,
                        value,
                        revision: 0,
                    };
                    slots.insert(key.to_owned(), slot);
                }
                Err(error) => errors.push(error),
            }
        }

        if errors.is_empty() {
            Ok(Self {
                slots,
                types,
                pending: IndexMap::new(),
            })
        } else {
            Err(ArgsError::Invalid(errors))
        }
    }

    /// Current value of an arg.
    pub(crate) fn get(&self, key: &str) -> Option<&ArgValue> {
        self.slots.get(key).map(|slot| &slot.value)
    }

    /// All args and their current values, in declaration order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &ArgValue)> {
        self.slots.iter().map(|(k, slot)| (k.as_str(), &slot.value))
    }

    /// Current values as a JSON object, in the form the host gives args.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        self.iter()
            .map(|(k, v)| (k.to_owned(), v.to_json()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// Whether there are changes not yet taken.
    #[cfg(test)]
    pub(crate) fn has_changes(&self) -> bool {
        self.pending
            .iter()
            .any(|(key, old)| self.get(key).is_some_and(|new| new != old))
    }

    /// Returns the changes since the last call and clears them.
    ///
    /// Several assignments to the same key are coalesced into one change, and a key that was
    /// set back to its previous value is not reported.
    pub(crate) fn take_changes(&mut self) -> Vec<ArgChange> {
        std::mem::take(&mut self.pending)
            .into_iter()
            .filter_map(|(key, old)| {
                let new = self.get(&key)?.clone();
                (new != old).then_some(ArgChange { key, old, new })
            })
            .collect()
    }

    /// Sets args to values given by the host (a JSON object of some of the args).
    ///
    /// Any arg can be set, `mut` or not: `mut` only says whether the dialogue may change it.
    /// The values are type-checked like assignments from JS, and either all of them or none
    /// is set. They are not reported by [`ArgsState::take_changes`], since the host made them.
    /// Every rejected arg is reported, not only the first.
    pub(crate) fn set_from_host(&mut self, values: &serde_json::Value) -> Result<(), ArgsError> {
        let map = values.as_object().ok_or(ArgsError::NotObject)?;

        let mut errors = undefined_args(map, |key| self.slots.contains_key(key));
        let mut validated = Vec::with_capacity(map.len());
        for (key, slot) in &self.slots {
            let Some(value) = map.get(key) else {
                continue;
            };
            match json_to_arg(key, slot.var.param_type(), &self.types, value) {
                Ok(value) => validated.push((key.clone(), value)),
                Err(error) => errors.push(error),
            }
        }
        if !errors.is_empty() {
            return Err(ArgsError::Invalid(errors));
        }

        for (key, value) in validated {
            // The host's value overrides any change the dialogue has not reported yet.
            self.pending.shift_remove(&key);
            let slot = self.slots.get_mut(&key).expect("checked above");
            if slot.value != value {
                slot.value = value;
                slot.revision += 1;
            }
        }
        Ok(())
    }

    /// The value at `path` in the arg `key`, if it has one there.
    pub(crate) fn value_at(&self, key: &str, path: &[Step]) -> Option<&ArgValue> {
        self.get(key)?.at(path)
    }

    /// Sets the value of `name` in the map or record at `path` in the `mut` arg `key` to `new`,
    /// or removes it for `None`, and records the change of the arg. `new` is already checked
    /// against its type, and only an optional field of a record is removed.
    ///
    /// Fails if the arg has no map or record at `path` any more (it was assigned another value
    /// since the path was read).
    pub(crate) fn set_in(
        &mut self,
        key: &str,
        path: &[Step],
        name: &str,
        new: Option<ArgValue>,
    ) -> Result<(), String> {
        let slot = self.slots.get_mut(key).expect("only args are changed");
        let record = match type_at(slot.var.param_type(), path, &self.types) {
            Some((ParamType::Record(name), scope)) => scope.record(name).map(|(record, _)| record),
            _ => None,
        };
        let gone = || format!("arg '{key}' has no value at {} any more", path_string(path));
        let Some(ArgValue::Object(values)) = slot.value.at(path) else {
            return Err(gone());
        };
        if values.get(name) == new.as_ref() {
            return Ok(());
        }
        // The value before the first change since the last `take_changes`.
        let old = (!self.pending.contains_key(key)).then(|| slot.value.clone());
        let Some(ArgValue::Object(values)) = slot.value.at_mut(path) else {
            return Err(gone());
        };
        match new {
            Some(new) => {
                values.insert(name.to_owned(), new);
                // A record's fields stay in the order its type declares them.
                if let Some(record) = record {
                    values.sort_by_cached_key(|field, _| record.index_of(field));
                }
            }
            None => {
                values.shift_remove(name);
            }
        }
        slot.revision += 1;
        if let Some(old) = old {
            self.pending.insert(key.to_owned(), old);
        }
        Ok(())
    }

    /// Assigns a value from JS, already checked against the arg's declared type by
    /// [`js_to_arg`].
    fn set_from_js(&mut self, key: &str, new: ArgValue) {
        let slot = self.slots.get_mut(key).expect("only args get a setter");
        debug_assert!(slot.var.is_mutable(), "only mutable args get a setter");
        if new != slot.value {
            let old = std::mem::replace(&mut slot.value, new);
            slot.revision += 1;
            self.pending.entry(key.to_owned()).or_insert(old);
        }
    }

    /// Defines every arg as a global accessor property of `context` whose getter reads the
    /// value from `data`, so values set by the host are seen by JS. Mutable args also get a
    /// setter going through `data`; assigning to an immutable arg is ignored (or throws in
    /// strict mode), as for a read-only property.
    ///
    /// The accessors lock `data`, so JS must never be evaluated while `data` is locked (the
    /// `lines`/`self`/`prev`/`next` getters rely on the same rule).
    pub(crate) fn register_in_boa_context(
        &self,
        context: &mut Context,
        data: &Rc<RefCell<Data>>,
    ) -> JsResult<()> {
        for (key, slot) in &self.slots {
            Self::register_accessor(context, data.clone(), key, &slot.var, self.types.clone())?;
        }
        Ok(())
    }

    /// Defines the accessor of the arg `key`, declared as `var`.
    ///
    /// A list, a map or a record is given to JS as a frozen copy (see [`ArgValue::to_js`]), so
    /// the dialogue changes a `mut` one only by assigning a whole new value, which the setter
    /// checks down to its values. The copy is kept until the value changes, so that reading the
    /// arg twice gives the same object.
    fn register_accessor(
        context: &mut Context,
        data: Rc<RefCell<Data>>,
        key: &str,
        var: &ParamVar,
        types: TypeScope,
    ) -> JsResult<()> {
        let data_for_getter = data.clone();
        let key_for_getter = key.to_owned();
        // A `mut` list, map or record is a proxy of the arg, which can be written into (see
        // `arg_proxy`); any other value is copied.
        let getter = if var.is_mutable() && !var.param_type().is_scalar() {
            let proxies = JsObject::with_null_proto();
            let proxy = arg_proxy(
                data.clone(),
                key,
                var.param_type(),
                types.clone(),
                &proxies,
                context,
            )?;
            // SAFETY: the closure captures nothing; the proxy is a traced capture.
            unsafe {
                NativeFunction::from_closure_with_captures(
                    |_this, _args, proxy: &JsObject, _context| Ok(proxy.clone().into()),
                    proxy,
                )
            }
        } else {
            Self::copying_getter(data_for_getter, key_for_getter)
        };

        let mut descriptor = PropertyDescriptor::builder()
            .get(getter.to_js_function(context.realm()))
            .enumerable(true)
            .configurable(false);

        // Without a setter, an assignment is ignored in sloppy mode and throws in strict mode.
        if var.is_mutable() {
            let key_for_setter = key.to_owned();
            let param_type = var.param_type().clone();
            // SAFETY: same as the getter, with the arg's type and the dialogue's types.
            let setter = unsafe {
                NativeFunction::from_closure(move |_this, args, context| {
                    let value = args.first().cloned().unwrap_or_default();
                    // Checked before `data` is locked: reading an object may run its getters,
                    // which may read args.
                    let new = js_to_arg(&key_for_setter, &param_type, &types, &value, context)?
                        .map_err(|error| JsNativeError::typ().with_message(error.to_string()))?;
                    tracing::debug!("Arg '{key_for_setter}' set to {new}");
                    data.borrow_mut().args.set_from_js(&key_for_setter, new);
                    Ok(JsValue::undefined())
                })
            };
            descriptor = descriptor.set(setter.to_js_function(context.realm()));
        }
        let descriptor = descriptor.build();

        context
            .global_object()
            .define_property_or_throw(js_string!(key), descriptor, context)?;
        Ok(())
    }

    /// The getter of an arg given to JS as a copy: a scalar, or a list, a map or a record that
    /// is not `mut`, frozen (see [`ArgValue::to_js`]). The copy is kept until the value changes,
    /// so that reading the arg twice gives the same object.
    fn copying_getter(
        data_for_getter: Rc<RefCell<Data>>,
        key_for_getter: String,
    ) -> NativeFunction {
        // The copy given to JS last, and the revision of the value it copies.
        let cache = JsObject::with_null_proto();
        // SAFETY: the closure captures only `Rc<RefCell<Data>>` and `String`. Arg values are
        // stored as `ArgValue`, so no GC-managed value is captured; the cached copy is a
        // traced capture.
        unsafe {
            NativeFunction::from_closure_with_captures(
                move |_this, _args, cache: &JsObject, context| {
                    let (value, revision) = {
                        let data = data_for_getter.borrow();
                        let Some(slot) = data.args.slots.get(&key_for_getter) else {
                            return Ok(JsValue::undefined());
                        };
                        if !slot.value.is_compound() {
                            let value = slot.value.clone();
                            drop(data);
                            return value.to_js(context);
                        }
                        let revision = slot.revision as f64;
                        if cache.get(js_string!("revision"), context)?.as_number() == Some(revision)
                        {
                            return cache.get(js_string!("value"), context);
                        }
                        (slot.value.clone(), revision)
                    };
                    let value = value.to_js(context)?;
                    cache.set(js_string!("revision"), revision, true, context)?;
                    cache.set(js_string!("value"), value.clone(), true, context)?;
                    Ok(value)
                },
                cache,
            )
        }
    }
}

/// The keys of `map` that are not args, as errors in name order.
///
/// Sorted so that the order does not depend on whether `serde_json`'s `preserve_order`
/// feature is enabled somewhere in the build.
fn undefined_args(
    map: &serde_json::Map<String, serde_json::Value>,
    is_defined: impl Fn(&str) -> bool,
) -> Vec<ArgError> {
    let mut keys: Vec<&String> = map.keys().filter(|key| !is_defined(key)).collect();
    keys.sort();
    keys.into_iter()
        .map(|key| ArgError::Undefined(key.clone()))
        .collect()
}

/// Checks a JSON value from the host against the type `ty` of the arg `key`.
fn json_to_arg(
    key: &str,
    ty: &ParamType,
    types: &TypeScope,
    value: &serde_json::Value,
) -> Result<ArgValue, ArgError> {
    ArgValue::from_json(value, ty, types).map_err(|error| ArgError::TypeMismatch {
        key: key.to_owned(),
        error,
    })
}

/// Checks a JS value against the type `ty` of the arg (or call arg) `key`. Reading an
/// object's properties may run JS, so it may throw.
pub(crate) fn js_to_arg(
    key: &str,
    ty: &ParamType,
    types: &TypeScope,
    value: &JsValue,
    context: &mut Context,
) -> JsResult<Result<ArgValue, ArgError>> {
    Ok(
        ArgValue::from_js(value, ty, types, context)?.map_err(|error| ArgError::TypeMismatch {
            key: key.to_owned(),
            error,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arg_value::ValueError;
    use serde_json::json;

    fn declared(raw_args: &str) -> dialogue::Params {
        let dialogue: dialogue::Dialogue =
            format!("{raw_args}nodes:\n  main: []\n").parse().unwrap();
        dialogue.into_parts().params
    }

    /// Args `count: mut integer`, `ratio: mut number` and `name: string`.
    fn state() -> ArgsState {
        let declared =
            declared("params:\n  count: mut integer\n  ratio: mut number\n  name: string\n");
        ArgsState::from_host(
            &declared,
            TypeScope::default(),
            &json!({"count": 1, "ratio": 1.0, "name": "a"}),
        )
        .unwrap()
    }

    fn mismatch(key: &str, expected: &str, got: &str) -> ArgError {
        ArgError::TypeMismatch {
            key: key.into(),
            error: PathError {
                path: String::new(),
                error: ValueError::Type {
                    expected: expected.into(),
                    got: got.into(),
                },
            },
        }
    }

    /// Assigns `value` to the arg `key` as its setter in JS does.
    fn assign(state: &mut ArgsState, key: &str, value: JsValue) -> Result<(), String> {
        let slot = state.slots.get(key).ok_or("undefined")?;
        if !slot.var.is_mutable() {
            return Err("not mutable".into());
        }
        let ty = slot.var.param_type().clone();
        let mut context = Context::default();
        let new = js_to_arg(key, &ty, &state.types, &value, &mut context)
            .unwrap()
            .map_err(|error| error.to_string())?;
        state.set_from_js(key, new);
        Ok(())
    }

    /// The errors of an [`ArgsError::Invalid`].
    fn invalid(error: ArgsError) -> Vec<ArgError> {
        match error {
            ArgsError::Invalid(errors) => errors,
            error => panic!("expected ArgsError::Invalid, got {error:?}"),
        }
    }

    #[test]
    fn initial_args_are_read_in_declaration_order() {
        let declared = declared("params:\n  gold: mut integer\n  name: string\n");
        let state = ArgsState::from_host(
            &declared,
            TypeScope::default(),
            &json!({"name": "a", "gold": 5.0}),
        )
        .unwrap();
        let values: Vec<_> = state.iter().collect();
        assert_eq!(
            values,
            [
                ("gold", &ArgValue::Integer(5)),
                ("name", &ArgValue::from("a"))
            ]
        );
    }

    #[test]
    fn initial_args_not_matching_the_declaration_are_all_reported() {
        let declared = declared("params:\n  gold: mut integer\n  name: string\n  hp: integer\n");
        let error = ArgsState::from_host(
            &declared,
            TypeScope::default(),
            &json!({"zz": 1, "gold": 1.5, "aa": 2, "name": null}),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "arg 'aa' is not defined; arg 'zz' is not defined; \
             arg 'gold' expects a safe integer, got 1.5; \
             arg 'name' expects a string, got null; arg 'hp' is not given"
        );
        assert_eq!(
            invalid(error),
            [
                ArgError::Undefined("aa".into()),
                ArgError::Undefined("zz".into()),
                mismatch("gold", "a safe integer", "1.5"),
                mismatch("name", "a string", "null"),
                ArgError::Missing("hp".into()),
            ]
        );
    }

    #[test]
    fn initial_args_must_be_an_object() {
        let declared = declared("");
        for values in [json!([1]), json!(null), json!("{}")] {
            let error = ArgsState::from_host(&declared, TypeScope::default(), &values).unwrap_err();
            assert!(matches!(error, ArgsError::NotObject), "{values}");
            assert_eq!(error.to_string(), "args must be a JSON object");
        }
    }

    #[test]
    fn dialogue_without_args_accepts_only_an_empty_object() {
        let declared = declared("");
        let state = ArgsState::from_host(&declared, TypeScope::default(), &json!({})).unwrap();
        assert_eq!(state.iter().count(), 0);

        let error =
            ArgsState::from_host(&declared, TypeScope::default(), &json!({"hp": 1})).unwrap_err();
        assert_eq!(invalid(error), [ArgError::Undefined("hp".into())]);
    }

    fn change(key: &str, old: impl Into<ArgValue>, new: impl Into<ArgValue>) -> ArgChange {
        ArgChange {
            key: key.into(),
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn changes_are_coalesced_and_cleared() {
        let mut state = state();
        assign(&mut state, "count", 2.into()).unwrap();
        assign(&mut state, "count", 3.into()).unwrap();
        assert!(state.has_changes());
        assert_eq!(state.take_changes(), vec![change("count", 1, 3)]);
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(3)));
    }

    #[test]
    fn reverted_change_is_not_reported() {
        let mut state = state();
        assign(&mut state, "count", 5.into()).unwrap();
        assign(&mut state, "count", 1.into()).unwrap();
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
    }

    #[test]
    fn same_number_in_another_form_is_not_a_change() {
        let mut state = state();
        // `ratio` was given as `1.0`; JS `1` and `1.0` are the same number
        assign(&mut state, "ratio", 1.into()).unwrap();
        assign(&mut state, "ratio", 1.0.into()).unwrap();
        assert!(state.take_changes().is_empty());

        assign(&mut state, "ratio", 0.5.into()).unwrap();
        assert_eq!(state.take_changes(), vec![change("ratio", 1.0, 0.5)]);
    }

    #[test]
    fn changes_keep_first_change_order() {
        let mut state = state();
        assign(&mut state, "ratio", 2.into()).unwrap();
        assign(&mut state, "count", 2.into()).unwrap();
        assign(&mut state, "ratio", 3.into()).unwrap();
        let keys: Vec<_> = state.take_changes().into_iter().map(|c| c.key).collect();
        assert_eq!(keys, ["ratio", "count"]);
    }

    #[test]
    fn type_mismatch_is_rejected() {
        let mut state = state();
        assert!(assign(&mut state, "count", js_string!("x").into()).is_err());
        assert!(assign(&mut state, "count", 1.5.into()).is_err());
        assert!(assign(&mut state, "ratio", f64::NAN.into()).is_err());
        assert!(assign(&mut state, "ratio", true.into()).is_err());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(1)));
    }

    #[test]
    fn host_values_are_set_without_changes() {
        let mut state = state();
        // The host can change `name` too, though it is not `mut`. `ratio` given as an integer is
        // still a number.
        state
            .set_from_host(&json!({"count": 5, "ratio": 2, "name": "b"}))
            .unwrap();
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
        assert_eq!(
            state.to_json(),
            json!({"count": 5, "ratio": 2.0, "name": "b"})
        );
    }

    #[test]
    fn invalid_host_values_set_nothing() {
        let mut state = state();
        for values in [
            json!({"count": 7, "name": 1}),
            json!({"count": 7, "missing": 1}),
            json!({"count": 1.5}),
            json!([1]),
        ] {
            assert!(state.set_from_host(&values).is_err(), "{values}");
        }
        assert_eq!(
            state.to_json(),
            json!({"count": 1, "ratio": 1.0, "name": "a"})
        );
    }

    #[test]
    fn host_value_overrides_pending_change() {
        let mut state = state();
        assign(&mut state, "count", 2.into()).unwrap();
        state.set_from_host(&json!({"count": 9})).unwrap();
        // A change by the dialogue that was not sent yet is overwritten by the host's value and not
        // reported.
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(9)));
    }

    #[test]
    fn invalid_host_values_are_all_reported() {
        let mut state = state();
        let error = state
            .set_from_host(&json!({"zz": 1, "name": 1, "count": 1.5, "aa": 1}))
            .unwrap_err();
        assert_eq!(
            invalid(error),
            [
                ArgError::Undefined("aa".into()),
                ArgError::Undefined("zz".into()),
                mismatch("count", "a safe integer", "1.5"),
                mismatch("name", "a string", "1"),
            ]
        );
        assert!(matches!(
            state.set_from_host(&json!([1])),
            Err(ArgsError::NotObject)
        ));
    }

    #[test]
    fn unsafe_initial_integer_is_rejected() {
        let declared = declared("params:\n  n: integer\n");
        let error = ArgsState::from_host(
            &declared,
            TypeScope::default(),
            &json!({"n": 9_007_199_254_740_992_i64}),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "arg 'n' expects a safe integer, got 9007199254740992"
        );
    }

    #[test]
    fn changes_in_place_are_coalesced_like_assignments() {
        let dialogue: dialogue::Dialogue =
            "types:\n  Item:\n    n: integer\n    note?: string\nparams:\n  bag: mut map<Item>\nnodes:\n  main: []\n"
                .parse()
                .unwrap();
        let types = dialogue.type_scope();
        let mut state = ArgsState::from_host(
            dialogue.params(),
            types,
            &json!({"bag": {"potion": {"n": 1}}}),
        )
        .unwrap();
        let potion = [Step::Key("potion".into())];
        let original = state.get("bag").cloned().unwrap();

        state.set_in("bag", &potion, "n", Some(2.into())).unwrap();
        state.set_in("bag", &potion, "n", Some(1.into())).unwrap();
        assert!(state.take_changes().is_empty(), "set back to its value");

        state
            .set_in("bag", &potion, "note", Some("new".into()))
            .unwrap();
        state.set_in("bag", &potion, "n", Some(3.into())).unwrap();
        state.set_in("bag", &[], "potion", None).unwrap();
        state
            .set_in(
                "bag",
                &[],
                "potion",
                Some(original.at(&potion).unwrap().clone()),
            )
            .unwrap();
        state
            .set_in("bag", &potion, "note", Some("x".into()))
            .unwrap();
        let changes = state.take_changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].old, original);
        // Fields stay in the order their type declares them.
        assert_eq!(
            changes[0].new.to_string(),
            r#"{"potion":{"n":1,"note":"x"}}"#
        );

        assert_eq!(
            state.set_in("bag", &[Step::Key("ether".into())], "n", Some(1.into())),
            Err("arg 'bag' has no value at .ether any more".into())
        );
    }

    #[test]
    fn immutable_and_unknown_args_are_rejected() {
        let mut state = state();
        assert!(assign(&mut state, "name", js_string!("b").into()).is_err());
        assert!(assign(&mut state, "missing", 1.into()).is_err());
        assert_eq!(state.get("name"), Some(&ArgValue::from("a")));
    }
}

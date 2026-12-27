//! Runtime state of dialogue args, shared between Rust and the Boa context.
//!
//! Values live in [`Data`] (as [`ArgValue`]) rather than inside JS closures. JS only reads them,
//! as frozen copies: they are changed by the host, and by `set` lines ([`ArgsState::set`]).
//!
//! Change detection is pull-based: lines only run inside `Runner` calls, so a `set` just records
//! the change, and the host collects it afterwards with [`ArgsState::take_changes`] (exposed
//! through `Runner::take_outputs`).

use super::arg_value::{ArgValue, PathError};
use super::data::Data;
use dialogue::{ParamPath, ParamType, Params, TypeScope};

use boa_engine::property::PropertyDescriptor;
use boa_engine::{Context, JsObject, JsResult, JsValue, NativeFunction, js_string};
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

/// Why one arg given by the host was rejected.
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
    /// Always the variant of the arg's type, down to the values of a list, a map or a record, so
    /// that equal values compare equal however they were given (`1` or `1.0`, from the host or
    /// from JS).
    value: ArgValue,
    /// Counts the changes of `value`, so that JS gets the same object for a list, a map or a
    /// record until it changes (see [`ArgsState::getter`]).
    revision: u64,
}

#[derive(Debug, Default)]
pub(crate) struct ArgsState {
    /// The declarations of the args, whose names are the keys of `slots`.
    params: Params,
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
        declared: &Params,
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
                    let slot = ArgSlot { value, revision: 0 };
                    slots.insert(key.to_owned(), slot);
                }
                Err(error) => errors.push(error),
            }
        }

        if errors.is_empty() {
            Ok(Self {
                params: declared.clone(),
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
    /// The values are type-checked, and either all of them or none
    /// is set. They are not reported by [`ArgsState::take_changes`], since the host made them.
    /// Every rejected arg is reported, not only the first.
    pub(crate) fn set_from_host(&mut self, values: &serde_json::Value) -> Result<(), ArgsError> {
        let map = values.as_object().ok_or(ArgsError::NotObject)?;

        let mut errors = undefined_args(map, |key| self.slots.contains_key(key));
        let mut validated = Vec::with_capacity(map.len());
        for (name, var) in self.params.iter() {
            let key = name.as_str();
            let Some(value) = map.get(key) else {
                continue;
            };
            match json_to_arg(key, var.param_type(), &self.types, value) {
                Ok(value) => validated.push((key.to_owned(), value)),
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

    /// The type of `target`, which names a `mut` arg or a value in one, and what the names in
    /// the type refer to. The dialogue checked its targets when it was parsed.
    pub(crate) fn type_of(&self, target: &ParamPath) -> (&ParamType, &TypeScope) {
        target
            .resolve(&self.params, &self.types)
            .expect("a dialogue sets only what it declares")
    }

    /// Gives each target its value, already checked against its type, and records the changes
    /// of the args. No target is in another.
    ///
    /// Either all of them or none is set: it fails if there is nothing to set one in, such as
    /// `bag.potion.n` while `bag` has no `potion`. The error is that target, and what is not
    /// there.
    pub(crate) fn set(
        &mut self,
        changes: Vec<(&ParamPath, ArgValue)>,
    ) -> Result<(), (ParamPath, ParamPath)> {
        for (target, _) in &changes {
            for end in 0..target.path.len() {
                let path = &target.path[..end];
                if self.slots[target.param.as_str()].value.at(path).is_none() {
                    let missing = ParamPath {
                        param: target.param.clone(),
                        path: path.to_vec(),
                    };
                    return Err(((*target).clone(), missing));
                }
            }
        }
        for (target, value) in changes {
            self.set_one(target, value);
        }
        Ok(())
    }

    fn set_one(&mut self, target: &ParamPath, new: ArgValue) {
        let key = target.param.as_str();
        let slot = self.slots.get_mut(key).expect("only args are set");
        if slot.value.at(&target.path) == Some(&new) {
            return;
        }
        self.pending
            .entry(key.to_owned())
            .or_insert_with(|| slot.value.clone());
        slot.revision += 1;

        let Some((name, parent)) = target.path.split_last() else {
            slot.value = new;
            return;
        };
        let Some(ArgValue::Object(values)) = slot.value.at_mut(parent) else {
            unreachable!("checked before anything is set");
        };
        values.insert(name.to_string(), new);
        // A record's fields stay in the order its type declares them.
        let parent = ParamPath {
            param: target.param.clone(),
            path: parent.to_vec(),
        };
        if let Ok((ParamType::Record(record), types)) = parent.resolve(&self.params, &self.types)
            && let Some((record, _)) = types.record(record)
        {
            values.sort_by_cached_key(|field, _| record.index_of(field));
        }
    }

    /// Defines every arg as a global accessor property of `context` whose getter reads the
    /// value from `data`, so values set since are seen by JS. There is no setter: a `set` line
    /// is the only way a dialogue changes an arg, whatever an expression manages to call.
    ///
    /// The getters lock `data`, so JS must never be evaluated while `data` is locked (the
    /// `lines`/`self`/`prev`/`next` getters rely on the same rule).
    pub(crate) fn register_in_boa_context(
        &self,
        context: &mut Context,
        data: &Rc<RefCell<Data>>,
    ) -> JsResult<()> {
        for key in self.slots.keys() {
            let getter = Self::getter(data.clone(), key.clone());
            let descriptor = PropertyDescriptor::builder()
                .get(getter.to_js_function(context.realm()))
                .enumerable(true)
                .configurable(false)
                .build();
            context.global_object().define_property_or_throw(
                js_string!(key.as_str()),
                descriptor,
                context,
            )?;
        }
        Ok(())
    }

    /// The getter of an arg, which gives a copy: a list, a map or a record is frozen (see
    /// [`ArgValue::to_js`]), and its copy is kept until the value changes, so that reading the
    /// arg twice gives the same object.
    fn getter(data: Rc<RefCell<Data>>, key: String) -> NativeFunction {
        // The copy given to JS last, and the revision of the value it copies.
        let cache = JsObject::with_null_proto();
        // SAFETY: the closure captures only `Rc<RefCell<Data>>` and `String`. Arg values are
        // stored as `ArgValue`, so no GC-managed value is captured; the cached copy is a
        // traced capture.
        unsafe {
            NativeFunction::from_closure_with_captures(
                move |_this, _args, cache: &JsObject, context| {
                    let (value, revision) = {
                        let data = data.borrow();
                        let Some(slot) = data.args.slots.get(&key) else {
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

    /// Sets `target` as a `set` line does.
    fn set(state: &mut ArgsState, target: &str, value: impl Into<ArgValue>) {
        let target = target.parse().unwrap();
        state.set(vec![(&target, value.into())]).unwrap();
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
        set(&mut state, "count", 2);
        set(&mut state, "count", 3);
        assert!(state.has_changes());
        assert_eq!(state.take_changes(), vec![change("count", 1, 3)]);
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(3)));
    }

    #[test]
    fn reverted_change_is_not_reported() {
        let mut state = state();
        set(&mut state, "count", 5);
        set(&mut state, "count", 1);
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
    }

    #[test]
    fn the_same_value_is_not_a_change() {
        let mut state = state();
        set(&mut state, "ratio", 1.0);
        assert!(state.take_changes().is_empty());

        set(&mut state, "ratio", 0.5);
        assert_eq!(state.take_changes(), vec![change("ratio", 1.0, 0.5)]);
    }

    #[test]
    fn changes_keep_first_change_order() {
        let mut state = state();
        set(&mut state, "ratio", 2.0);
        set(&mut state, "count", 2);
        set(&mut state, "ratio", 3.0);
        let keys: Vec<_> = state.take_changes().into_iter().map(|c| c.key).collect();
        assert_eq!(keys, ["ratio", "count"]);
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
        set(&mut state, "count", 2);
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
    fn values_in_args_are_set_and_reported_as_changes_of_the_arg() {
        let dialogue: dialogue::Dialogue =
            "types:\n  Item:\n    note?: string\n    n: integer\nparams:\n  bag: mut map<Item>\n  gold: mut integer\nnodes:\n  main: []\n"
                .parse()
                .unwrap();
        let types = dialogue.type_scope();
        let mut state = ArgsState::from_host(
            dialogue.params(),
            types,
            &json!({"bag": {"potion": {"n": 1}}, "gold": 5}),
        )
        .unwrap();
        let original = state.get("bag").cloned().unwrap();

        set(&mut state, "bag.potion.n", 2);
        set(&mut state, "bag.potion.n", 1);
        assert!(state.take_changes().is_empty(), "set back to its value");

        set(&mut state, "bag.potion.n", 3);
        set(&mut state, "bag.potion.note", "x");
        let changes = state.take_changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].old, original);
        // Fields stay in the order their type declares them.
        assert_eq!(
            changes[0].new.to_string(),
            r#"{"potion":{"note":"x","n":3}}"#
        );

        // With nothing to set one of them in, none is set.
        let gold: ParamPath = "gold".parse().unwrap();
        let ether: ParamPath = "bag.ether.n".parse().unwrap();
        let missing = state.set(vec![(&gold, 1.into()), (&ether, 1.into())]);
        assert_eq!(missing, Err((ether, "bag.ether".parse().unwrap())));
        assert!(state.take_changes().is_empty());
    }
}

//! Runtime state of dialogue args, shared between Rust and the Boa context.
//!
//! Values live in [`Data`] (as [`ArgValue`]) rather than inside JS closures, so the host can
//! read them and detect changes made by `mut` args' setters.
//!
//! Change detection is pull-based: JS only runs synchronously inside `Runner` calls, so the
//! setter just records the change, and the host collects it afterwards with
//! [`ArgsState::take_changes`] (exposed as `Runner::take_arg_changes`).

use super::arg_value::{self, ArgValue};
use super::data::Data;
use dialogue::{ArgType, ArgVar};

use boa_engine::property::PropertyDescriptor;
use boa_engine::{Context, JsNativeError, JsResult, JsValue, NativeFunction, js_string};
use indexmap::IndexMap;

use std::cell::RefCell;
use std::rc::Rc;

/// A change of a single `mut` arg, coalesced since the last
/// [`Runner::take_arg_changes`](crate::Runner::take_arg_changes).
#[derive(Debug, Clone, PartialEq)]
pub struct ArgChange {
    pub key: String,
    /// The value at the previous `take_changes` (or at load time).
    pub old: ArgValue,
    /// The current value.
    pub new: ArgValue,
}

#[derive(Debug, Clone)]
struct ArgSlot {
    var: ArgVar,
    /// Always the variant of `var`'s type (see [`ArgValue::coerce`]), so that equal values compare
    /// equal however they were given (`1` or `1.0`, from the host or from JS).
    value: ArgValue,
}

#[derive(Debug, Default)]
pub(crate) struct ArgsState {
    slots: IndexMap<String, ArgSlot>,
    /// Keys changed since the last `take_changes`, with their value before the first change.
    /// Insertion order is the order in which keys were first changed.
    pending: IndexMap<String, ArgValue>,
}

impl ArgsState {
    /// Adds an arg with its initial value given by the host as JSON.
    pub(crate) fn insert(
        &mut self,
        key: String,
        var: ArgVar,
        value: &serde_json::Value,
    ) -> Result<(), String> {
        let value = json_to_arg(var.arg_type(), value)
            .map_err(|expected| format!("arg '{key}' expects {expected}, got {value}"))?;
        self.slots.insert(key, ArgSlot { var, value });
        Ok(())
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
    pub(crate) fn set_from_host(&mut self, values: &serde_json::Value) -> Result<(), String> {
        let map = values.as_object().ok_or("args must be a JSON object")?;

        let mut validated = Vec::with_capacity(map.len());
        for (key, value) in map {
            let slot = self
                .slots
                .get(key)
                .ok_or_else(|| format!("arg '{key}' is not defined"))?;
            let value = json_to_arg(slot.var.arg_type(), value)
                .map_err(|expected| format!("arg '{key}' expects {expected}, got {value}"))?;
            validated.push((key, value));
        }

        for (key, value) in validated {
            // The host's value overrides any change the dialogue has not reported yet.
            self.pending.shift_remove(key);
            self.slots.get_mut(key).expect("checked above").value = value;
        }
        Ok(())
    }

    /// Assigns a value from JS, type-checking it against the arg's declared type.
    fn set_from_js(&mut self, key: &str, value: &JsValue) -> JsResult<()> {
        let slot = self.slots.get_mut(key).ok_or_else(|| {
            JsNativeError::reference().with_message(format!("arg '{key}' is not defined"))
        })?;

        if !slot.var.is_mutable() {
            return Err(JsNativeError::typ()
                .with_message(format!("arg '{key}' is not mutable"))
                .into());
        }

        let new = js_to_arg(slot.var.arg_type(), value).map_err(|expected| {
            JsNativeError::typ().with_message(format!(
                "arg '{key}' expects {expected}, got {}",
                value.type_of()
            ))
        })?;

        if new != slot.value {
            let old = std::mem::replace(&mut slot.value, new);
            self.pending.entry(key.to_owned()).or_insert(old);
        }
        Ok(())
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
            Self::register_accessor(context, data.clone(), key, slot.var.is_mutable())?;
        }
        Ok(())
    }

    fn register_accessor(
        context: &mut Context,
        data: Rc<RefCell<Data>>,
        key: &str,
        mutable: bool,
    ) -> JsResult<()> {
        let data_for_getter = data.clone();
        let key_for_getter = key.to_owned();
        // SAFETY: the closure captures only `Rc<RefCell<Data>>` and `String`. Arg values are
        // stored as `ArgValue`, so no GC-managed value is captured.
        let getter = unsafe {
            NativeFunction::from_closure(move |_this, _args, _context| {
                let data = data_for_getter.borrow();
                Ok(data
                    .args
                    .get(&key_for_getter)
                    .map(ArgValue::to_js)
                    .unwrap_or_default())
            })
        };

        let mut descriptor = PropertyDescriptor::builder()
            .get(getter.to_js_function(context.realm()))
            .enumerable(true)
            .configurable(false);

        // Without a setter, an assignment is ignored in sloppy mode and throws in strict mode.
        if mutable {
            let key_for_setter = key.to_owned();
            // SAFETY: same as the getter.
            let setter = unsafe {
                NativeFunction::from_closure(move |_this, args, _context| {
                    let value = args.first().cloned().unwrap_or_default();
                    let mut data = data.borrow_mut();
                    data.args.set_from_js(&key_for_setter, &value)?;
                    tracing::debug!("Arg '{key_for_setter}' set to {value:?}");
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
}

/// Checks a JSON value from the host against `ty`. On mismatch, returns the expected type's
/// description, as [`js_to_arg`] does.
fn json_to_arg(ty: ArgType, value: &serde_json::Value) -> Result<ArgValue, &'static str> {
    ArgValue::from_json(value)
        .ok_or(arg_value::expected(ty))?
        .coerce(ty)
}

/// Checks a JS value against `ty`. On mismatch, returns the expected type's description.
fn js_to_arg(ty: ArgType, value: &JsValue) -> Result<ArgValue, &'static str> {
    ArgValue::from_js(value)
        .ok_or(arg_value::expected(ty))?
        .coerce(ty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dialogue::Mutability;
    use serde_json::json;

    fn state() -> ArgsState {
        let mut state = ArgsState::default();
        state
            .insert(
                "count".into(),
                ArgVar::new(ArgType::Integer, Mutability::Mutable),
                &json!(1),
            )
            .unwrap();
        state
            .insert(
                "ratio".into(),
                ArgVar::new(ArgType::Number, Mutability::Mutable),
                &json!(1.0),
            )
            .unwrap();
        state
            .insert(
                "name".into(),
                ArgVar::new(ArgType::String, Mutability::Immutable),
                &json!("a"),
            )
            .unwrap();
        state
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
        state.set_from_js("count", &2.into()).unwrap();
        state.set_from_js("count", &3.into()).unwrap();
        assert!(state.has_changes());
        assert_eq!(state.take_changes(), vec![change("count", 1, 3)]);
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(3)));
    }

    #[test]
    fn reverted_change_is_not_reported() {
        let mut state = state();
        state.set_from_js("count", &5.into()).unwrap();
        state.set_from_js("count", &1.into()).unwrap();
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
    }

    #[test]
    fn same_number_in_another_form_is_not_a_change() {
        let mut state = state();
        // `ratio` was given as `1.0`; JS `1` and `1.0` are the same number
        state.set_from_js("ratio", &1.into()).unwrap();
        state.set_from_js("ratio", &1.0.into()).unwrap();
        assert!(state.take_changes().is_empty());

        state.set_from_js("ratio", &0.5.into()).unwrap();
        assert_eq!(state.take_changes(), vec![change("ratio", 1.0, 0.5)]);
    }

    #[test]
    fn changes_keep_first_change_order() {
        let mut state = state();
        state.set_from_js("ratio", &2.into()).unwrap();
        state.set_from_js("count", &2.into()).unwrap();
        state.set_from_js("ratio", &3.into()).unwrap();
        let keys: Vec<_> = state.take_changes().into_iter().map(|c| c.key).collect();
        assert_eq!(keys, ["ratio", "count"]);
    }

    #[test]
    fn type_mismatch_is_rejected() {
        let mut state = state();
        assert!(state.set_from_js("count", &js_string!("x").into()).is_err());
        assert!(state.set_from_js("count", &1.5.into()).is_err());
        assert!(state.set_from_js("ratio", &f64::NAN.into()).is_err());
        assert!(state.set_from_js("ratio", &true.into()).is_err());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(1)));
    }

    #[test]
    fn host_values_are_set_without_changes() {
        let mut state = state();
        // mut でない name もホストからは変更できる。整数で渡した ratio も数値として扱う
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
        state.set_from_js("count", &2.into()).unwrap();
        state.set_from_host(&json!({"count": 9})).unwrap();
        // ダイアログによる未送信の変更はホストの値で上書きされ、報告されない
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&ArgValue::from(9)));
    }

    #[test]
    fn invalid_initial_values_are_rejected() {
        let mut state = ArgsState::default();
        let error = state
            .insert(
                "n".into(),
                ArgVar::new(ArgType::Integer, Mutability::Mutable),
                &json!(9_007_199_254_740_992_i64),
            )
            .unwrap_err();
        assert_eq!(
            error,
            "arg 'n' expects a safe integer, got 9007199254740992"
        );
        assert!(state.get("n").is_none());
    }

    #[test]
    fn immutable_and_unknown_args_are_rejected() {
        let mut state = state();
        assert!(state.set_from_js("name", &js_string!("b").into()).is_err());
        assert!(state.set_from_js("missing", &1.into()).is_err());
        assert_eq!(state.get("name"), Some(&ArgValue::from("a")));
    }
}

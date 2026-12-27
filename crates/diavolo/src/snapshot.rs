//! Copies of JS values that nothing can change any more: what a `compute` line keeps, and what a
//! `return` gives.

use super::arg_value::{is_array, own_entries};

use boa_engine::builtins::object::OrdinaryObject;
use boa_engine::builtins::temporal::{
    Duration, Instant, PlainDate, PlainDateTime, PlainMonthDay, PlainTime, PlainYearMonth,
    ZonedDateTime,
};
use boa_engine::object::IntegrityLevel;
use boa_engine::object::builtins::JsArray;
use boa_engine::{Context, JsObject, JsResult, JsValue, js_string};
use std::collections::HashMap;

/// How deep lists and objects may be nested: enough for any data, and far from overflowing the
/// stack.
const MAX_DEPTH: usize = 100;

/// Why a JS value is no data that can be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SnapshotError {
    #[error("a function")]
    Function,
    #[error("a symbol")]
    Symbol,
    /// Such as a `Date`, a `Map` or a promise: it can change, or is no data.
    #[error("an object that is neither an array, a plain object nor a Temporal value")]
    Object,
    #[error("an object that holds itself")]
    Cycle,
    #[error("a value nested more than {MAX_DEPTH} deep")]
    TooDeep,
}

/// A copy of `value`, frozen down to its values: an array, or an object with no prototype, as
/// the args are. What cannot change is not copied. Reading an object may run its getters, so it
/// may throw.
pub(crate) fn snapshot(
    value: &JsValue,
    context: &mut Context,
) -> JsResult<Result<JsValue, SnapshotError>> {
    copy(value, 0, &mut HashMap::new(), context)
}

/// `copies` holds the copy of each object met so far, `None` while it is being made. An object
/// held in several places is copied once, as copying it for each could take forever.
fn copy(
    value: &JsValue,
    depth: usize,
    copies: &mut HashMap<JsObject, Option<JsObject>>,
    context: &mut Context,
) -> JsResult<Result<JsValue, SnapshotError>> {
    let Some(object) = value.as_object() else {
        return Ok(if value.is_symbol() {
            Err(SnapshotError::Symbol)
        } else {
            Ok(value.clone())
        });
    };
    if is_temporal(&object) {
        // Its time cannot change, but it would take new properties.
        object.set_integrity_level(IntegrityLevel::Frozen, context)?;
        return Ok(Ok(value.clone()));
    }
    match copies.get(&object) {
        Some(Some(copy)) => return Ok(Ok(copy.clone().into())),
        Some(None) => return Ok(Err(SnapshotError::Cycle)),
        None => {}
    }
    if object.is_callable() {
        return Ok(Err(SnapshotError::Function));
    }
    if depth >= MAX_DEPTH {
        return Ok(Err(SnapshotError::TooDeep));
    }

    copies.insert(object.clone(), None);
    let copied: JsObject = if is_array(value, context)? {
        let length = object.get(js_string!("length"), context)?;
        let mut elements = Vec::new();
        for index in 0..length.to_length(context)? {
            let element = object.get(index, context)?;
            match copy(&element, depth + 1, copies, context)? {
                Ok(element) => elements.push(element),
                Err(error) => return Ok(Err(error)),
            }
        }
        JsArray::from_iter(elements, context).into()
    } else if object.is::<OrdinaryObject>() {
        let copied = JsObject::with_null_proto();
        for (key, value) in own_entries(&object, context)? {
            match copy(&value, depth + 1, copies, context)? {
                Ok(value) => {
                    // Defined, not set: `__proto__` is a key like any other.
                    copied.create_data_property_or_throw(
                        js_string!(key.as_str()),
                        value,
                        context,
                    )?;
                }
                Err(error) => return Ok(Err(error)),
            }
        }
        copied
    } else {
        return Ok(Err(SnapshotError::Object));
    };
    copied.set_integrity_level(IntegrityLevel::Frozen, context)?;
    copies.insert(object, Some(copied.clone()));
    Ok(Ok(copied.into()))
}

/// Whether `object` is a value of `Temporal`, none of which can change.
fn is_temporal(object: &JsObject) -> bool {
    object.is::<Instant>()
        || object.is::<Duration>()
        || object.is::<ZonedDateTime>()
        || object.is::<PlainDateTime>()
        || object.is::<PlainDate>()
        || object.is::<PlainTime>()
        || object.is::<PlainYearMonth>()
        || object.is::<PlainMonthDay>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use boa_engine::Source;

    fn of(code: &str, context: &mut Context) -> Result<JsValue, SnapshotError> {
        let value = context.eval(Source::from_bytes(code)).unwrap();
        snapshot(&value, context).unwrap()
    }

    #[test]
    fn data_is_copied_and_frozen() {
        let mut context = Context::default();
        let copied = of(
            "globalThis.shared = { n: 1 }; \
             globalThis.original = { list: [1, undefined, shared], shared, at: Temporal.Now.instant() }",
            &mut context,
        )
        .unwrap();
        context
            .global_object()
            .set(js_string!("copied"), copied, true, &mut context)
            .unwrap();
        for check in [
            "shared.n = 2; copied.shared.n === 1",
            "copied.list.length === 3 && copied.list[2] === copied.shared",
            "[copied, copied.list, copied.shared, copied.at].every(Object.isFrozen)",
            "Array.isArray(copied.list) && Object.getPrototypeOf(copied) === null",
            "copied.at.equals(original.at)",
        ] {
            let result = context.eval(Source::from_bytes(check)).unwrap();
            assert_eq!(result.as_boolean(), Some(true), "{check}");
        }
    }

    #[test]
    fn what_is_no_data_is_refused() {
        let mut context = Context::default();
        for (code, expected) in [
            ("[x => x]", SnapshotError::Function),
            ("({ a: Symbol() })", SnapshotError::Symbol),
            ("new Date()", SnapshotError::Object),
            ("new Map()", SnapshotError::Object),
            ("Promise.resolve(1)", SnapshotError::Object),
            ("(o => Object.assign(o, { o }))({})", SnapshotError::Cycle),
            (
                "Array(100000).fill(0).reduce(a => [a], 0)",
                SnapshotError::TooDeep,
            ),
        ] {
            assert_eq!(of(code, &mut context), Err(expected), "{code}");
        }
    }

    /// Copied for each place it is in, the innermost would be copied 2^60 times.
    #[test]
    fn what_is_held_in_many_places_is_copied_once() {
        let mut context = Context::default();
        assert!(of("Array(60).fill(0).reduce(a => [a, a], 0)", &mut context).is_ok());
    }
}

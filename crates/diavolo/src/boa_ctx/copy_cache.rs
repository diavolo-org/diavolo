//! The JS copies made last of values that live in Rust, so that reading one twice gives the same
//! object: `lines.a.value === lines.a.value`.
//!
//! A cache is a JS object with no prototype, never given to the dialogue, for a getter to hold as
//! a capture that the engine's garbage collector sees. Held in Rust, the copies would keep the
//! engine's objects, which lead back to the getter, from ever being freed.

use boa_engine::{Context, JsObject, JsResult, JsValue, js_string};

/// The copy in `cache` of the value `name`, made by `make` unless the last one is of the same
/// `revision`.
pub(super) fn get_or_make(
    cache: &JsObject,
    name: &str,
    revision: u64,
    context: &mut Context,
    make: impl FnOnce(&mut Context) -> JsResult<JsValue>,
) -> JsResult<JsValue> {
    let name = js_string!(name);
    // Exact up to 2^53 changes.
    let revision = revision as f64;
    if let Some(entry) = cache.get(name.clone(), context)?.as_object()
        && entry.get(js_string!("revision"), context)?.as_number() == Some(revision)
    {
        return entry.get(js_string!("copy"), context);
    }
    let copy = make(context)?;
    let entry = JsObject::with_null_proto();
    entry.set(js_string!("revision"), revision, true, context)?;
    entry.set(js_string!("copy"), copy.clone(), true, context)?;
    cache.set(name, entry, true, context)?;
    Ok(copy)
}

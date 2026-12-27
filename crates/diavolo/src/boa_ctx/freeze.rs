//! Freezes every object an expression can reach before the dialogue starts, so that nothing it
//! calls (`Object.assign(Math, ...)`, `Reflect.set(globalThis, ...)`) can leave a change for a
//! later line to see.

use boa_engine::object::IntegrityLevel;
use boa_engine::{Context, JsObject, JsResult, Source};
use std::collections::HashSet;

/// Values whose prototypes no global leads to.
const HIDDEN: &str = r#"[
    [].values(),
    new Map().entries(),
    new Set().values(),
    "".matchAll(/a/g),
    ""[Symbol.iterator](),
    Iterator.from({ next() {} }),
    [].values().map(x => x),
    function* () {},
    async () => {},
    async function* () {},
]"#;

/// Freezes the global object of the current realm and all it leads to: the values, the getters
/// and the setters of its properties, its prototype, and what those lead to. No getter is run.
///
/// It is done for each dialogue that starts, within a frame of the game: hence not in
/// JavaScript, which takes several times as long.
pub(super) fn freeze_globals(context: &mut Context) -> JsResult<()> {
    let hidden = context.eval(Source::from_bytes(HIDDEN))?;
    let mut left = vec![context.global_object()];
    left.extend(hidden.as_object());
    let mut seen: HashSet<JsObject> = HashSet::new();
    while let Some(object) = left.pop() {
        if !seen.insert(object.clone()) {
            continue;
        }
        left.extend(object.prototype());
        for key in object.own_property_keys(context)? {
            let Some(property) = object.borrow().properties().get(&key) else {
                continue;
            };
            let values = [property.value(), property.get(), property.set()];
            left.extend(values.into_iter().flatten().filter_map(|v| v.as_object()));
        }
        object.set_integrity_level(IntegrityLevel::Frozen, context)?;
    }
    Ok(())
}

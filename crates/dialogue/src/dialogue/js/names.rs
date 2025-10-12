//! Rules for names that a dialogue's JavaScript expressions refer to.

/// Globals the runner defines in every dialogue's JavaScript context, in this order:
/// `lines`, `self` (the current line), `prev`, `next`, `actors` (the actors the host gave),
/// `params` (the args the current node was called with) and `realtime` (the real time, as the
/// host tells it).
pub const RUNTIME_GLOBALS: [&str; 7] = [
    "lines", "self", "prev", "next", "actors", "params", "realtime",
];

/// Words that cannot name a variable in JavaScript: the reserved words, the literals
/// `true`/`false`/`null`, the words reserved in strict mode, and `await`.
pub const JS_RESERVED_WORDS: &[&str] = &[
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Properties of the JavaScript global object that the engine defines: replacing one would
/// break expressions (and the runner, which builds `Date`s), and some cannot be replaced.
/// The runner's tests check that this covers every global of its engine (Boa).
pub const JS_BUILTIN_GLOBALS: &[&str] = &[
    "AggregateError",
    "Array",
    "ArrayBuffer",
    "Atomics",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "DataView",
    "Date",
    "Error",
    "EvalError",
    "FinalizationRegistry",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Function",
    "Infinity",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Intl",
    "Iterator",
    "JSON",
    "Map",
    "Math",
    "NaN",
    "Number",
    "Object",
    "Promise",
    "Proxy",
    "RangeError",
    "ReferenceError",
    "Reflect",
    "RegExp",
    "Set",
    "SharedArrayBuffer",
    "String",
    "Symbol",
    "SyntaxError",
    "Temporal",
    "TypeError",
    // Not in the standard, but Boa defines it.
    "TypedArray",
    "URIError",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakRef",
    "WeakSet",
    "decodeURI",
    "decodeURIComponent",
    "encodeURI",
    "encodeURIComponent",
    "escape",
    "eval",
    "globalThis",
    "isFinite",
    "isNaN",
    "parseFloat",
    "parseInt",
    "undefined",
    "unescape",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::ident::Ident;

    #[test]
    fn lists_are_identifiers_without_duplicates() {
        let mut all: Vec<&str> = RUNTIME_GLOBALS
            .iter()
            .chain(JS_RESERVED_WORDS)
            .chain(JS_BUILTIN_GLOBALS)
            .copied()
            .collect();
        assert!(all.iter().all(|name| name.parse::<Ident>().is_ok()));
        let len = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), len);
    }
}

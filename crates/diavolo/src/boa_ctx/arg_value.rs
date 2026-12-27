//! JS values to and from [`ArgValue`]s, checked against an arg's type.

use crate::arg_value::{ArgValue, PathError, ValueError, check_key, expected, read_record};
use dialogue::{ParamType, TypeScope};

use boa_engine::object::IntegrityLevel;
use boa_engine::object::builtins::JsArray;
use boa_engine::{Context, JsObject, JsResult, JsValue, js_string};
use indexmap::IndexMap;

/// Checks a JS value against `ty`, whose record types are named in `types`, and
/// converts it. Reading an object's properties may run JS (its getters), so it may throw.
pub(super) fn from_js(
    value: &JsValue,
    ty: &ParamType,
    types: &TypeScope,
    context: &mut Context,
) -> JsResult<Result<ArgValue, PathError>> {
    let is_array = is_array(value, context)?;
    let mismatch = || {
        Ok(Err(PathError::at(ValueError::Type {
            expected: expected(ty).to_owned(),
            got: describe_js(value, is_array),
        })))
    };
    let object = value.as_object();
    match (ty, object) {
        (ParamType::List(inner), Some(object)) if is_array => {
            // Read through `get`, not as a `JsArray`: it may be a proxy.
            let length = object.get(js_string!("length"), context)?;
            let length = length.to_length(context)?;
            let mut values = Vec::with_capacity(length.min(1024) as usize);
            for index in 0..length {
                let element = object.get(index, context)?;
                match from_js(&element, inner, types, context)? {
                    Ok(value) => values.push(value),
                    Err(error) => return Ok(Err(error.in_element(index as usize))),
                }
            }
            Ok(Ok(ArgValue::List(values)))
        }
        (ParamType::Map(inner), Some(object)) if !is_array => {
            let mut map = IndexMap::new();
            for (key, value) in own_entries(&object, context)? {
                if let Err(error) = check_key(&key) {
                    return Ok(Err(error));
                }
                match from_js(&value, inner, types, context)? {
                    Ok(value) => {
                        map.insert(key, value);
                    }
                    Err(error) => return Ok(Err(error.in_key(&key))),
                }
            }
            Ok(Ok(ArgValue::Object(map)))
        }
        (ParamType::Record(name), Some(object)) if !is_array => {
            let (record, types) = types
                .record(name)
                .expect("a dialogue declares its record types");
            let entries = own_entries(&object, context)?;
            // Convert first, as that may throw, then check the record without JS.
            let mut converted = Vec::with_capacity(entries.len());
            for (key, value) in entries {
                let field = match record.get(&key) {
                    Some(field) => from_js(&value, &field.ty, types, context)?,
                    // Reported as an unknown field by `read_record`.
                    None => Ok(ArgValue::Bool(false)),
                };
                converted.push((key, field));
            }
            let fields = converted.iter().map(|(k, v)| (k.as_str(), v));
            Ok(read_record(
                &name.to_string(),
                record,
                fields,
                |value, _| value.clone(),
            ))
        }
        (ParamType::List(_) | ParamType::Map(_) | ParamType::Record(_), _) => mismatch(),
        (scalar, _) => match scalar_from_js(value).map(|v| v.coerce_scalar(scalar)) {
            Some(Ok(value)) => Ok(Ok(value)),
            _ => mismatch(),
        },
    }
}

/// The value as a JS value. A list is an array, a map or a record an object with no
/// prototype, both frozen down to their values, so that the dialogue cannot change them in
/// place.
pub(super) fn to_js(value: &ArgValue, context: &mut Context) -> JsResult<JsValue> {
    Ok(match value {
        ArgValue::String(s) => js_string!(s.as_str()).into(),
        ArgValue::Integer(n) => (*n).into(),
        ArgValue::Number(n) => (*n).into(),
        ArgValue::Bool(b) => (*b).into(),
        ArgValue::List(values) => {
            let elements = values
                .iter()
                .map(|value| to_js(value, context))
                .collect::<JsResult<Vec<_>>>()?;
            let array = JsArray::from_iter(elements, context);
            array.set_integrity_level(IntegrityLevel::Frozen, context)?;
            array.into()
        }
        ArgValue::Object(values) => {
            let object = JsObject::with_null_proto();
            for (key, value) in values {
                let value = to_js(value, context)?;
                object.set(js_string!(key.as_str()), value, true, context)?;
            }
            object.set_integrity_level(IntegrityLevel::Frozen, context)?;
            object.into()
        }
    })
}

/// The own enumerable string-keyed properties of a JS object, as `Object.entries` gives them.
pub(super) fn own_entries(
    object: &JsObject,
    context: &mut Context,
) -> JsResult<Vec<(String, JsValue)>> {
    let entries = context
        .intrinsics()
        .constructors()
        .object()
        .constructor()
        .get(js_string!("entries"), context)?;
    let entries = entries
        .as_callable()
        .expect("Object.entries is a function")
        .call(&JsValue::undefined(), &[object.clone().into()], context)?;
    let entries = JsArray::from_object(entries.as_object().expect("an array").clone())?;
    let length = entries.length(context)?;
    let mut result = Vec::with_capacity(length as usize);
    for index in 0..length {
        let entry = entries.get(index, context)?;
        let entry = JsArray::from_object(entry.as_object().expect("an entry").clone())?;
        let key = entry.get(0, context)?;
        let key = key
            .as_string()
            .expect("a string key")
            .to_std_string_escaped();
        result.push((key, entry.get(1, context)?));
    }
    Ok(result)
}

/// A JS string, number or boolean as a value, or `None` for any other JS value.
fn scalar_from_js(value: &JsValue) -> Option<ArgValue> {
    if let Some(s) = value.as_string() {
        Some(ArgValue::String(s.to_std_string_escaped()))
    } else if let Some(n) = value.as_number() {
        Some(ArgValue::Number(n))
    } else {
        value.as_boolean().map(ArgValue::Bool)
    }
}

/// A JS value in an error message: its type, an array told apart from other objects.
fn describe_js(value: &JsValue, is_array: bool) -> String {
    if is_array {
        "array".to_owned()
    } else if value.is_null() {
        "null".to_owned()
    } else {
        value.type_of().to_string()
    }
}

/// Whether a JS value is an array, as `Array.isArray` says: a proxy of an array is one too.
pub(super) fn is_array(value: &JsValue, context: &mut Context) -> JsResult<bool> {
    let Some(object) = value.as_object() else {
        return Ok(false);
    };
    if object.is_array() {
        return Ok(true);
    }
    let is_array = context
        .intrinsics()
        .constructors()
        .array()
        .constructor()
        .get(js_string!("isArray"), context)?;
    let is_array = is_array
        .as_callable()
        .expect("Array.isArray is a function")
        .call(&JsValue::undefined(), std::slice::from_ref(value), context)?;
    Ok(is_array.to_boolean())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ty(s: &str) -> ParamType {
        s.parse().unwrap()
    }

    fn types() -> TypeScope {
        let dialogue: dialogue::Dialogue = "types:\n  Quest:\n    id: string\n    reward: integer\n    due?: number\nnodes:\n  main: []\n"
            .parse()
            .unwrap();
        dialogue.type_scope()
    }

    #[test]
    fn js_values_are_checked_and_frozen() {
        let types = types();
        let mut context = Context::default();
        let eval = |code: &str, context: &mut Context| {
            context.eval(boa_engine::Source::from_bytes(code)).unwrap()
        };

        for value in [
            ArgValue::from("s"),
            ArgValue::from(-4),
            ArgValue::from(true),
            vec![ArgValue::from(1), ArgValue::from(2)].into(),
        ] {
            let ty_ = match &value {
                ArgValue::String(_) => ty("string"),
                ArgValue::Integer(_) => ty("integer"),
                ArgValue::Bool(_) => ty("boolean"),
                _ => ty("list<integer>"),
            };
            let js = to_js(&value, &mut context).unwrap();
            let back = from_js(&js, &ty_, &types, &mut context).unwrap();
            assert_eq!(back, Ok(value));
        }

        let quest = eval(
            "({reward: 3, id: 'q', get due() { return 1.5; }})",
            &mut context,
        );
        let value = from_js(&quest, &ty("Quest"), &types, &mut context).unwrap();
        assert_eq!(
            value.unwrap().to_string(),
            r#"{"id":"q","reward":3,"due":1.5}"#
        );

        for (code, ty_, expected) in [
            (
                "[1, 2.5]",
                "list<integer>",
                "at [1] expects a safe integer, got number",
            ),
            (
                "({a: [1]})",
                "list<integer>",
                "expects an array, got object",
            ),
            ("[1]", "map<integer>", "expects an object, got array"),
            ("({'a-b': 1})", "map<integer>", "has a key that is no name"),
            (
                "({a: undefined})",
                "map<string>",
                "at .a expects a string, got undefined",
            ),
            (
                "({id: 'a', reward: 1, due: null})",
                "Quest",
                "at .due expects a finite number, got null",
            ),
            ("({id: 'a'})", "Quest", "lacks field 'reward' of type Quest"),
            (
                "({id: 'a', reward: 1, x: 2})",
                "Quest",
                "has field 'x', which type Quest does not declare",
            ),
        ] {
            let js = eval(code, &mut context);
            let error = from_js(&js, &ty(ty_), &types, &mut context)
                .unwrap()
                .unwrap_err();
            assert!(
                error.to_string().starts_with(expected),
                "{code} {ty_}: {error}"
            );
        }

        let throwing = eval("({get a() { throw new Error('no'); }})", &mut context);
        assert!(from_js(&throwing, &ty("map<integer>"), &types, &mut context).is_err());

        let object: IndexMap<String, ArgValue> =
            [("list".to_owned(), vec![ArgValue::from(1)].into())].into();
        let js = to_js(&object.into(), &mut context).unwrap();
        context
            .global_object()
            .set(js_string!("v"), js, true, &mut context)
            .unwrap();
        let frozen = eval(
            "Object.isFrozen(v) && Object.isFrozen(v.list) && Object.getPrototypeOf(v) === null \
             && Array.isArray(v.list)",
            &mut context,
        );
        assert_eq!(frozen.as_boolean(), Some(true));
    }
}

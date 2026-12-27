//! Values of dialogue args, and how JSON from the host and JS values from the dialogue are
//! checked against an arg's type.

use dialogue::{Ident, ParamType, ParseIdentError, RecordType, TypeScope};

use boa_engine::object::IntegrityLevel;
use boa_engine::object::builtins::JsArray;
use boa_engine::{Context, JsObject, JsResult, JsValue, js_string};
use indexmap::IndexMap;
use std::fmt;

/// The value of an arg, of a type an arg can be declared with ([`ParamType`]).
///
/// An arg always holds the variant of its declared type: an `integer` an
/// [`ArgValue::Integer`], a `number` an [`ArgValue::Number`] (even for a whole number such
/// as `1`), a `list<T>` an [`ArgValue::List`], a `map<T>` or a record an [`ArgValue::Object`],
/// and so on down to their values. Integers are safe integers (`Number.MAX_SAFE_INTEGER` at
/// most, in absolute value), and numbers are finite, since both are JavaScript numbers in the
/// dialogue.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgValue {
    String(String),
    Integer(i64),
    Number(f64),
    Bool(bool),
    /// The values of a `list<T>`, in order.
    List(Vec<ArgValue>),
    /// The values of a `map<T>` or a record, by key or field name, in the order given. Equal
    /// to another with the same keys and values in any order.
    Object(IndexMap<String, ArgValue>),
}

/// Why a value is not of a type, at the part of it where the path leads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    /// A value of another type.
    #[error("expects {expected}, got {got}")]
    Type { expected: String, got: String },
    /// A key of a map that is not a name.
    #[error("has a key that is no name: {0}")]
    Key(ParseIdentError),
    /// A field of a record that its type does not declare.
    #[error("has field '{field}', which type {record} does not declare")]
    UnknownField { record: String, field: String },
    /// A field of a record that is not optional, left out.
    #[error("lacks field '{field}' of type {record}")]
    MissingField { record: String, field: String },
}

/// A [`ValueError`] and where in the value it is: `[2].reward` for the field `reward` of the
/// third value of a list, empty for the value itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub path: String,
    pub error: ValueError,
}

impl PathError {
    fn at(error: ValueError) -> Self {
        Self {
            path: String::new(),
            error,
        }
    }

    /// The error, inside the value at `path`.
    pub(crate) fn under(mut self, path: &[Step]) -> Self {
        self.path.insert_str(0, &path_string(path));
        self
    }

    /// The error at the value at `path` itself.
    pub(crate) fn at_path(path: &[Step], error: ValueError) -> Self {
        Self::at(error).under(path)
    }

    /// The error, inside the element `index` of a list.
    fn in_element(mut self, index: usize) -> Self {
        self.path.insert_str(0, &format!("[{index}]"));
        self
    }

    /// The error, inside the value of `key` of a map or a record.
    fn in_key(mut self, key: &str) -> Self {
        self.path.insert_str(0, &format!(".{key}"));
        self
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            self.error.fmt(f)
        } else {
            write!(f, "at {} {}", self.path, self.error)
        }
    }
}

/// One step from a list, a map or a record to a value in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Step {
    /// The value of a key of a map, or of a field of a record.
    Key(String),
    /// The element at an index of a list.
    Index(usize),
}

/// Written as in a [`PathError`]'s path: `.key`, `[2]`.
impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::Key(key) => write!(f, ".{key}"),
            Step::Index(index) => write!(f, "[{index}]"),
        }
    }
}

/// A path of steps written as in a [`PathError`]: `[2].reward`, empty for none.
pub(crate) fn path_string(path: &[Step]) -> String {
    path.iter().map(ToString::to_string).collect()
}

/// The type of the value at `path` in a value of type `ty`, `None` if the path does not fit
/// the type (a key into a list, a field a record does not declare). It comes with what the names
/// in it refer to, as a record's fields may be written in another file.
pub(crate) fn type_at<'t>(
    ty: &'t ParamType,
    path: &[Step],
    types: &'t TypeScope,
) -> Option<(&'t ParamType, &'t TypeScope)> {
    let Some((step, rest)) = path.split_first() else {
        return Some((ty, types));
    };
    match (ty, step) {
        (ParamType::List(inner), Step::Index(_)) | (ParamType::Map(inner), Step::Key(_)) => {
            type_at(inner, rest, types)
        }
        (ParamType::Record(name), Step::Key(field)) => {
            let (record, types) = types.record(name)?;
            type_at(&record.get(field)?.ty, rest, types)
        }
        _ => None,
    }
}

impl ArgValue {
    /// The value at `path` in this one, if it has one there.
    pub(crate) fn at(&self, path: &[Step]) -> Option<&ArgValue> {
        path.iter()
            .try_fold(self, |value, step| match (value, step) {
                (ArgValue::List(values), Step::Index(index)) => values.get(*index),
                (ArgValue::Object(values), Step::Key(key)) => values.get(key),
                _ => None,
            })
    }

    /// [`ArgValue::at`], to change it.
    pub(crate) fn at_mut(&mut self, path: &[Step]) -> Option<&mut ArgValue> {
        path.iter()
            .try_fold(self, |value, step| match (value, step) {
                (ArgValue::List(values), Step::Index(index)) => values.get_mut(*index),
                (ArgValue::Object(values), Step::Key(key)) => values.get_mut(key),
                _ => None,
            })
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            ArgValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            ArgValue::Integer(n) => Some(*n),
            _ => None,
        }
    }

    /// The value of a number, or of an integer as a number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ArgValue::Integer(n) => Some(*n as f64),
            ArgValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            ArgValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The values of a list.
    pub fn as_list(&self) -> Option<&[ArgValue]> {
        match self {
            ArgValue::List(values) => Some(values),
            _ => None,
        }
    }

    /// The values of a map or a record, by key or field name.
    pub fn as_object(&self) -> Option<&IndexMap<String, ArgValue>> {
        match self {
            ArgValue::Object(values) => Some(values),
            _ => None,
        }
    }

    /// Whether it is a list, a map or a record.
    pub fn is_compound(&self) -> bool {
        matches!(self, ArgValue::List(_) | ArgValue::Object(_))
    }

    /// Converts a scalar to the variant of the scalar type `ty`: an integer is also a number,
    /// and a whole number is also an integer. On mismatch, returns the expected type's
    /// description.
    fn coerce_scalar(self, ty: &ParamType) -> Result<ArgValue, &'static str> {
        let coerced = match (ty, self) {
            (ParamType::Integer, ArgValue::Integer(n)) => Some(n as f64),
            (ParamType::Integer, ArgValue::Number(n)) => Some(n),
            (ParamType::Number, ArgValue::Integer(n)) => Some(n as f64),
            (ParamType::Number, ArgValue::Number(n)) => Some(n),
            (ParamType::Bool, value @ ArgValue::Bool(_))
            | (ParamType::String, value @ ArgValue::String(_)) => return Ok(value),
            _ => None,
        };
        match (ty, coerced) {
            (ParamType::Integer, Some(n)) if is_safe_integer(n) => Ok(ArgValue::Integer(n as i64)),
            (ParamType::Number, Some(n)) if n.is_finite() => Ok(ArgValue::Number(n)),
            _ => Err(expected(ty)),
        }
    }

    /// Checks a JSON value from the host against `ty`, whose record types are named in
    /// `types`, and converts it.
    pub(crate) fn from_json(
        value: &serde_json::Value,
        ty: &ParamType,
        types: &TypeScope,
    ) -> Result<ArgValue, PathError> {
        use serde_json::Value as Json;
        let mismatch = || {
            PathError::at(ValueError::Type {
                expected: expected(ty).to_owned(),
                got: describe_json(value),
            })
        };
        match (ty, value) {
            (ParamType::List(inner), Json::Array(values)) => values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    Self::from_json(value, inner, types).map_err(|e| e.in_element(index))
                })
                .collect::<Result<_, _>>()
                .map(ArgValue::List),
            (ParamType::Map(inner), Json::Object(values)) => {
                let mut map = IndexMap::with_capacity(values.len());
                for (key, value) in values {
                    check_key(key)?;
                    let value = Self::from_json(value, inner, types).map_err(|e| e.in_key(key))?;
                    map.insert(key.clone(), value);
                }
                Ok(ArgValue::Object(map))
            }
            (ParamType::Record(name), Json::Object(values)) => {
                let (record, types) = types
                    .record(name)
                    .expect("a dialogue declares its record types");
                let fields = values.iter().map(|(k, v)| (k.as_str(), v));
                read_record(&name.to_string(), record, fields, |value, ty| {
                    Self::from_json(value, ty, types)
                })
            }
            (ParamType::List(_) | ParamType::Map(_) | ParamType::Record(_), _) => Err(mismatch()),
            (scalar, value) => scalar_from_json(value)
                .ok_or_else(|| expected(scalar))
                .and_then(|arg| arg.coerce_scalar(scalar))
                .map_err(|_| mismatch()),
        }
    }

    /// The value as JSON, in the form the host gives args.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        match self {
            ArgValue::String(s) => s.as_str().into(),
            ArgValue::Integer(n) => (*n).into(),
            // Finite, as every number of an arg is.
            ArgValue::Number(n) => (*n).into(),
            ArgValue::Bool(b) => (*b).into(),
            ArgValue::List(values) => values.iter().map(ArgValue::to_json).collect(),
            ArgValue::Object(values) => values
                .iter()
                .map(|(k, v)| (k.clone(), v.to_json()))
                .collect::<serde_json::Map<_, _>>()
                .into(),
        }
    }

    /// Checks a JS value against `ty`, whose record types are named in `types`, and
    /// converts it. Reading an object's properties may run JS (its getters), so it may throw.
    pub(crate) fn from_js(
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
                // Read through `get`, not as a `JsArray`: it may be a proxy of a list arg.
                let length = object.get(js_string!("length"), context)?;
                let length = length.to_length(context)?;
                let mut values = Vec::with_capacity(length.min(1024) as usize);
                for index in 0..length {
                    let element = object.get(index, context)?;
                    match Self::from_js(&element, inner, types, context)? {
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
                    match Self::from_js(&value, inner, types, context)? {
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
                        Some(field) => Self::from_js(&value, &field.ty, types, context)?,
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
    pub(crate) fn to_js(&self, context: &mut Context) -> JsResult<JsValue> {
        Ok(match self {
            ArgValue::String(s) => js_string!(s.as_str()).into(),
            ArgValue::Integer(n) => (*n).into(),
            ArgValue::Number(n) => (*n).into(),
            ArgValue::Bool(b) => (*b).into(),
            ArgValue::List(values) => {
                let elements = values
                    .iter()
                    .map(|value| value.to_js(context))
                    .collect::<JsResult<Vec<_>>>()?;
                let array = JsArray::from_iter(elements, context);
                array.set_integrity_level(IntegrityLevel::Frozen, context)?;
                array.into()
            }
            ArgValue::Object(values) => {
                let object = JsObject::with_null_proto();
                for (key, value) in values {
                    let value = value.to_js(context)?;
                    object.set(js_string!(key.as_str()), value, true, context)?;
                }
                object.set_integrity_level(IntegrityLevel::Frozen, context)?;
                object.into()
            }
        })
    }
}

/// Reads a record of type `record` (named `name`) from its fields, converting each with
/// `convert`: every field it has must be declared, and every field that is not optional
/// given.
fn read_record<'v, V: 'v>(
    name: &str,
    record: &RecordType,
    fields: impl Iterator<Item = (&'v str, &'v V)>,
    convert: impl Fn(&'v V, &ParamType) -> Result<ArgValue, PathError>,
) -> Result<ArgValue, PathError> {
    let mut values = IndexMap::with_capacity(record.len());
    for (key, value) in fields {
        let Some(field) = record.get(key) else {
            return Err(PathError::at(ValueError::UnknownField {
                record: name.to_owned(),
                field: key.to_owned(),
            }));
        };
        let value = convert(value, &field.ty).map_err(|e| e.in_key(key))?;
        values.insert(key.to_owned(), value);
    }
    if let Some((missing, _)) = record
        .iter()
        .find(|(field_name, field)| !field.optional && !values.contains_key(field_name.as_str()))
    {
        return Err(PathError::at(ValueError::MissingField {
            record: name.to_owned(),
            field: missing.to_string(),
        }));
    }
    // In the order the type declares its fields, whatever order they were given in.
    let ordered = record
        .iter()
        .filter_map(|(field_name, _)| values.shift_remove_entry(field_name.as_str()))
        .collect();
    Ok(ArgValue::Object(ordered))
}

/// Checks that a key of a map is a name, as every name in a dialogue file is.
fn check_key(key: &str) -> Result<(), PathError> {
    Ident::try_from(key.to_owned())
        .map(drop)
        .map_err(|error| PathError::at(ValueError::Key(error)))
}

/// The own enumerable string-keyed properties of a JS object, as `Object.entries` gives them.
fn own_entries(object: &JsObject, context: &mut Context) -> JsResult<Vec<(String, JsValue)>> {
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

/// A JSON scalar as a value, or `None` for `null`, arrays and objects.
fn scalar_from_json(value: &serde_json::Value) -> Option<ArgValue> {
    match value {
        serde_json::Value::String(s) => Some(ArgValue::String(s.clone())),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(ArgValue::Integer)
            .or_else(|| n.as_f64().map(ArgValue::Number)),
        serde_json::Value::Bool(b) => Some(ArgValue::Bool(*b)),
        _ => None,
    }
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

/// A JSON value in an error message: a scalar as JSON, an array or an object by its kind, as
/// it may be long.
fn describe_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Array(_) => "an array".to_owned(),
        serde_json::Value::Object(_) => "an object".to_owned(),
        scalar => scalar.to_string(),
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

/// Whether a JS value is an array, as `Array.isArray` says: a proxy of an array (such as a list
/// arg's) is one too.
pub(crate) fn is_array(value: &JsValue, context: &mut Context) -> JsResult<bool> {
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

/// How a value of `ty` is described in error messages ("expects a safe integer").
pub(crate) fn expected(ty: &ParamType) -> &'static str {
    match ty {
        ParamType::String => "a string",
        ParamType::Integer => "a safe integer",
        ParamType::Number => "a finite number",
        ParamType::Bool => "a boolean",
        ParamType::List(_) => "an array",
        ParamType::Map(_) | ParamType::Record(_) => "an object",
    }
}

/// Largest integer that a JS number represents exactly (`Number.MAX_SAFE_INTEGER`).
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn is_safe_integer(n: f64) -> bool {
    n.fract() == 0.0 && n.abs() <= MAX_SAFE_INTEGER
}

/// Writes the value as JSON: strings are quoted.
impl fmt::Display for ArgValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_json().fmt(f)
    }
}

impl From<String> for ArgValue {
    fn from(s: String) -> Self {
        ArgValue::String(s)
    }
}

impl From<&str> for ArgValue {
    fn from(s: &str) -> Self {
        ArgValue::String(s.to_owned())
    }
}

impl From<i64> for ArgValue {
    fn from(n: i64) -> Self {
        ArgValue::Integer(n)
    }
}

impl From<i32> for ArgValue {
    fn from(n: i32) -> Self {
        ArgValue::Integer(n.into())
    }
}

impl From<f64> for ArgValue {
    fn from(n: f64) -> Self {
        ArgValue::Number(n)
    }
}

impl From<bool> for ArgValue {
    fn from(b: bool) -> Self {
        ArgValue::Bool(b)
    }
}

impl From<Vec<ArgValue>> for ArgValue {
    fn from(values: Vec<ArgValue>) -> Self {
        ArgValue::List(values)
    }
}

impl From<IndexMap<String, ArgValue>> for ArgValue {
    fn from(values: IndexMap<String, ArgValue>) -> Self {
        ArgValue::Object(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn values_are_coerced_to_the_declared_type() {
        assert_eq!(
            ArgValue::from(1).coerce_scalar(&ParamType::Number),
            Ok(ArgValue::Number(1.0))
        );
        assert_eq!(
            ArgValue::from(2.0).coerce_scalar(&ParamType::Integer),
            Ok(ArgValue::Integer(2))
        );
        assert_eq!(
            ArgValue::from(1.5).coerce_scalar(&ParamType::Integer),
            Err("a safe integer")
        );
        assert_eq!(
            ArgValue::from(i64::MAX).coerce_scalar(&ParamType::Integer),
            Err("a safe integer")
        );
        assert_eq!(
            ArgValue::from(f64::INFINITY).coerce_scalar(&ParamType::Number),
            Err("a finite number")
        );
        assert_eq!(
            ArgValue::from("1").coerce_scalar(&ParamType::Integer),
            Err("a safe integer")
        );
        assert_eq!(
            ArgValue::from(1).coerce_scalar(&ParamType::String),
            Err("a string")
        );
        assert_eq!(
            ArgValue::from(true).coerce_scalar(&ParamType::Bool),
            Ok(ArgValue::Bool(true))
        );
    }

    #[test]
    fn displays_as_json() {
        assert_eq!(ArgValue::from("a \"b\"").to_string(), r#""a \"b\"""#);
        assert_eq!(ArgValue::from(3).to_string(), "3");
        assert_eq!(ArgValue::from(0.5).to_string(), "0.5");
        assert_eq!(ArgValue::from(false).to_string(), "false");
        let object: IndexMap<String, ArgValue> = [
            ("b".to_owned(), 1.into()),
            ("a".to_owned(), vec![true.into()].into()),
        ]
        .into();
        assert_eq!(ArgValue::from(object).to_string(), r#"{"b":1,"a":[true]}"#);
    }

    #[test]
    fn compound_json_is_checked_down_to_its_values() {
        let types = types();
        let quests = json!([
            {"reward": 10, "id": "a"},
            {"id": "b", "reward": 2.0, "due": 3},
        ]);
        let value = ArgValue::from_json(&quests, &ty("list<Quest>"), &types).unwrap();
        // Fields in the order the type declares them, numbers of their declared variant.
        assert_eq!(
            value.to_string(),
            r#"[{"id":"a","reward":10},{"id":"b","reward":2,"due":3.0}]"#
        );
        assert_eq!(
            value.as_list().unwrap()[1].as_object().unwrap()["due"],
            3.0.into()
        );

        let bag = ArgValue::from_json(
            &json!({"potion": 2, "ether": 0}),
            &ty("map<integer>"),
            &types,
        );
        assert_eq!(bag.unwrap().to_string(), r#"{"potion":2,"ether":0}"#);
        let empty = ArgValue::from_json(&json!({}), &ty("map<list<string>>"), &types);
        assert_eq!(empty, Ok(ArgValue::Object(IndexMap::new())));

        for (value, ty_, expected) in [
            (
                json!([1, "2"]),
                "list<integer>",
                r#"at [1] expects a safe integer, got "2""#,
            ),
            (
                json!({"a": [1]}),
                "list<integer>",
                "expects an array, got an object",
            ),
            (
                json!([[1]]),
                "map<integer>",
                "expects an object, got an array",
            ),
            (
                json!({"a b": 1}),
                "map<integer>",
                "has a key that is no name: 'a b' is not an identifier",
            ),
            (json!({"1": 1}), "map<integer>", "has a key that is no name"),
            (
                json!({"a": {"b": null}}),
                "map<map<string>>",
                "at .a.b expects a string, got null",
            ),
            (
                json!([{"id": "a"}]),
                "list<Quest>",
                "at [0] lacks field 'reward' of type Quest",
            ),
            (
                json!({"id": "a", "reward": 1, "due": null}),
                "Quest",
                "at .due expects a finite number, got null",
            ),
            (
                json!({"id": "a", "reward": 1, "x": 1}),
                "Quest",
                "has field 'x', which type Quest does not declare",
            ),
            (json!(1), "Quest", "expects an object, got 1"),
        ] {
            let error = ArgValue::from_json(&value, &ty(ty_), &types).unwrap_err();
            assert!(
                error.to_string().starts_with(expected),
                "{value} {ty_}: {error}"
            );
        }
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
            let js = value.to_js(&mut context).unwrap();
            let back = ArgValue::from_js(&js, &ty_, &types, &mut context).unwrap();
            assert_eq!(back, Ok(value));
        }

        let quest = eval(
            "({reward: 3, id: 'q', get due() { return 1.5; }})",
            &mut context,
        );
        let value = ArgValue::from_js(&quest, &ty("Quest"), &types, &mut context).unwrap();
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
            let error = ArgValue::from_js(&js, &ty(ty_), &types, &mut context)
                .unwrap()
                .unwrap_err();
            assert!(
                error.to_string().starts_with(expected),
                "{code} {ty_}: {error}"
            );
        }

        let throwing = eval("({get a() { throw new Error('no'); }})", &mut context);
        assert!(ArgValue::from_js(&throwing, &ty("map<integer>"), &types, &mut context).is_err());

        let object: IndexMap<String, ArgValue> =
            [("list".to_owned(), vec![ArgValue::from(1)].into())].into();
        let js = ArgValue::from(object).to_js(&mut context).unwrap();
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

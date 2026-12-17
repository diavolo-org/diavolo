//! Values of dialogue args.

use dialogue::ParamType;

use boa_engine::{JsValue, js_string};
use std::fmt;

/// The value of an arg: one of the four types an arg can be declared with ([`ParamType`]).
///
/// An arg always holds the variant of its declared type: an `integer` arg an
/// [`ArgValue::Integer`], a `number` arg an [`ArgValue::Number`] (even for a whole number such
/// as `1`), and so on. Integers are safe integers (`Number.MAX_SAFE_INTEGER` at most, in
/// absolute value), and numbers are finite, since both are JavaScript numbers in the dialogue.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgValue {
    String(String),
    Integer(i64),
    Number(f64),
    Bool(bool),
}

impl ArgValue {
    /// The type this value belongs to.
    pub fn arg_type(&self) -> ParamType {
        match self {
            ArgValue::String(_) => ParamType::String,
            ArgValue::Integer(_) => ParamType::Integer,
            ArgValue::Number(_) => ParamType::Number,
            ArgValue::Bool(_) => ParamType::Bool,
        }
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

    /// Converts this value to the variant of `ty`: an integer is also a number, and a whole
    /// number is also an integer. On mismatch, returns the expected type's description.
    pub(crate) fn coerce(self, ty: ParamType) -> Result<ArgValue, &'static str> {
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

    /// A JSON scalar as a value, or `None` for `null`, arrays and objects.
    pub(crate) fn from_json(value: &serde_json::Value) -> Option<ArgValue> {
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

    pub(crate) fn to_json(&self) -> serde_json::Value {
        match self {
            ArgValue::String(s) => s.as_str().into(),
            ArgValue::Integer(n) => (*n).into(),
            // Finite, as every number of an arg is.
            ArgValue::Number(n) => (*n).into(),
            ArgValue::Bool(b) => (*b).into(),
        }
    }

    /// A JS string, number or boolean as a value, or `None` for any other JS value.
    pub(crate) fn from_js(value: &JsValue) -> Option<ArgValue> {
        if let Some(s) = value.as_string() {
            Some(ArgValue::String(s.to_std_string_escaped()))
        } else if let Some(n) = value.as_number() {
            Some(ArgValue::Number(n))
        } else {
            value.as_boolean().map(ArgValue::Bool)
        }
    }

    pub(crate) fn to_js(&self) -> JsValue {
        match self {
            ArgValue::String(s) => js_string!(s.as_str()).into(),
            ArgValue::Integer(n) => (*n).into(),
            ArgValue::Number(n) => (*n).into(),
            ArgValue::Bool(b) => (*b).into(),
        }
    }
}

/// How a value of `ty` is described in error messages ("expects a safe integer").
pub(crate) fn expected(ty: ParamType) -> &'static str {
    match ty {
        ParamType::String => "a string",
        ParamType::Integer => "a safe integer",
        ParamType::Number => "a finite number",
        ParamType::Bool => "a boolean",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_coerced_to_the_declared_type() {
        assert_eq!(
            ArgValue::from(1).coerce(ParamType::Number),
            Ok(ArgValue::Number(1.0))
        );
        assert_eq!(
            ArgValue::from(2.0).coerce(ParamType::Integer),
            Ok(ArgValue::Integer(2))
        );
        assert_eq!(
            ArgValue::from(1.5).coerce(ParamType::Integer),
            Err("a safe integer")
        );
        assert_eq!(
            ArgValue::from(i64::MAX).coerce(ParamType::Integer),
            Err("a safe integer")
        );
        assert_eq!(
            ArgValue::from(f64::INFINITY).coerce(ParamType::Number),
            Err("a finite number")
        );
        assert_eq!(
            ArgValue::from("1").coerce(ParamType::Integer),
            Err("a safe integer")
        );
        assert_eq!(ArgValue::from(1).coerce(ParamType::String), Err("a string"));
        assert_eq!(
            ArgValue::from(true).coerce(ParamType::Bool),
            Ok(ArgValue::Bool(true))
        );
    }

    #[test]
    fn displays_as_json() {
        assert_eq!(ArgValue::from("a \"b\"").to_string(), r#""a \"b\"""#);
        assert_eq!(ArgValue::from(3).to_string(), "3");
        assert_eq!(ArgValue::from(0.5).to_string(), "0.5");
        assert_eq!(ArgValue::from(false).to_string(), "false");
    }

    #[test]
    fn json_and_js_values_convert() {
        for value in [
            ArgValue::from("s"),
            ArgValue::from(-4),
            ArgValue::from(2.5),
            ArgValue::from(true),
        ] {
            assert_eq!(ArgValue::from_json(&value.to_json()), Some(value.clone()));
        }
        assert_eq!(ArgValue::from_json(&serde_json::Value::Null), None);
        assert_eq!(ArgValue::from_json(&serde_json::json!([1])), None);

        assert_eq!(
            ArgValue::from_js(&ArgValue::from(3).to_js()),
            Some(ArgValue::Number(3.0))
        );
        assert_eq!(ArgValue::from_js(&JsValue::undefined()), None);
    }
}

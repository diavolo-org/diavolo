use super::super::{JsExpression, ParseJsCodeError};
use crate::dialogue::de::strict::not_null;

use serde::{Deserialize, Serialize, de};

/// A `return` line: ends the current node and gives its expression's value to the `call`
/// line that called it, which keeps it as `returned` (`lines.<call line id>.returned`).
///
/// Besides a string, the value may be written as a number, a boolean or `null`, which are
/// read as the expression that gives them (`null` as `undefined`, which is what reaching the
/// end of a node returns), and are written back the same way.
///
/// It reads and writes the value of the `return` key; [`Line`](crate::Line) reads and writes
/// the key.
#[derive(Debug, PartialEq, Clone)]
pub struct Return {
    pub expression: JsExpression,
}

impl Serialize for Return {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serialize_expression(&self.expression, serializer)
    }
}

fn serialize_expression<S>(expression: &JsExpression, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match expression.as_str() {
        "undefined" => serializer.serialize_unit(),
        "null" => serializer.serialize_none(),
        "true" => serializer.serialize_bool(true),
        "false" => serializer.serialize_bool(false),
        s => match s.parse::<f64>() {
            Ok(n) => serializer.serialize_f64(n),
            Err(_) => serializer.serialize_str(s),
        },
    }
}

/// Reads the expression of a line that has to give a value, such as one of `set`:
/// written as the value of `return` is, but for `null`, which would give none.
pub(super) fn deserialize_value<'de, D>(deserializer: D) -> Result<JsExpression, D::Error>
where
    D: serde::Deserializer<'de>,
{
    not_null::<_, Return>(deserializer).map(|value| value.expression)
}

/// Reads the expression of a `compute` line: as [`deserialize_value`], but it may read a random
/// number or the real time.
pub(super) fn deserialize_compute<'de, D>(deserializer: D) -> Result<JsExpression, D::Error>
where
    D: serde::Deserializer<'de>,
{
    not_null::<_, ComputeExpression>(deserializer).map(|value| value.0)
}

/// Writes an expression as [`deserialize_value`] reads it.
pub(super) fn serialize_value<S>(
    expression: &JsExpression,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match expression.as_str() {
        source @ ("undefined" | "null") => serializer.serialize_str(source),
        _ => serialize_expression(expression, serializer),
    }
}

impl<'de> Deserialize<'de> for Return {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer
            .deserialize_any(ExpressionVisitor(JsExpression::try_from))
            .map(|expression| Return { expression })
    }
}

/// The expression of a `compute` line, written as that of a [`Return`] is.
struct ComputeExpression(JsExpression);

impl<'de> Deserialize<'de> for ComputeExpression {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer
            .deserialize_any(ExpressionVisitor(JsExpression::for_compute))
            .map(Self)
    }
}

/// Reads the value of a [`Return`], and makes an expression of its source with the function it
/// holds.
///
/// A visitor rather than `#[serde(untagged)]`, which would report only that no variant matched,
/// not what was expected.
struct ExpressionVisitor(fn(String) -> Result<JsExpression, ParseJsCodeError>);

impl ExpressionVisitor {
    fn expression<E: de::Error>(self, source: String) -> Result<JsExpression, E> {
        (self.0)(source).map_err(E::custom)
    }
}

impl<'de> de::Visitor<'de> for ExpressionVisitor {
    type Value = JsExpression;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a string to evaluate, a number, a boolean or null")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        self.expression(v.to_owned())
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        self.expression(v)
    }

    // Numbers go through `f64`, as they did when this was an untagged enum.
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        self.visit_f64(v as f64)
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        self.visit_f64(v as f64)
    }

    /// As JavaScript writes the number: Rust writes infinity as `inf`, which JavaScript
    /// would read as a variable. (`NaN` is written alike.)
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        let source = match v {
            f64::INFINITY => "Infinity".to_owned(),
            f64::NEG_INFINITY => "-Infinity".to_owned(),
            v => v.to_string(),
        };
        self.expression(source)
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        self.expression(v.to_string())
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.expression("undefined".to_owned())
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.visit_unit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(yaml: &str) -> Result<Return, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    #[test]
    fn deserialize() {
        for (yaml, expected) in [
            ("x + 1", "x + 1"),
            ("1", "1"),
            ("-2", "-2"),
            ("1.5", "1.5"),
            ("true", "true"),
            ("null", "undefined"),
        ] {
            assert_eq!(value(yaml).unwrap().expression.as_str(), expected, "{yaml}");
        }
    }

    #[test]
    fn errors_say_why() {
        for (yaml, expected) in [
            (
                "[1]",
                "expected a string to evaluate, a number, a boolean or null",
            ),
            (
                "a: 1\n",
                "expected a string to evaluate, a number, a boolean or null",
            ),
            ("''", "JavaScript code must not be empty"),
            ("' '", "JavaScript code must not be empty"),
        ] {
            let error = value(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml:?}: {error}");
        }
    }
}

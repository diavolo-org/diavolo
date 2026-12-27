use super::super::JsExpression;
use super::r#return::{deserialize_compute, serialize_value};

use serde::{Deserialize, Serialize};

/// A `compute` line: evaluates its expression and keeps the value as `value`
/// (`lines.<id>.value`), then goes on to the next line. The line must have an `id`, as a value
/// that nothing can name is of no use.
///
/// It is written as the value of `return` is, but for `null`, and is the only line whose
/// expression may read a random number or the real time (see [`JsExpression::for_compute`]).
///
/// It reads and writes the value of the `compute` key; [`Line`](crate::Line) reads and writes
/// the key.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Compute {
    #[serde(
        serialize_with = "serialize_value",
        deserialize_with = "deserialize_compute"
    )]
    pub expression: JsExpression,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_round_trip() {
        for (yaml, source) in [
            ("gold * 2\n", "gold * 2"),
            ("true\n", "true"),
            ("1.5\n", "1.5"),
            ("Math.random()\n", "Math.random()"),
            ("undefined\n", "undefined"),
            ("'null'\n", "null"),
        ] {
            let compute: Compute = serde_yaml::from_str(yaml).unwrap();
            assert_eq!(compute.expression.as_str(), source, "{yaml}");
            assert_eq!(serde_yaml::to_string(&compute).unwrap(), yaml);
        }
    }

    #[test]
    fn what_gives_no_value_is_rejected() {
        for (yaml, expected) in [
            ("''", "must not be empty"),
            ("~", "must have a value"),
            ("[1]", "expected a string to evaluate"),
            ("let a = 1; a", "syntax error"),
            ("n += 1", "cannot assign"),
        ] {
            let error = serde_yaml::from_str::<Compute>(yaml)
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{yaml:?}: {error}");
        }
    }
}

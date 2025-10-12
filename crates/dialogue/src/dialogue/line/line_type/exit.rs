use super::super::JsExpression;

use serde::{Deserialize, Serialize, de};

/// An `exit` line: ends the whole dialogue with an exit code.
///
/// It reads and writes the value of the `exit` key; [`Line`](crate::Line) reads and writes
/// the key.
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Exit {
    pub value: ExitValue,
}

/// The exit code of an `exit` line, as written in the dialogue file.
#[derive(Debug, PartialEq, Clone, Serialize)]
#[serde(untagged)]
pub enum ExitValue {
    /// Written as a string: evaluated when the line runs. Its value must be a number that is
    /// an integer from 0 to 255, or running the line is an error.
    Expression(JsExpression),
    /// Written as a number: checked to be from 0 to 255 when the dialogue is read.
    ExitCode(u8),
}

/// Written by hand rather than with `#[serde(untagged)]`, which drops why each variant failed
/// and reports only that none matched: `exit: 300` would not say that 300 is out of range.
impl<'de> Deserialize<'de> for ExitValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;

        impl Visitor {
            fn out_of_range<E: de::Error>(value: impl std::fmt::Display) -> E {
                E::custom(format!(
                    "an exit code must be an integer from 0 to 255, but it is {value}"
                ))
            }
        }

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = ExitValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an exit code from 0 to 255, or a string to evaluate")
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                u8::try_from(v)
                    .map(ExitValue::ExitCode)
                    .map_err(|_| Self::out_of_range(v))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                u8::try_from(v)
                    .map(ExitValue::ExitCode)
                    .map_err(|_| Self::out_of_range(v))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                // `{v:?}` keeps the decimal point: `Display` writes 1.0 as `1`, which would
                // read as an integer being rejected.
                Err(Self::out_of_range(format!("{v:?}")))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                self.visit_string(v.to_owned())
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                JsExpression::try_from(v)
                    .map(ExitValue::Expression)
                    .map_err(E::custom)
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(yaml: &str) -> Result<ExitValue, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    #[test]
    fn deserialize() {
        assert_eq!(value("0").unwrap(), ExitValue::ExitCode(0));
        assert_eq!(value("255").unwrap(), ExitValue::ExitCode(255));
        assert_eq!(
            value("'0'").unwrap(),
            ExitValue::Expression("0".parse().unwrap())
        );
        assert_eq!(
            value("'true ? 0 : 1'").unwrap(),
            ExitValue::Expression("true ? 0 : 1".parse().unwrap())
        );
    }

    #[test]
    fn errors_say_why() {
        for (yaml, expected) in [
            ("300", "from 0 to 255, but it is 300"),
            ("-1", "from 0 to 255, but it is -1"),
            ("1.5", "from 0 to 255, but it is 1.5"),
            ("1.0", "from 0 to 255, but it is 1.0"),
            ("''", "JavaScript code must not be empty"),
            ("'  '", "JavaScript code must not be empty"),
            (
                "true",
                "expected an exit code from 0 to 255, or a string to evaluate",
            ),
            (
                "[0]",
                "expected an exit code from 0 to 255, or a string to evaluate",
            ),
        ] {
            let error = value(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }
}

use super::{JsExpression, ParseJsCodeError};

use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// The condition of a line, given by `if` in a dialogue file.
///
/// It is a JavaScript expression, evaluated just before the line runs, with the same globals
/// as any other expression (`lines`, `self`, `prev`, `next` and the dialogue's params). The line runs when
/// it evaluates to `true` and is skipped when it evaluates to `false`. Any other value,
/// even a truthy or falsy one such as `1`, `""` or `undefined`, is an error.
///
/// It is a [`JsExpression`], so it is never empty or blank, and is one valid JavaScript
/// expression.
#[derive(Debug, PartialEq, Eq, Clone, Serialize)]
#[serde(transparent)]
pub struct LineIf(JsExpression);

/// Why a string cannot be a [`LineIf`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseLineIfError {
    #[error("if must not be empty")]
    Empty,
    /// It is not a valid expression, for any reason but being empty.
    #[error("if: {0}")]
    Expression(ParseJsCodeError),
}

impl TryFrom<String> for LineIf {
    type Error = ParseLineIfError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        JsExpression::try_from(s)
            .map(LineIf)
            .map_err(|error| match error {
                ParseJsCodeError::Empty => ParseLineIfError::Empty,
                error => ParseLineIfError::Expression(error),
            })
    }
}

impl FromStr for LineIf {
    type Err = ParseLineIfError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

impl<'de> Deserialize<'de> for LineIf {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        crate::dialogue::de::strict::string(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl LineIf {
    pub fn expression(&self) -> &JsExpression {
        &self.0
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl std::fmt::Display for LineIf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl AsRef<str> for LineIf {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_are_accepted() {
        for expr in ["true", "prev.rejected", " x > 1 ", "a &&\nb"] {
            let line_if: LineIf = expr.parse().unwrap_or_else(|e| panic!("{expr:?}: {e}"));
            assert_eq!(line_if.as_str(), expr);
        }
    }

    #[test]
    fn empty_and_blank_expressions_are_rejected() {
        for expr in ["", " ", "\t", "\n  \n"] {
            assert_eq!(
                expr.parse::<LineIf>(),
                Err(ParseLineIfError::Empty),
                "{expr:?}"
            );
        }
    }

    #[test]
    fn invalid_expressions_say_why() {
        for (expr, expected) in [
            ("a &&", "if: JavaScript syntax error"),
            ("1); (2", "if: it is not a single expression"),
            ("x === '\u{202E}'", "if: JavaScript code holds U+202E"),
        ] {
            let error = expr.parse::<LineIf>().unwrap_err().to_string();
            assert!(error.starts_with(expected), "{expr:?}: {error}");
        }
    }

    #[test]
    fn deserializing_checks_the_expression() {
        let line_if: LineIf = serde_yaml::from_str("prev.rejected").unwrap();
        assert_eq!(line_if.as_str(), "prev.rejected");
        assert_eq!(serde_yaml::to_string(&line_if).unwrap(), "prev.rejected\n");

        let error = serde_yaml::from_str::<LineIf>("''").unwrap_err();
        assert!(error.to_string().contains("must not be empty"), "{error}");
        let error = serde_yaml::from_str::<LineIf>("'   '").unwrap_err();
        assert!(error.to_string().contains("must not be empty"), "{error}");
    }
}

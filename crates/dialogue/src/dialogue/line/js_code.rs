use crate::dialogue::hidden_char::{HiddenChar, find_written, is_bidi_control};
use crate::dialogue::js::forbidden::{ForbiddenJs, Reads, find_forbidden};
use crate::dialogue::js::parse::{end_position, error_message, parse_script};
use crate::dialogue::name::is_blank;

use boa_ast::{Statement, StatementListItem};

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

/// Why a string cannot be a [`JsExpression`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseJsCodeError {
    #[error("JavaScript code must not be empty")]
    Empty,
    /// It holds a bidirectional control as written, which can make the code look other than
    /// it is (Trojan Source). In a string, it can be written as an escape instead.
    #[error(
        "JavaScript code holds {found} as written, which can make the code look other than it is: \
         in a string, write it as {}",
        .found.escape()
    )]
    InvisibleChar { found: HiddenChar },
    /// It is not valid JavaScript. The position is in the code as written.
    #[error("JavaScript syntax error: {0}")]
    Syntax(String),
    /// It is valid JavaScript, but not one expression where one belongs: `a; b`, `let a = 1`,
    /// or code that closes the parentheses it is evaluated in, such as `1); (2`.
    #[error("it is not a single expression (statements such as `a; b` are not allowed here)")]
    NotOneExpression,
    /// It is a valid expression, but does more than give a value. The position is in the code
    /// as written.
    #[error("{found} (at line {line}, column {column})")]
    Forbidden {
        found: ForbiddenJs,
        line: u32,
        column: u32,
    },
}

/// A JavaScript expression, whose value a line uses.
///
/// It is one expression, evaluated as one: `{a: 1}` is an object, not a block, and statements
/// such as `let a = 1; a` are an error. It only gives a value: it may not assign, `delete` or
/// hold statements in a function (see [`ForbiddenJs`]). Neither may it read a random number or
/// the real time, unless it is made for a `compute` line, with [`JsExpression::for_compute`].
///
/// It is never empty or blank, holds no bidirectional control as written, and is parsed with
/// Boa when it is made, as the engine will run it.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Serialize)]
#[serde(transparent)]
pub struct JsExpression(String);

impl TryFrom<String> for JsExpression {
    type Error = ParseJsCodeError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(s, Reads::Stable)
    }
}

impl FromStr for JsExpression {
    type Err = ParseJsCodeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

/// Reads a string only: a line that takes other values as well, such as `return: 1`, turns
/// them into code itself.
impl<'de> Deserialize<'de> for JsExpression {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        crate::dialogue::de::strict::string(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl Deref for JsExpression {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<str> for JsExpression {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for JsExpression {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl JsExpression {
    /// An expression for a `compute` line, the only one that may read a random number
    /// (`Math.random()`) or the real time (`realtime.now()`): it reads them once, and keeps the
    /// value. In any other line, reading them is an error when the line runs.
    pub fn for_compute(source: impl Into<String>) -> Result<Self, ParseJsCodeError> {
        Self::parse(source.into(), Reads::Anything)
    }

    fn parse(source: String, reads: Reads) -> Result<Self, ParseJsCodeError> {
        if is_blank(&source) {
            Err(ParseJsCodeError::Empty)
        } else if let Some(found) = find_written(&source, is_bidi_control) {
            Err(ParseJsCodeError::InvisibleChar { found })
        } else {
            check_expression(&source, reads)?;
            Ok(JsExpression(source))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The source that evaluates the expression as one: in parentheses, each on a line of
    /// its own so that a `//` comment at the end of the expression does not hide the `)`.
    pub fn source(&self) -> String {
        expression_source(&self.0)
    }
}

fn expression_source(expression: &str) -> String {
    format!("(\n{expression}\n)")
}

/// Checks that `expression` parses as one expression, in the parentheses it is evaluated in, and
/// that it only gives a value.
fn check_expression(expression: &str, reads: Reads) -> Result<(), ParseJsCodeError> {
    let lines = end_position(expression).line_number();
    let (script, interner) = parse_script(&expression_source(expression)).map_err(|error| {
        // The expression is on lines 2 to `lines + 1`. Boa finds most code that ends too soon
        // only at the closing parenthesis, after them.
        ParseJsCodeError::Syntax(error_message(&error, |line, column| {
            (2..=lines + 1).contains(&line).then(|| (line - 1, column))
        }))
    })?;
    // Code that closes the parentheses itself, such as `1); (2`, parses as more than one
    // statement.
    match &**script.statements() {
        [StatementListItem::Statement(statement)]
            if matches!(**statement, Statement::Expression(_)) => {}
        _ => return Err(ParseJsCodeError::NotOneExpression),
    }
    match find_forbidden(script.statements(), &interner, reads) {
        // The first line is that of the opening parenthesis.
        Some((found, at)) => Err(ParseJsCodeError::Forbidden {
            found,
            line: at.line_number() - 1,
            column: at.column_number(),
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_kept_as_written() {
        for source in ["true", "prev.rejected", " x > 1 ", "a &&\nb", "3 // three"] {
            assert_eq!(source.parse::<JsExpression>().unwrap().as_str(), source);
        }
    }

    #[test]
    fn expressions_are_one_expression() {
        assert!("{a: 1}.a === 1".parse::<JsExpression>().is_ok());
        assert!("(a, b)".parse::<JsExpression>().is_ok());
        for source in ["1); (2", "1);\n(2"] {
            assert_eq!(
                source.parse::<JsExpression>(),
                Err(ParseJsCodeError::NotOneExpression),
                "{source:?}"
            );
        }
        // Statements do not parse inside the parentheses at all.
        for source in ["a; b", "let a = 1; a", "if (a) b"] {
            assert!(
                matches!(
                    source.parse::<JsExpression>(),
                    Err(ParseJsCodeError::Syntax(_))
                ),
                "{source:?}"
            );
        }
    }

    #[test]
    fn expressions_only_give_a_value() {
        assert_eq!(
            "a &&\n  (gold -= 1)".parse::<JsExpression>(),
            Err(ParseJsCodeError::Forbidden {
                found: ForbiddenJs::Assignment,
                line: 2,
                column: 4,
            })
        );
        let error = "delete bag.herb".parse::<JsExpression>().unwrap_err();
        assert_eq!(
            error.to_string(),
            "an expression cannot `delete`: give the param a new value with a `set` line \
             (at line 1, column 1)"
        );
    }

    #[test]
    fn syntax_errors_are_found_when_parsed() {
        for source in ["a &&", "x =", "f(", "'unclosed", "a b"] {
            assert!(
                matches!(
                    source.parse::<JsExpression>(),
                    Err(ParseJsCodeError::Syntax(_))
                ),
                "{source:?}"
            );
        }
    }

    #[test]
    fn syntax_error_positions_are_in_the_code_as_written() {
        let error = |source: &str| source.parse::<JsExpression>().unwrap_err().to_string();
        assert!(
            error("a b").ends_with("at line 1, column 3"),
            "{}",
            error("a b")
        );
        assert!(
            error("a +\n  b c").ends_with("at line 2, column 5"),
            "{}",
            error("a +\n  b c")
        );
        assert!(error("a &&").ends_with("at the end"), "{}", error("a &&"));
    }

    #[test]
    fn the_source_of_an_expression_evaluates_it_as_one() {
        let expression: JsExpression = "3 // three".parse().unwrap();
        assert_eq!(expression.source(), "(\n3 // three\n)");
    }

    #[test]
    fn empty_and_blank_code_is_rejected() {
        for source in ["", " ", "\t", "\n  \n"] {
            assert_eq!(
                source.parse::<JsExpression>(),
                Err(ParseJsCodeError::Empty),
                "{source:?}"
            );
        }
    }

    #[test]
    fn written_bidi_controls_are_rejected() {
        // The classic Trojan Source: the comment's override hides that `admin` is compared
        // with a string other than the one shown.
        let source = "role === \"user\u{202E} \u{2066}// admin\u{2069}\u{2066}\"";
        let error = source.parse::<JsExpression>().unwrap_err();
        assert_eq!(
            error,
            ParseJsCodeError::InvisibleChar {
                found: HiddenChar {
                    char: '\u{202E}',
                    at: Some((1, 15)),
                },
            }
        );
        assert!(
            error
                .to_string()
                .ends_with("in a string, write it as \\u202E"),
            "{error}"
        );

        // Written as escapes, or as marks, they are code like any other.
        for source in [r"'\u202E' + name", "'a\u{200F}b'"] {
            assert!(source.parse::<JsExpression>().is_ok(), "{source:?}");
        }
    }

    #[test]
    fn deserializing_checks_the_code() {
        let expression: JsExpression = serde_yaml::from_str("x + 1").unwrap();
        assert_eq!(serde_yaml::to_string(&expression).unwrap(), "x + 1\n");

        for yaml in ["''", "'   '"] {
            let error = serde_yaml::from_str::<JsExpression>(yaml).unwrap_err();
            assert!(error.to_string().contains("must not be empty"), "{error}");
        }
    }
}

use crate::dialogue::hidden_char::{HiddenChar, find_written, is_bidi_control};
use crate::dialogue::js::parse::{end_position, error_message, parse_script};
use crate::dialogue::name::is_blank;

use boa_ast::{Statement, StatementListItem};

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

/// Why a string cannot be a [`JsExpression`] or a [`JsScript`].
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
}

/// Defines a newtype over JavaScript source text that rejects an empty or blank string, one
/// that holds a bidirectional control as written, and one that `$check` finds is not valid
/// JavaScript of its kind. The code is parsed with Boa, as the engine will run it.
macro_rules! js_code {
    ($(#[$meta:meta])* $name:ident, check = $check:expr) => {
        $(#[$meta])*
        #[derive(Debug, PartialEq, Eq, Hash, Clone, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = ParseJsCodeError;

            fn try_from(s: String) -> Result<Self, Self::Error> {
                if is_blank(&s) {
                    Err(ParseJsCodeError::Empty)
                } else if let Some(found) = find_written(&s, is_bidi_control) {
                    Err(ParseJsCodeError::InvisibleChar { found })
                } else {
                    $check(&s)?;
                    Ok($name(s))
                }
            }
        }

        impl FromStr for $name {
            type Err = ParseJsCodeError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                s.to_owned().try_into()
            }
        }

        /// Reads a string only: a line that takes other values as well, such as
        /// `return: 1`, turns them into code itself.
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                crate::dialogue::de::strict::string(deserializer)?
                    .try_into()
                    .map_err(serde::de::Error::custom)
            }
        }

        impl Deref for $name {
            type Target = str;

            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

js_code! {
    /// A JavaScript expression, whose value a line uses: `if`, `return` and `exit`.
    ///
    /// It is one expression, evaluated as one: `{a: 1}` is an object, not a block, and
    /// statements such as `let a = 1; a` are an error.
    JsExpression,
    check = check_expression
}

impl JsExpression {
    /// The source that evaluates the expression as one: in parentheses, each on a line of
    /// its own so that a `//` comment at the end of the expression does not hide the `)`.
    pub fn source(&self) -> String {
        expression_source(&self.0)
    }
}

js_code! {
    /// A JavaScript script, run for its effects: `eval`. It may hold any statements, such as
    /// `gold -= 30; bought = true`.
    JsScript,
    check = check_script
}

fn expression_source(expression: &str) -> String {
    format!("(\n{expression}\n)")
}

/// Checks that `expression` parses as one expression, in the parentheses it is evaluated in.
fn check_expression(expression: &str) -> Result<(), ParseJsCodeError> {
    let lines = end_position(expression).line_number();
    let (script, _) = parse_script(&expression_source(expression)).map_err(|error| {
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
            if matches!(**statement, Statement::Expression(_)) =>
        {
            Ok(())
        }
        _ => Err(ParseJsCodeError::NotOneExpression),
    }
}

/// Checks that `script` parses as a script.
fn check_script(script: &str) -> Result<(), ParseJsCodeError> {
    parse_script(script).map(|_| ()).map_err(|error| {
        ParseJsCodeError::Syntax(error_message(&error, |line, column| Some((line, column))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_kept_as_written() {
        for source in ["true", "prev.rejected", " x > 1 ", "a &&\nb", "3 // three"] {
            assert_eq!(source.parse::<JsExpression>().unwrap().as_str(), source);
            assert_eq!(source.parse::<JsScript>().unwrap().as_str(), source);
        }
        let script = "x = 1; y = 2";
        assert_eq!(script.parse::<JsScript>().unwrap().as_str(), script);
    }

    #[test]
    fn expressions_are_one_expression() {
        assert!("{a: 1}.a === 1".parse::<JsExpression>().is_ok());
        assert!("(a, b)".parse::<JsExpression>().is_ok());
        assert!("x = 1, y = 2".parse::<JsExpression>().is_ok());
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
            assert!(source.parse::<JsScript>().is_ok(), "{source:?}");
        }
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
            assert!(
                matches!(source.parse::<JsScript>(), Err(ParseJsCodeError::Syntax(_))),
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

        let error = "x = 1;\ny = = 2"
            .parse::<JsScript>()
            .unwrap_err()
            .to_string();
        assert!(error.ends_with("at line 2, column 5"), "{error}");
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
            assert_eq!(
                source.parse::<JsScript>(),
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
        assert!("x = 1 // \u{2067}".parse::<JsScript>().is_err());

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
            let error = serde_yaml::from_str::<JsScript>(yaml).unwrap_err();
            assert!(error.to_string().contains("must not be empty"), "{error}");
        }
    }
}

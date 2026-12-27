use crate::dialogue::hidden_char::{
    HiddenChar, find_escaped, find_written, is_forbidden_control, is_invisible_format,
};

use crate::dialogue::js::forbidden::{ForbiddenJs, Reads, find_forbidden};
use crate::dialogue::js::parse::{end_position, error_message, parse_script};

use boa_ast::expression::Expression;
use boa_ast::expression::literal::TemplateElement;
use boa_ast::{Position, Spanned, Statement, StatementListItem};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::str::FromStr;

/// A piece of dialogue text, such as a message or a template, as written in the dialogue file.
///
/// A text is the body of a JavaScript template literal: what would go between the backticks.
/// It is parsed as one when it is made, so a text that is not a valid template literal, or
/// that would end the literal early (an unescaped `` ` ``), is never made. A text with no
/// `${...}` is a [`Text::Literal`]: its escapes are resolved when it is parsed, and it needs no
/// JavaScript to show. One with `${...}` is a [`Text::Template`], evaluated when it is shown.
///
/// It may be empty. It keeps the text as written, which is what it serializes to.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub enum Text {
    /// A text with no `${...}`.
    Literal(LiteralText),
    /// A text with at least one `${...}`.
    Template(TemplateText),
}

/// A [`Text`] with no `${...}`: its value is known without running any JavaScript.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Default)]
pub struct LiteralText {
    raw: String,
    value: String,
}

/// A [`Text`] with at least one `${...}`, checked to be a valid template literal.
///
/// Evaluate it by running `` `{raw}` `` as JavaScript, with [`TemplateText::source`].
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub struct TemplateText(String);

/// Why a string cannot be a [`Text`] or a [`TemplateText`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseTextError {
    /// It is not the body of a valid template literal, such as one with a bad escape
    /// (`\x4`), a `\` at the end, or a `${` that is not closed.
    #[error("'{text}' is not a valid template literal: {reason}")]
    Syntax { text: String, reason: String },
    /// It parses, but not as one template literal: a `` ` `` outside `${...}` ended it early.
    #[error("'{0}' ends the template literal early: write a backtick outside `${{...}}` as \\`")]
    EndsEarly(String),
    /// Its value would hold a lone surrogate (such as `\uD800`), which a Rust string cannot.
    #[error("'{0}' holds a lone surrogate, which a text cannot hold")]
    LoneSurrogate(String),
    /// A [`TemplateText`] was asked for, but the text has no `${...}`.
    #[error("'{0}' is not a template: it has no `${{...}}`")]
    NotTemplate(String),
    /// It holds a control character other than tab and line feed, as written or, in a text
    /// with no `${...}`, from an escape (`\0`).
    #[error(
        "'{}' holds {found}: a text may hold no control character but tab and line feed",
        .text.escape_debug()
    )]
    ControlChar { text: String, found: HiddenChar },
    /// It holds, as written, a character that shows as nothing: a bidirectional control or
    /// U+FEFF. Written as an escape (`\u2067`), it is allowed.
    #[error(
        "'{}' holds {found} as written, which cannot be seen: write it as {}",
        .text.escape_debug(),
        .found.escape()
    )]
    InvisibleChar { text: String, found: HiddenChar },
    /// A `${...}` does more than give a value. The position is in the text as written.
    #[error("'{text}': {found} (at line {line}, column {column})")]
    Forbidden {
        text: String,
        found: ForbiddenJs,
        line: u32,
        column: u32,
    },
}

impl Text {
    /// Parses `raw`, the body of a template literal, as written in a dialogue file.
    pub fn parse(raw: impl Into<String>) -> Result<Self, ParseTextError> {
        let raw = raw.into();
        if let Some(found) = find_written(&raw, is_forbidden_control) {
            return Err(ParseTextError::ControlChar { text: raw, found });
        }
        if let Some(found) = find_written(&raw, is_invisible_format) {
            return Err(ParseTextError::InvisibleChar { text: raw, found });
        }

        let source = format!("`{raw}`");
        let (script, interner) = match parse_script(&source) {
            Ok(parsed) => parsed,
            Err(error) => {
                // Boa counts the opening backtick as the first column of the first line.
                let raw_end = end_position(&raw);
                let raw_end = (raw_end.line_number(), raw_end.column_number());
                let mut reason = error_message(&error, |line, column| {
                    let column = if line == 1 {
                        column.saturating_sub(1).max(1)
                    } else {
                        column
                    };
                    ((line, column) < raw_end).then_some((line, column))
                });
                // The likeliest cause, and Boa's message about it is far from it.
                if raw.contains('`') {
                    reason.push_str(" (a backtick outside `${...}` must be written as \\`)");
                }
                return Err(ParseTextError::Syntax { text: raw, reason });
            }
        };

        // A text such as ``a` + `b`` or ``a`//`` closes the literal itself: it then parses as
        // more than a template literal, or as one that ends before the source does.
        let template = match &**script.statements() {
            [StatementListItem::Statement(statement)] => match &**statement {
                Statement::Expression(Expression::TemplateLiteral(template))
                    if template.span().start() == Position::new(1, 1)
                        && template.span().end() == end_position(&source) =>
                {
                    template
                }
                _ => return Err(ParseTextError::EndsEarly(raw)),
            },
            _ => return Err(ParseTextError::EndsEarly(raw)),
        };

        if let Some((found, at)) = find_forbidden(template, &interner, Reads::Stable) {
            let (line, column) = (at.line_number(), at.column_number());
            return Err(ParseTextError::Forbidden {
                text: raw,
                found,
                line,
                // The opening backtick is the first column of the first line.
                column: if line == 1 { column - 1 } else { column },
            });
        }

        match template.elements() {
            [TemplateElement::String(cooked)] => {
                let cooked = interner.resolve_expect(*cooked);
                let Ok(value) = String::from_utf16(cooked.utf16()) else {
                    return Err(ParseTextError::LoneSurrogate(raw));
                };
                // Bidirectional controls may come from escapes, as they are then seen where
                // they are written; control characters are not wanted in a text at all.
                if let Some(found) = find_escaped(&value, is_forbidden_control) {
                    return Err(ParseTextError::ControlChar { text: raw, found });
                }
                Ok(Text::Literal(LiteralText { raw, value }))
            }
            _ => Ok(Text::Template(TemplateText(raw))),
        }
    }

    /// The literal text whose value is `value`, such as for a text written by a program
    /// rather than by hand. It is escaped as needed so that it holds no `${...}` and no
    /// character that cannot be seen; a control character other than tab and line feed is
    /// an error, as in a text parsed.
    pub fn literal(value: impl Into<String>) -> Result<Self, ParseTextError> {
        let value = value.into();
        if let Some(found) = find_escaped(&value, is_forbidden_control) {
            return Err(ParseTextError::ControlChar { text: value, found });
        }
        Ok(Text::Literal(LiteralText {
            raw: escape(&value),
            value,
        }))
    }

    /// The text as written in the dialogue file.
    pub fn raw(&self) -> &str {
        match self {
            Text::Literal(literal) => literal.raw(),
            Text::Template(template) => template.raw(),
        }
    }

    /// The value of a [`Text::Literal`], or `None` for a template.
    pub fn as_literal(&self) -> Option<&str> {
        match self {
            Text::Literal(literal) => Some(literal.value()),
            Text::Template(_) => None,
        }
    }

    pub fn is_template(&self) -> bool {
        matches!(self, Text::Template(_))
    }
}

impl Default for Text {
    fn default() -> Self {
        Text::Literal(LiteralText::default())
    }
}

impl LiteralText {
    /// The text as written in the dialogue file, with its escapes.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// The text once its escapes are resolved: what is shown.
    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn into_value(self) -> String {
        self.value
    }
}

impl TemplateText {
    /// Parses `raw` as a [`Text`] that must be a template.
    pub fn parse(raw: impl Into<String>) -> Result<Self, ParseTextError> {
        match Text::parse(raw)? {
            Text::Template(template) => Ok(template),
            Text::Literal(literal) => Err(ParseTextError::NotTemplate(literal.raw)),
        }
    }

    /// The text as written in the dialogue file.
    pub fn raw(&self) -> &str {
        &self.0
    }

    /// The JavaScript source that evaluates this template: the text in backticks.
    pub fn source(&self) -> String {
        format!("`{}`", self.0)
    }
}

impl FromStr for Text {
    type Err = ParseTextError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Text::parse(s)
    }
}

impl TryFrom<String> for Text {
    type Error = ParseTextError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        Text::parse(s)
    }
}

impl FromStr for TemplateText {
    type Err = ParseTextError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        TemplateText::parse(s)
    }
}

impl From<TemplateText> for Text {
    fn from(template: TemplateText) -> Self {
        Text::Template(template)
    }
}

impl From<LiteralText> for Text {
    fn from(literal: LiteralText) -> Self {
        Text::Literal(literal)
    }
}

impl Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.raw())
    }
}

impl Display for TemplateText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.raw())
    }
}

impl Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.raw())
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Text::parse(crate::dialogue::de::strict::string(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

impl Serialize for TemplateText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.raw())
    }
}

impl<'de> Deserialize<'de> for TemplateText {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        TemplateText::parse(crate::dialogue::de::strict::string(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

/// The body of a template literal whose value is `value`, with no `${...}`.
fn escape(value: &str) -> String {
    let mut raw = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => raw.push_str(r"\\"),
            '`' => raw.push_str(r"\`"),
            '$' if chars.peek() == Some(&'{') => raw.push_str(r"\$"),
            c if is_invisible_format(c) => {
                raw.push_str(&HiddenChar { char: c, at: None }.escape());
            }
            c => raw.push(c),
        }
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    fn literal_value(raw: &str) -> String {
        match Text::parse(raw) {
            Ok(Text::Literal(literal)) => literal.into_value(),
            other => panic!("{raw:?} should be a literal, but is {other:?}"),
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "text in other scripts")]
    fn literals_resolve_escapes() {
        let cases = [
            ("", ""),
            ("hi", "hi"),
            ("こんにちは", "こんにちは"),
            ("$x and {y}", "$x and {y}"),
            (r"a\nb", "a\nb"),
            (r"a\`b", "a`b"),
            (r"\${x}", "${x}"),
            (r"$\{x}", "${x}"),
            (r"C:\\path", r"C:\path"),
            (r"\x41\u0042\u{43}", "ABC"),
            ("a\nb", "a\nb"),
        ];
        for (raw, value) in cases {
            assert_eq!(literal_value(raw), value, "{raw:?}");
        }
    }

    #[test]
    fn templates_are_kept_as_written() {
        for raw in [
            "hello ${name}",
            "${x}",
            "${`nested ${y}`}",
            "${'`'}",
            "${ {a: 1}.a }",
            "line1\n${x}\nline3",
            r"${x}\uD800",
        ] {
            match Text::parse(raw) {
                Ok(Text::Template(template)) => {
                    assert_eq!(template.raw(), raw);
                    assert_eq!(template.source(), format!("`{raw}`"));
                }
                other => panic!("{raw:?} should be a template, but is {other:?}"),
            }
        }
    }

    #[test]
    fn invalid_templates_are_rejected() {
        for raw in [
            "a`b", "a`/*", r"abc\", r"\x4", r"\u12", r"\01", r"\1", "${", "${x", "${}", "${1 +}",
        ] {
            assert!(
                matches!(Text::parse(raw), Err(ParseTextError::Syntax { .. })),
                "{raw:?}: {:?}",
                Text::parse(raw)
            );
        }
    }

    #[test]
    fn texts_that_close_the_literal_are_rejected() {
        for raw in [
            "a`//",
            "a`/**///",
            "a`;`",
            "a` + `",
            "a`.x`",
            "a`\n`",
            "${x}`//",
            "a\nb`//",
            "a\u{2028}b`//",
        ] {
            assert!(
                matches!(Text::parse(raw), Err(ParseTextError::EndsEarly(_))),
                "{raw:?}: {:?}",
                Text::parse(raw)
            );
        }
    }

    #[test]
    fn syntax_errors_with_a_backtick_give_a_hint() {
        let error = Text::parse("a`b").unwrap_err().to_string();
        assert!(error.contains(r"must be written as \`"), "{error}");
        let error = Text::parse("${x").unwrap_err().to_string();
        assert!(!error.contains("backtick"), "{error}");
    }

    #[test]
    fn lone_surrogates_are_rejected() {
        assert_eq!(
            Text::parse(r"\uD800"),
            Err(ParseTextError::LoneSurrogate(r"\uD800".into()))
        );
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "text in other scripts")]
    fn literal_escapes_its_value() {
        for value in [
            "",
            "hi",
            "${x}",
            "a`b",
            r"a\b\",
            "$",
            "{$}",
            "a\nb\tc",
            "日本",
            "a\u{202E}b\u{FEFF}",
        ] {
            let text = Text::literal(value).unwrap();
            assert_eq!(text.as_literal(), Some(value));
            assert_eq!(Text::parse(text.raw()), Ok(text), "{value:?}");
        }
        assert_eq!(Text::literal("a\u{202E}").unwrap().raw(), r"a\u202E");
    }

    #[test]
    fn literal_rejects_control_characters() {
        for value in ["a\0", "a\r\nb", "\u{1B}[31m", "\u{85}"] {
            assert!(
                matches!(
                    Text::literal(value),
                    Err(ParseTextError::ControlChar { .. })
                ),
                "{value:?}"
            );
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "text in other scripts")]
    fn written_control_characters_are_rejected() {
        for raw in [
            "a\0",
            "a\r\nb",
            "a\rb",
            "\u{7}",
            "a\u{7F}",
            "\u{85}",
            "${x}\u{1B}",
        ] {
            assert!(
                matches!(Text::parse(raw), Err(ParseTextError::ControlChar { .. })),
                "{raw:?}: {:?}",
                Text::parse(raw)
            );
        }
        for raw in ["a\tb", "a\nb", "a\u{2028}b", "👨\u{200D}👩", "葛\u{E0100}"] {
            assert!(Text::parse(raw).is_ok(), "{raw:?}");
        }
    }

    #[test]
    fn escaped_control_characters_are_rejected_in_literals() {
        for raw in [r"a\0", r"a\r", r"\x07", r"\u001B", r"\u{85}"] {
            assert!(
                matches!(
                    Text::parse(raw),
                    Err(ParseTextError::ControlChar {
                        found: HiddenChar { at: None, .. },
                        ..
                    })
                ),
                "{raw:?}: {:?}",
                Text::parse(raw)
            );
        }
        assert_eq!(literal_value(r"a\tb\nc"), "a\tb\nc");
    }

    #[test]
    fn written_bidi_controls_and_bom_are_rejected() {
        for raw in [
            "a\u{202E}b",
            "\u{2066}x\u{2069}",
            "${x /* \u{202E} */}",
            "${'\u{2067}'}",
            "\u{FEFF}hi",
        ] {
            assert!(
                matches!(Text::parse(raw), Err(ParseTextError::InvisibleChar { .. })),
                "{raw:?}: {:?}",
                Text::parse(raw)
            );
        }
        for raw in ["a\u{200E}b", "a\u{200F}b", "a\u{061C}b"] {
            assert!(Text::parse(raw).is_ok(), "{raw:?}");
        }
    }

    #[test]
    fn escaped_bidi_controls_are_allowed() {
        assert_eq!(literal_value(r"\u2067abc\u2069"), "\u{2067}abc\u{2069}");
        assert!(Text::parse(r"${'\u202E'}").unwrap().is_template());
    }

    #[test]
    fn hidden_character_errors_show_what_and_where() {
        let error = Text::parse("ab\nc\u{202E}d").unwrap_err().to_string();
        assert_eq!(
            error,
            r"'ab\nc\u{202e}d' holds U+202E (RIGHT-TO-LEFT OVERRIDE) at line 2, column 2 as written, which cannot be seen: write it as \u202E"
        );
        let error = Text::parse(r"a\0").unwrap_err().to_string();
        assert_eq!(
            error,
            r"'a\\0' holds U+0000 (NULL) from an escape: a text may hold no control character but tab and line feed"
        );
    }

    #[test]
    fn template_text_requires_a_substitution() {
        assert!(TemplateText::parse("${x}").is_ok());
        assert_eq!(
            TemplateText::parse("x"),
            Err(ParseTextError::NotTemplate("x".into()))
        );
    }

    #[test]
    fn serde_keeps_the_text_as_written() {
        for yaml in ["hello ${name}\n", "a\\nb\n", "hi\n"] {
            let text: Text = serde_yaml::from_str(yaml).unwrap();
            assert_eq!(serde_yaml::to_string(&text).unwrap(), yaml);
        }
        let text: Text = serde_yaml::from_str(r"'a\nb'").unwrap();
        assert_eq!(text.as_literal(), Some("a\nb"));
        assert!(serde_yaml::from_str::<Text>("'a`b'").is_err());
    }

    #[test]
    fn accepts_empty() {
        let text: Text = serde_yaml::from_str("''").unwrap();
        assert_eq!(text, Text::default());
        assert_eq!(text.as_literal(), Some(""));
    }

    #[test]
    fn display_shows_the_raw_text_and_respects_padding() {
        let text = Text::parse("hi").unwrap();
        assert_eq!(text.to_string(), "hi");
        assert_eq!(format!("{text:>4}"), "  hi");
        assert_eq!(Text::parse(r"a\n").unwrap().to_string(), r"a\n");
    }
}

//! Characters that cannot be seen where they are written, and that a dialogue file may not
//! hold as written: control characters, and the bidirectional controls that can make text,
//! or the JavaScript in it, look other than it is (Trojan Source, CVE-2021-42574).
//!
//! What may still be wanted, a bidirectional control in right-to-left text say, can be written
//! as an escape (`\u2067`), which is seen.

use std::fmt;

/// A character found where it may not be, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenChar {
    pub char: char,
    /// The line and column (both from 1, a column being one character) where it is written,
    /// or `None` if it is not written as is but comes from an escape.
    pub at: Option<(usize, usize)>,
}

impl HiddenChar {
    /// `\uXXXX`: how to write the character as an escape, in a template literal or a
    /// JavaScript string.
    pub fn escape(&self) -> String {
        format!("\\u{:04X}", u32::from(self.char))
    }

    fn name(&self) -> &'static str {
        match self.char {
            '\u{202A}' => "LEFT-TO-RIGHT EMBEDDING",
            '\u{202B}' => "RIGHT-TO-LEFT EMBEDDING",
            '\u{202C}' => "POP DIRECTIONAL FORMATTING",
            '\u{202D}' => "LEFT-TO-RIGHT OVERRIDE",
            '\u{202E}' => "RIGHT-TO-LEFT OVERRIDE",
            '\u{2066}' => "LEFT-TO-RIGHT ISOLATE",
            '\u{2067}' => "RIGHT-TO-LEFT ISOLATE",
            '\u{2068}' => "FIRST STRONG ISOLATE",
            '\u{2069}' => "POP DIRECTIONAL ISOLATE",
            '\u{FEFF}' => "ZERO WIDTH NO-BREAK SPACE",
            '\0' => "NULL",
            '\r' => "CARRIAGE RETURN",
            _ => "a control character",
        }
    }
}

impl fmt::Display for HiddenChar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "U+{:04X} ({})", u32::from(self.char), self.name())?;
        match self.at {
            Some((line, column)) => write!(f, " at line {line}, column {column}"),
            None => f.write_str(" from an escape"),
        }
    }
}

/// A control character a text may not hold: any but tab and line feed. A text's line breaks
/// are line feeds only, as a template literal turns a carriage return into one.
pub(crate) fn is_forbidden_control(c: char) -> bool {
    c.is_control() && c != '\t' && c != '\n'
}

/// A bidirectional embedding, override or isolate: the characters `rustc` warns about in
/// literals and comments. The marks (U+200E, U+200F, U+061C) are not among them: they are
/// common in right-to-left text, and cannot reorder text much.
pub(crate) fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A character that shows as nothing but is not a control: one written as is is wanted
/// nowhere, and could hide where text begins.
pub(crate) fn is_invisible_format(c: char) -> bool {
    is_bidi_control(c) || c == '\u{FEFF}'
}

/// The first character in `name` that a one-line name, written by a host rather than in a
/// dialogue file (such as an actor's name), may not hold: any control character (a tab or a
/// line break too, as such a name is one line), or one that shows as nothing
/// ([`is_invisible_format`]). Where it is, is its column on line 1.
///
/// The characters come from the rules for texts, so that what a host gives is held to the
/// same rules as what a dialogue file holds.
pub fn find_hidden_in_name(name: &str) -> Option<HiddenChar> {
    name.chars()
        .enumerate()
        .find(|&(_, c)| c.is_control() || is_invisible_format(c))
        .map(|(column_idx, c)| HiddenChar {
            char: c,
            at: Some((1, column_idx + 1)),
        })
}

/// The first character in `source`, as written, that `forbidden` is true of.
pub(crate) fn find_written(source: &str, forbidden: impl Fn(char) -> bool) -> Option<HiddenChar> {
    source.split('\n').enumerate().find_map(|(line_idx, line)| {
        line.chars()
            .enumerate()
            .find(|&(_, c)| forbidden(c))
            .map(|(column_idx, c)| HiddenChar {
                char: c,
                at: Some((line_idx + 1, column_idx + 1)),
            })
    })
}

/// The first character in `value`, which does not show where it was written, that
/// `forbidden` is true of.
pub(crate) fn find_escaped(value: &str, forbidden: impl Fn(char) -> bool) -> Option<HiddenChar> {
    value
        .chars()
        .find(|&c| forbidden(c))
        .map(|c| HiddenChar { char: c, at: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "text in other scripts")]
    fn positions_count_lines_and_characters() {
        let found = find_written("ab\nこん\u{202E}x", is_bidi_control).unwrap();
        assert_eq!(found.at, Some((2, 3)));
        assert_eq!(
            found.to_string(),
            "U+202E (RIGHT-TO-LEFT OVERRIDE) at line 2, column 3"
        );
        assert_eq!(found.escape(), r"\u202E");
    }

    #[test]
    fn controls_but_tab_and_line_feed_are_forbidden() {
        for c in ['\0', '\u{7}', '\r', '\u{1B}', '\u{7F}', '\u{85}', '\u{9F}'] {
            assert!(is_forbidden_control(c), "{c:?}");
        }
        for c in ['\t', '\n', ' ', 'a', '\u{200D}', '\u{2028}', '\u{202E}'] {
            assert!(!is_forbidden_control(c), "{c:?}");
        }
    }

    #[test]
    fn bidi_controls_are_embeddings_overrides_and_isolates() {
        for c in "\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}".chars()
        {
            assert!(is_bidi_control(c), "{c:?}");
        }
        for c in [
            '\u{200E}', '\u{200F}', '\u{061C}', '\u{2065}', '\u{206A}', '\u{2029}',
        ] {
            assert!(!is_bidi_control(c), "{c:?}");
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "text in other scripts")]
    fn names_may_hold_no_control_and_nothing_invisible() {
        for (name, char, column) in [
            ("a\tb", '\t', 2),
            ("a\nb", '\n', 2),
            ("ガイ\u{202E}ド", '\u{202E}', 3),
            ("\u{FEFF}Guide", '\u{FEFF}', 1),
        ] {
            let found = find_hidden_in_name(name).expect(name);
            assert_eq!(
                (found.char, found.at),
                (char, Some((1, column))),
                "{name:?}"
            );
        }
        // Marks for right-to-left text and joiners show, or shape what is around them.
        for name in ["Guide", "ガイド", "\u{05E9}\u{200F}", "a\u{200D}b", "a b"] {
            assert_eq!(find_hidden_in_name(name), None, "{name:?}");
        }
        assert_eq!(
            find_hidden_in_name("ab\u{202E}").unwrap().to_string(),
            "U+202E (RIGHT-TO-LEFT OVERRIDE) at line 1, column 3"
        );
    }

    #[test]
    fn escaped_characters_have_no_position() {
        let found = find_escaped("a\0", is_forbidden_control).unwrap();
        assert_eq!(found.to_string(), "U+0000 (NULL) from an escape");
    }
}

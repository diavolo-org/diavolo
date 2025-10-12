//! Parsing JavaScript with Boa, the engine diavolo runs it with, so that what parses here is
//! what runs there.

use boa_ast::Position;
use boa_ast::Script;
use boa_ast::scope::Scope;
use boa_interner::Interner;
use boa_parser::{Parser, Source};

/// Parses `source` as a script against a global scope of its own, as the engine does when it
/// evaluates it. The interner holds the script's strings.
pub(crate) fn parse_script(source: &str) -> Result<(Script, Interner), boa_parser::Error> {
    let mut interner = Interner::default();
    let script = Parser::new(Source::from_bytes(source.as_bytes()))
        .parse_script(&Scope::new_global(), &mut interner)?;
    Ok((script, interner))
}

/// Where Boa's lexer is once it has read all of `source`: lines and columns count from 1, a
/// column is one code point, and `\r\n`, `\r`, `\n`, U+2028 and U+2029 each end a line.
pub(crate) fn end_position(source: &str) -> Position {
    let (mut line, mut column) = (1, 1);
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => {
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
                line += 1;
                column = 1;
            }
            _ => column += 1,
        }
    }
    Position::new(line, column)
}

/// Boa's message for `error`, with its position moved from the source Boa parsed to the code
/// as written: `map` takes Boa's line and column and gives the written ones, or `None` for a
/// position past the end of the written code (where Boa found it ended too soon).
///
/// Every message Boa gives with a position ends in `at line {line}, col {column}`; one without
/// is kept as it is.
pub(crate) fn error_message(
    error: &boa_parser::Error,
    map: impl Fn(u32, u32) -> Option<(u32, u32)>,
) -> String {
    let message = error.to_string();
    let Some((head, position)) = message.rsplit_once(" at line ") else {
        return message;
    };
    let Some((line, column)) = position.split_once(", col ") else {
        return message;
    };
    let (Ok(line), Ok(column)) = (line.parse(), column.parse()) else {
        return message;
    };
    match map(line, column) {
        Some((line, column)) => format!("{head} at line {line}, column {column}"),
        None => format!("{head} at the end"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(source: &str, map: impl Fn(u32, u32) -> Option<(u32, u32)>) -> String {
        error_message(&parse_script(source).unwrap_err(), map)
    }

    #[test]
    fn positions_are_moved() {
        let identity = |line, column| Some((line, column));
        assert!(
            message("a\nb c", identity).ends_with("at line 2, column 3"),
            "{}",
            message("a\nb c", identity)
        );
        let up_one = |line, column| Some((line - 1, column));
        assert!(message("a\nb c", up_one).ends_with("at line 1, column 3"));
        assert!(message("a\nb c", |_, _| None).ends_with("at the end"));
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "wide characters")]
    fn end_position_counts_line_terminators_as_boa_does() {
        assert_eq!(end_position(""), Position::new(1, 1));
        assert_eq!(end_position("ab"), Position::new(1, 3));
        assert_eq!(end_position("a\r\nb"), Position::new(2, 2));
        assert_eq!(end_position("a\rb\nc\u{2028}"), Position::new(4, 1));
        assert_eq!(end_position("日本"), Position::new(1, 3));
    }
}

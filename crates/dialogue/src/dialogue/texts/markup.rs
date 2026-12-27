//! Texts with tags in them, which say what a part of the text is.

use super::text::{ParseTextError, Text};
use crate::dialogue::emphases::EmphasisName;
use crate::dialogue::line::Wait;
use crate::dialogue::qualified::Qualified;

use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::str::FromStr;
use std::time::Duration;

/// A [`Text`] shown to the player, in which tags say what a part of it is:
/// `<em kind=...>...</em>`, `<ruby reading=...>...</ruby>` and `<pause seconds=...>`.
///
/// The tags are those written in the file, and are read when the dialogue is loaded: what a
/// `${...}` gives is never read as one, whatever it holds.
///
/// It keeps the text as written, which is what it serializes to.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Default)]
pub struct Markup {
    raw: String,
    nodes: Vec<MarkupNode>,
}

/// A part of a [`Markup`].
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub enum MarkupNode {
    /// A text with no tags.
    Text(Text),
    /// `<em>...</em>` or `<em kind=...>...</em>`: words that are emphasized.
    Emphasis {
        /// Which of the kinds declared under `emphases`, here or in an import, `None` for just
        /// an emphasis.
        kind: Option<Qualified<EmphasisName>>,
        inner: Vec<MarkupNode>,
    },
    /// `<ruby reading=...>...</ruby>`: words with how they are read.
    Ruby {
        reading: String,
        base: Vec<MarkupNode>,
    },
    /// `<pause seconds=...>`: the speaker pauses for this long.
    Pause(Duration),
}

/// Why a string cannot be a [`Markup`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseMarkupError {
    #[error(transparent)]
    Text(#[from] ParseTextError),
    /// A tag is not one there is, is not written as one, or is not closed where it must be.
    #[error("'{tag}' in a text: {reason} (write `\\<` for a `<` that begins no tag)")]
    Tag { tag: String, reason: String },
}

impl Markup {
    /// Parses `raw` as written in a dialogue file: the body of a template literal, with tags.
    pub fn parse(raw: impl Into<String>) -> Result<Self, ParseMarkupError> {
        let raw = raw.into();
        // The whole of it is a text too, so that an error in it is one of the whole.
        Text::parse(raw.as_str())?;
        let nodes = Parser::new(&raw).parse()?;
        Ok(Self { raw, nodes })
    }

    /// The markup that shows `value` as it is, with no tags. Fails as [`Text::literal`] does.
    pub fn literal(value: impl Into<String>) -> Result<Self, ParseMarkupError> {
        let text = Text::literal(value)?;
        let mut raw = String::with_capacity(text.raw().len());
        for (index, char) in text.raw().char_indices() {
            if begins_tag(&text.raw()[index..]) {
                raw.push('\\');
            }
            raw.push(char);
        }
        Self::parse(raw)
    }

    /// The text as written in the dialogue file.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// The texts and the tags, in order.
    pub fn nodes(&self) -> &[MarkupNode] {
        &self.nodes
    }

    /// Whether it has a pause anywhere.
    pub fn has_pause(&self) -> bool {
        let mut has_pause = false;
        visit(&self.nodes, &mut |node| {
            has_pause |= matches!(node, MarkupNode::Pause(_));
        });
        has_pause
    }

    /// The kinds of emphasis it names, in order.
    pub fn emphasis_kinds(&self) -> Vec<&Qualified<EmphasisName>> {
        let mut kinds = Vec::new();
        visit(&self.nodes, &mut |node| {
            if let MarkupNode::Emphasis {
                kind: Some(kind), ..
            } = node
            {
                kinds.push(kind);
            }
        });
        kinds
    }
}

/// Calls `f` with each of `nodes` and those in them, in order.
fn visit<'a>(nodes: &'a [MarkupNode], f: &mut impl FnMut(&'a MarkupNode)) {
    for node in nodes {
        f(node);
        match node {
            MarkupNode::Text(_) | MarkupNode::Pause(_) => {}
            MarkupNode::Emphasis { inner, .. } => visit(inner, f),
            MarkupNode::Ruby { base, .. } => visit(base, f),
        }
    }
}

/// Whether `rest` begins with a tag: `<` or `</` before a letter. Any other `<` (`<3`, `a < b`)
/// is a character of the text.
fn begins_tag(rest: &str) -> bool {
    rest.strip_prefix('<').is_some_and(|rest| {
        rest.strip_prefix('/')
            .unwrap_or(rest)
            .starts_with(|c: char| c.is_ascii_alphabetic())
    })
}

/// A tag whose end has not been read yet, with the nodes before it.
struct Open {
    /// As written, for errors.
    tag: String,
    kind: OpenKind,
    before: Vec<MarkupNode>,
}

enum OpenKind {
    Emphasis {
        kind: Option<Qualified<EmphasisName>>,
    },
    Ruby {
        reading: String,
    },
}

impl OpenKind {
    fn name(&self) -> &'static str {
        match self {
            OpenKind::Emphasis { .. } => "em",
            OpenKind::Ruby { .. } => "ruby",
        }
    }
}

struct Parser<'a> {
    raw: &'a str,
    /// Where the next character is read.
    at: usize,
    /// Where the text not put into `nodes` yet starts.
    text_start: usize,
    nodes: Vec<MarkupNode>,
    open: Vec<Open>,
}

impl<'a> Parser<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            raw,
            at: 0,
            text_start: 0,
            nodes: Vec::new(),
            open: Vec::new(),
        }
    }

    fn parse(mut self) -> Result<Vec<MarkupNode>, ParseMarkupError> {
        while let Some(char) = self.raw[self.at..].chars().next() {
            let rest = &self.raw[self.at..];
            if char == '\\' {
                // An escape, whose next character begins nothing.
                self.at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            } else if rest.starts_with("${") {
                self.at += substitution_len(rest);
            } else if begins_tag(rest) {
                self.end_text()?;
                self.read_tag()?;
                self.text_start = self.at;
            } else {
                self.at += char.len_utf8();
            }
        }
        self.end_text()?;
        match self.open.pop() {
            Some(open) => {
                let reason = format!("it is not closed: write `</{}>`", open.kind.name());
                Err(error(&open.tag, reason))
            }
            None => Ok(self.nodes),
        }
    }

    /// Puts the text read since the last tag into `nodes`.
    fn end_text(&mut self) -> Result<(), ParseMarkupError> {
        let text = &self.raw[self.text_start..self.at];
        if !text.is_empty() {
            self.nodes.push(MarkupNode::Text(Text::parse(text)?));
        }
        Ok(())
    }

    fn read_tag(&mut self) -> Result<(), ParseMarkupError> {
        let tag = Tag::read(&self.raw[self.at..])?;
        self.at += tag.raw.len();
        if tag.closes {
            return self.close(&tag);
        }
        let kind = match tag.name {
            "em" => {
                tag.check_attributes(&["kind"])?;
                let kind = (tag.attribute("kind"))
                    .map(|kind| kind.parse().map_err(|e| tag.error(format!("`kind`: {e}"))))
                    .transpose()?;
                OpenKind::Emphasis { kind }
            }
            "ruby" => {
                tag.check_attributes(&["reading"])?;
                let reading = tag.required("reading")?;
                if reading.trim().is_empty() {
                    return Err(tag.error("`reading` must not be blank"));
                }
                OpenKind::Ruby {
                    reading: reading.to_owned(),
                }
            }
            "pause" => {
                tag.check_attributes(&["seconds"])?;
                let seconds = tag.required("seconds")?;
                let pause = parse_seconds(seconds).map_err(|reason| tag.error(reason))?;
                self.nodes.push(MarkupNode::Pause(pause));
                return Ok(());
            }
            _ => return Err(tag.error("there is no such tag, only `em`, `ruby` and `pause`")),
        };
        if self.open.iter().any(|open| open.kind.name() == tag.name) {
            return Err(tag.error(format!("a `{0}` cannot be in another `{0}`", tag.name)));
        }
        self.open.push(Open {
            tag: tag.raw.to_owned(),
            kind,
            before: std::mem::take(&mut self.nodes),
        });
        Ok(())
    }

    fn close(&mut self, tag: &Tag) -> Result<(), ParseMarkupError> {
        tag.check_attributes(&[])?;
        if tag.name == "pause" {
            return Err(tag.error("a `pause` holds nothing, so it is not closed"));
        }
        let Some(open) = self.open.pop() else {
            return Err(tag.error("it closes no tag"));
        };
        if open.kind.name() != tag.name {
            let reason = format!("`{}` is to be closed first", open.tag);
            return Err(tag.error(reason));
        }
        let inner = std::mem::replace(&mut self.nodes, open.before);
        self.nodes.push(match open.kind {
            OpenKind::Emphasis { kind } => MarkupNode::Emphasis { kind, inner },
            OpenKind::Ruby { reading } => MarkupNode::Ruby {
                reading,
                base: inner,
            },
        });
        Ok(())
    }
}

/// The length of the `${...}` that `rest`, of a valid text, begins with: up to the first `}`
/// with which it is a whole template, as JavaScript reads it. One in a string, a comment or an
/// object of the expression leaves it unfinished.
fn substitution_len(rest: &str) -> usize {
    rest.match_indices('}')
        .map(|(index, _)| index + 1)
        .find(|&end| Text::parse(&rest[..end]).is_ok())
        .unwrap_or(rest.len())
}

fn parse_seconds(value: &str) -> Result<Duration, String> {
    let is_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let is_number = match value.split_once('.') {
        Some((whole, fraction)) => is_digits(whole) && is_digits(fraction),
        None => is_digits(value),
    };
    let seconds = is_number.then(|| value.parse::<f64>().ok()).flatten();
    let seconds = seconds.ok_or("`seconds` must be a number, such as 0.5")?;
    if seconds < Wait::MIN.as_secs_f64() {
        let min = Wait::MIN.as_secs_f64();
        return Err(format!("`seconds` must be at least {min}"));
    }
    Duration::try_from_secs_f64(seconds).map_err(|_| "`seconds` is too large".to_owned())
}

fn error(tag: &str, reason: impl Into<String>) -> ParseMarkupError {
    ParseMarkupError::Tag {
        tag: tag.to_owned(),
        reason: reason.into(),
    }
}

/// A tag as written: `<name attribute=value ...>` or `</name>`.
struct Tag<'a> {
    raw: &'a str,
    name: &'a str,
    closes: bool,
    attributes: Vec<(&'a str, &'a str)>,
}

impl<'a> Tag<'a> {
    /// Reads the tag `source` begins with.
    fn read(source: &'a str) -> Result<Self, ParseMarkupError> {
        // For an error before the end of the tag is known: up to where it seems to be.
        let seen = &source[..source.find(['>', '\n']).map_or(source.len(), |end| {
            end + usize::from(source[end..].starts_with('>'))
        })];
        let fail = |reason: &str| Err(error(seen, reason));

        let after = &source[1..];
        let closes = after.starts_with('/');
        let (name, mut rest) = split_name(&after[usize::from(closes)..]);
        let mut attributes: Vec<(&str, &str)> = Vec::new();
        loop {
            let trimmed = rest.trim_start();
            if let Some(after) = trimmed.strip_prefix('>') {
                return Ok(Self {
                    raw: &source[..source.len() - after.len()],
                    name,
                    closes,
                    attributes,
                });
            }
            if trimmed.is_empty() {
                return fail("it has no `>`");
            }
            if trimmed.starts_with("/>") {
                return fail("a tag does not end with `/>`, but with `>`");
            }
            let (attribute, after) = split_name(trimmed);
            if attribute.is_empty() || trimmed.len() == rest.len() {
                return fail("attributes are written `name=value`, with a space before each");
            }
            let Some(after) = after.strip_prefix('=') else {
                return fail("attributes are written `name=value`, with no space around `=`");
            };
            let (value, after) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => match after[1..].split_once(quote) {
                    Some(split) => split,
                    None => return fail("a quoted value is not closed"),
                },
                _ => after.split_at(
                    after
                        .find(|c: char| c.is_whitespace() || "\"'=<>`".contains(c))
                        .unwrap_or(after.len()),
                ),
            };
            if value.contains('\\') || value.contains("${") {
                return fail("a value is taken as written, so it can have no `\\` and no `${...}`");
            }
            if attributes.iter().any(|(name, _)| *name == attribute) {
                return fail(&format!("`{attribute}` is written twice"));
            }
            attributes.push((attribute, value));
            rest = after;
        }
    }

    /// Checks that it has no attribute but `known`.
    fn check_attributes(&self, known: &[&str]) -> Result<(), ParseMarkupError> {
        match (self.attributes.iter()).find(|(name, _)| !known.contains(name)) {
            Some((unknown, _)) => Err(self.error(format!("it has no attribute `{unknown}`"))),
            None => Ok(()),
        }
    }

    fn attribute(&self, name: &str) -> Option<&'a str> {
        let written = self.attributes.iter().find(|(written, _)| *written == name);
        written.map(|(_, value)| *value)
    }

    fn required(&self, name: &str) -> Result<&'a str, ParseMarkupError> {
        self.attribute(name)
            .ok_or_else(|| self.error(format!("it must have `{name}=...`")))
    }

    fn error(&self, reason: impl Into<String>) -> ParseMarkupError {
        error(self.raw, reason)
    }
}

/// Splits off the name of a tag or an attribute that `source` begins with, empty if none does.
fn split_name(source: &str) -> (&str, &str) {
    source.split_at(
        source
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(source.len()),
    )
}

impl FromStr for Markup {
    type Err = ParseMarkupError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Markup::parse(s)
    }
}

impl TryFrom<String> for Markup {
    type Error = ParseMarkupError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        Markup::parse(s)
    }
}

impl Display for Markup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.raw)
    }
}

impl Serialize for Markup {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.raw)
    }
}

impl<'de> Deserialize<'de> for Markup {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Markup::parse(crate::dialogue::de::strict::string(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(raw: &str) -> MarkupNode {
        MarkupNode::Text(Text::parse(raw).unwrap())
    }

    fn em(inner: Vec<MarkupNode>) -> MarkupNode {
        MarkupNode::Emphasis { kind: None, inner }
    }

    fn ruby(reading: &str, base: Vec<MarkupNode>) -> MarkupNode {
        MarkupNode::Ruby {
            reading: reading.to_owned(),
            base,
        }
    }

    fn nodes(raw: &str) -> Vec<MarkupNode> {
        let markup = Markup::parse(raw).unwrap_or_else(|error| panic!("{raw}: {error}"));
        assert_eq!(markup.raw(), raw);
        markup.nodes
    }

    #[test]
    fn tags_are_read() {
        assert_eq!(nodes(""), []);
        assert_eq!(
            nodes("a<pause seconds=0.8><em>b <ruby reading=C>c</ruby></em>d"),
            [
                text("a"),
                MarkupNode::Pause(Duration::from_millis(800)),
                em(vec![text("b "), ruby("C", vec![text("c")])]),
                text("d"),
            ]
        );
    }

    #[test]
    fn values_may_be_quoted() {
        for raw in [
            r#"<ruby reading="New York">NY</ruby>"#,
            "<ruby reading='New York'>NY</ruby>",
            "<ruby\n  reading='New York' >NY</ruby >",
        ] {
            assert_eq!(nodes(raw), [ruby("New York", vec![text("NY")])], "{raw}");
        }
        let raw = r#"<ruby reading="a>'b">x</ruby>"#;
        assert_eq!(nodes(raw), [ruby("a>'b", vec![text("x")])]);
    }

    #[test]
    fn an_emphasis_may_be_of_a_kind() {
        let markup = Markup::parse(
            "<em kind=danger>a</em><em>b</em><ruby reading=C><em kind='game.item'>c</em></ruby>",
        )
        .unwrap();
        let kinds: Vec<_> = (markup.emphasis_kinds().iter())
            .map(|kind| kind.to_string())
            .collect();
        assert_eq!(kinds, ["danger", "game.item"]);
        assert!(matches!(
            &markup.nodes()[1],
            MarkupNode::Emphasis { kind: None, .. }
        ));
    }

    #[test]
    fn other_characters_are_no_tags() {
        for raw in [
            "I <3 you", "a < b", "</3", "<", "<<", "<${x}>", r"\<em>", r"\\\<em>", r"\x3Cem>",
        ] {
            assert_eq!(nodes(raw), [text(raw)], "{raw}");
        }
        assert_eq!(nodes(r"\\<em>a</em>")[0], text(r"\\"));
    }

    #[test]
    fn no_tag_is_read_in_an_expression() {
        for expression in [
            "${'<em>'}",
            "${a <b}",
            "${`<em>${b}`}",
            "${ {a: '<em>'}.a }",
            "${'}<em>'}",
            "${a /* }<em> */}",
            "${/}<em>/.source}",
            "${a // }<em>\n}",
        ] {
            assert_eq!(nodes(expression), [text(expression)], "{expression}");
            assert_eq!(
                nodes(&format!("x<em>{expression}y</em>")),
                [text("x"), em(vec![text(&format!("{expression}y"))])],
                "{expression}"
            );
        }
    }

    #[test]
    fn errors_say_why() {
        for (raw, expected) in [
            ("<b>a</b>", "'<b>' in a text: there is no such tag"),
            ("<EM>a</EM>", "there is no such tag"),
            (
                "a <em>b",
                "'<em>' in a text: it is not closed: write `</em>`",
            ),
            ("a</em>", "it closes no tag"),
            (
                "<em><ruby reading=a>b</em></ruby>",
                "'</em>' in a text: `<ruby reading=a>` is to be closed first",
            ),
            ("<em>a<em>b</em></em>", "a `em` cannot be in another `em`"),
            (
                "<ruby reading=a><em><ruby reading=b>c</ruby></em></ruby>",
                "a `ruby` cannot be in another `ruby`",
            ),
            ("<em size=2>a</em>", "it has no attribute `size`"),
            ("<em kind=>a</em>", "`kind`: the name of an emphasis must"),
            ("<em kind='a b'>a</em>", "'a b' is not an identifier"),
            ("<em>a</em size=2>", "it has no attribute `size`"),
            ("<ruby>a</ruby>", "it must have `reading=...`"),
            ("<ruby a>b</ruby>", "attributes are written `name=value`"),
            ("<ruby reading = a>b</ruby>", "no space around `=`"),
            ("<ruby reading=>b</ruby>", "`reading` must not be blank"),
            ("<ruby reading=' '>b</ruby>", "`reading` must not be blank"),
            ("<ruby reading='a>b</ruby>", "a quoted value is not closed"),
            ("<ruby reading='a'reading=b>c</ruby>", "a space before each"),
            ("<ruby reading=a reading=b>c</ruby>", "is written twice"),
            (r"<ruby reading=\x41>b</ruby>", "taken as written"),
            ("<ruby reading=${a}>b</ruby>", "taken as written"),
            ("<pause>", "it must have `seconds=...`"),
            ("<pause wait=1>", "it has no attribute `wait`"),
            ("<pause seconds=0>", "must be at least 0.001"),
            ("<pause seconds=-1>", "`seconds` must be a number"),
            ("<pause seconds=1e3>", "`seconds` must be a number"),
            ("<pause seconds=.5>", "`seconds` must be a number"),
            ("<pause seconds=99999999999999999999>", "too large"),
            ("<pause seconds=1 />", "does not end with `/>`"),
            ("<pause seconds=1></pause>", "it is not closed"),
            ("a <em", "it has no `>`"),
            ("a <em\n", "'<em' in a text: it has no `>`"),
            ("<em>a`b</em>", "is not a valid template literal"),
        ] {
            let error = Markup::parse(raw).unwrap_err().to_string();
            assert!(error.contains(expected), "{raw}: {error}");
        }
    }

    #[test]
    fn literal_has_no_tags() {
        for value in ["", "a", "<em>a</em>", r"\<em>", "<3", "${x}`"] {
            let markup = Markup::literal(value).unwrap();
            let shown = match markup.nodes() {
                [] => "",
                [MarkupNode::Text(text)] => text.as_literal().unwrap(),
                nodes => panic!("{value}: {nodes:?}"),
            };
            assert_eq!(shown, value);
        }
    }

    #[test]
    fn a_pause_is_found_in_any_tag() {
        assert!(!Markup::parse("<em>a</em>").unwrap().has_pause());
        for raw in ["<pause seconds=1>", "<em>a<pause seconds=1></em>"] {
            assert!(Markup::parse(raw).unwrap().has_pause(), "{raw}");
        }
    }
}

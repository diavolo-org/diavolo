use dialogue::EmphasisName;

use std::ops::Range;
use std::time::Duration;

/// A text as shown, without the tags it is written with, and what they say about its parts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MarkedText {
    text: String,
    spans: Vec<TextSpan>,
    pauses: Vec<Pause>,
}

/// A part of a [`MarkedText`] that a tag is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSpan {
    /// Where it is in the text, in bytes: `&text[range]` is the part. Never empty.
    pub range: Range<usize>,
    pub kind: SpanKind,
}

/// What a part of a text is. How to show it is up to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpanKind {
    /// Emphasized (`<em>`).
    Emphasis {
        /// Which of the kinds the dialogue declares (`<em kind=...>`), by the name it is
        /// declared with. `None` for just an emphasis.
        kind: Option<EmphasisName>,
    },
    /// Read in this way (`<ruby reading=...>`), to be shown above it, say.
    Ruby { reading: String },
}

/// A pause in the typing of a text (`<pause seconds=...>`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pause {
    /// How many characters (`char`s) come before it.
    pub after_chars: usize,
    pub duration: Duration,
}

impl MarkedText {
    /// The text of these parts, `None` if they are not as this type says they are.
    pub(crate) fn from_parts(
        text: String,
        spans: Vec<TextSpan>,
        pauses: Vec<Pause>,
    ) -> Option<Self> {
        let chars = text.chars().count();
        let valid = spans.is_sorted_by_key(|span| span.range.start)
            && (spans.iter())
                .all(|span| text.get(span.range.clone()).is_some_and(|s| !s.is_empty()))
            && pauses.is_sorted_by_key(|pause| pause.after_chars)
            && pauses.iter().all(|pause| pause.after_chars <= chars);
        valid.then_some(Self {
            text,
            spans,
            pauses,
        })
    }

    /// The text, without any tags.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The parts tags are about, in the order they start, one that holds another before it.
    pub fn spans(&self) -> &[TextSpan] {
        &self.spans
    }

    /// The pauses in the order they are in.
    pub(crate) fn pauses(&self) -> &[Pause] {
        &self.pauses
    }

    pub(crate) fn push_str(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub(crate) fn push_pause(&mut self, duration: Duration) {
        self.pauses.push(Pause {
            after_chars: self.text.chars().count(),
            duration,
        });
    }

    /// Adds what `push` does as a part of `kind`, unless it adds no text.
    pub(crate) fn push_span<E>(
        &mut self,
        kind: SpanKind,
        push: impl FnOnce(&mut Self) -> Result<(), E>,
    ) -> Result<(), E> {
        let start = self.text.len();
        let index = self.spans.len();
        self.spans.push(TextSpan {
            range: start..start,
            kind,
        });
        push(self)?;
        if self.text.len() == start {
            self.spans.truncate(index);
        } else {
            self.spans[index].range.end = self.text.len();
        }
        Ok(())
    }
}

/// A text with no tags: any in it are characters like others.
impl From<String> for MarkedText {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

impl From<&str> for MarkedText {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

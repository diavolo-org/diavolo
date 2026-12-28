//! Texts already evaluated, in a saved dialogue: in every language, as the player may change it.

use super::Broken;
use crate::boa_ctx::EvaluatedTexts;
use crate::marked_text::{MarkedText, Pause, SpanKind, TextSpan};
use dialogue::{EmphasisName, LangMap};

use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavedTexts<T = SavedText> {
    Universal(T),
    Multilingual(LangMap<T>),
}

/// A text without tags, and what they said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedText {
    text: String,
    spans: Vec<SavedSpan>,
    pauses: Vec<SavedPause>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedSpan {
    /// In bytes.
    start: usize,
    end: usize,
    kind: SavedSpanKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedSpanKind {
    Emphasis { kind: Option<EmphasisName> },
    Ruby { reading: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedPause {
    after_chars: usize,
    duration: Duration,
}

impl SavedTexts<String> {
    pub(crate) fn save(texts: &EvaluatedTexts<String>) -> Self {
        match texts {
            EvaluatedTexts::Universal(text) => Self::Universal(text.clone()),
            EvaluatedTexts::Multilingual(texts) => Self::Multilingual(texts.clone()),
        }
    }

    pub(crate) fn restore(self) -> EvaluatedTexts<String> {
        match self {
            Self::Universal(text) => EvaluatedTexts::Universal(text),
            Self::Multilingual(texts) => EvaluatedTexts::Multilingual(texts),
        }
    }
}

impl SavedTexts {
    pub(crate) fn save(texts: &EvaluatedTexts) -> Self {
        match texts {
            EvaluatedTexts::Universal(text) => Self::Universal(SavedText::save(text)),
            EvaluatedTexts::Multilingual(texts) => {
                let Ok(texts) = texts.try_map(|_, text| Ok::<_, Infallible>(SavedText::save(text)));
                Self::Multilingual(texts)
            }
        }
    }

    pub(crate) fn restore(&self) -> Result<EvaluatedTexts, Broken> {
        Ok(match self {
            Self::Universal(text) => EvaluatedTexts::Universal(text.restore()?),
            Self::Multilingual(texts) => {
                EvaluatedTexts::Multilingual(texts.try_map(|_, text| text.restore())?)
            }
        })
    }
}

impl SavedText {
    fn save(marked: &MarkedText) -> Self {
        let spans = marked.spans().iter().map(|span| SavedSpan {
            start: span.range.start,
            end: span.range.end,
            kind: match &span.kind {
                SpanKind::Emphasis { kind } => SavedSpanKind::Emphasis { kind: kind.clone() },
                SpanKind::Ruby { reading } => SavedSpanKind::Ruby {
                    reading: reading.clone(),
                },
            },
        });
        let pauses = marked.pauses().iter().map(|pause| SavedPause {
            after_chars: pause.after_chars,
            duration: pause.duration,
        });
        Self {
            text: marked.text().to_owned(),
            spans: spans.collect(),
            pauses: pauses.collect(),
        }
    }

    fn restore(&self) -> Result<MarkedText, Broken> {
        let spans = self.spans.iter().map(|span| TextSpan {
            range: span.start..span.end,
            kind: match &span.kind {
                SavedSpanKind::Emphasis { kind } => SpanKind::Emphasis { kind: kind.clone() },
                SavedSpanKind::Ruby { reading } => SpanKind::Ruby {
                    reading: reading.clone(),
                },
            },
        });
        let pauses = self.pauses.iter().map(|pause| Pause {
            after_chars: pause.after_chars,
            duration: pause.duration,
        });
        MarkedText::from_parts(self.text.clone(), spans.collect(), pauses.collect())
            .ok_or(Broken("a text in it does not fit what is said about it"))
    }
}

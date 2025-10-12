//! Texts whose `${...}` expressions have been evaluated.
//!
//! A text is evaluated as a JS template literal, so evaluating it twice would run anything
//! the first pass put into it (an argument's value holding `${...}`, say) as code. These
//! types keep evaluated texts apart from the dialogue's [`Texts`]: they hold plain strings,
//! only [`BoaCtx`] makes them, and it only evaluates [`Texts`].
//!
//! [`BoaCtx`]: super::BoaCtx
//! [`Texts`]: dialogue::Texts

use dialogue::ChoiceKey;
use language_tags::LanguageTag;

/// [`Texts`](dialogue::Texts) once evaluated. Made by
/// [`BoaCtx::eval_texts`](super::BoaCtx::eval_texts).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EvaluatedTexts {
    Universal(String),
    /// In the order of the [`LangTexts`](dialogue::LangTexts) evaluated: sorted by canonical
    /// tag, and never empty.
    Multilingual(Vec<(LanguageTag, String)>),
}

impl EvaluatedTexts {
    /// The text to show for `lang`, found as [`Texts::get`](dialogue::Texts::get) finds it:
    /// by lookup, falling back to the first language.
    pub(crate) fn get(&self, lang: &LanguageTag) -> &str {
        match self {
            EvaluatedTexts::Universal(text) => text,
            EvaluatedTexts::Multilingual(texts) => {
                let entries = texts.iter().map(|(tag, text)| (tag, text.as_str()));
                dialogue::lookup(entries, lang).unwrap_or_else(|| {
                    texts
                        .first()
                        .map(|(_, text)| text.as_str())
                        .expect("evaluated texts have at least one language")
                })
            }
        }
    }
}

/// The yes/no texts of a `confirm`, once evaluated.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EvaluatedResponse {
    pub yes: EvaluatedTexts,
    pub no: EvaluatedTexts,
}

/// A choice's texts once evaluated, in the order they were written. Made by
/// [`BoaCtx::eval_choice_texts`](super::BoaCtx::eval_choice_texts).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EvaluatedChoiceTexts(Vec<(ChoiceKey, EvaluatedTexts)>);

impl EvaluatedChoiceTexts {
    pub(super) fn new(texts: Vec<(ChoiceKey, EvaluatedTexts)>) -> Self {
        Self(texts)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&ChoiceKey, &EvaluatedTexts)> {
        self.0.iter().map(|(key, texts)| (key, texts))
    }
}

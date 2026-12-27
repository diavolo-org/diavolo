//! Texts whose `${...}` expressions have been evaluated.
//!
//! A text is evaluated as a JS template literal, so evaluating it twice would run anything
//! the first pass put into it (an argument's value holding `${...}`, say) as code. These
//! types keep evaluated texts apart from the dialogue's [`Texts`]: they hold plain strings,
//! only [`BoaCtx`] makes them, and it only evaluates [`Texts`].
//!
//! [`BoaCtx`]: super::BoaCtx
//! [`Texts`]: dialogue::Texts

use crate::marked_text::MarkedText;
use dialogue::{ItemKey, LangMap};
use language_tags::LanguageTag;

/// An item of a choice once evaluated, one that is shown.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EvaluatedChoiceItem {
    pub key: ItemKey,
    pub texts: EvaluatedTexts,
    /// Whether it can be selected.
    pub enabled: bool,
    /// Whether selecting it calls the node written for it, if any. `false` only for one from an
    /// expression, which says so.
    pub calls: bool,
}

/// [`Texts`](dialogue::Texts) once evaluated: with tags ([`BoaCtx::eval_markups`]), or without
/// ([`BoaCtx::eval_texts`]), as `EvaluatedTexts<String>`.
///
/// [`BoaCtx::eval_markups`]: super::BoaCtx::eval_markups
/// [`BoaCtx::eval_texts`]: super::BoaCtx::eval_texts
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EvaluatedTexts<T = MarkedText> {
    Universal(T),
    /// The languages of the [`LangTexts`](dialogue::LangTexts) evaluated.
    Multilingual(LangMap<T>),
}

impl<T> EvaluatedTexts<T> {
    /// The text to show for `lang`, found as [`Texts::get`](dialogue::Texts::get) finds it:
    /// by lookup, falling back to English and then to the first language by tag.
    pub(crate) fn get(&self, lang: &LanguageTag) -> &T {
        match self {
            EvaluatedTexts::Universal(text) => text,
            EvaluatedTexts::Multilingual(texts) => texts.get_or_fallback(lang),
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
pub(crate) struct EvaluatedChoiceTexts(Vec<(ItemKey, EvaluatedTexts)>);

impl EvaluatedChoiceTexts {
    pub(crate) fn new(texts: Vec<(ItemKey, EvaluatedTexts)>) -> Self {
        Self(texts)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&ItemKey, &EvaluatedTexts)> {
        self.0.iter().map(|(key, texts)| (key, texts))
    }
}

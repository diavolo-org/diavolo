use super::impl_visit;
use super::message::ShownMessage;
use crate::boa_ctx::EvaluatedTexts;
use crate::clock::Timestamp;
use crate::input_rules::InputRefusal;
use crate::saved::{Broken, SavedInput, SavedRefusal, SavedTexts, Times};

// As a confirm's, the message keeps the visit time.
impl_visit!(InputVisit, Input, visited_at = |s| s.message.shown_at());

/// The texts of an `input` line, once evaluated.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EvaluatedInput {
    pub message: EvaluatedTexts,
    pub initial: Option<EvaluatedTexts<String>>,
    pub hint: Option<EvaluatedTexts<String>>,
    pub suggestions: Vec<EvaluatedTexts<String>>,
}

#[derive(Debug)]
pub(crate) struct InputVisit {
    pub initial: Option<EvaluatedTexts<String>>,
    pub hint: Option<EvaluatedTexts<String>>,
    pub suggestions: Vec<EvaluatedTexts<String>>,
    pub message: ShownMessage,
    answer: Option<String>,
    refusal: Option<InputRefusal>,
}

impl InputVisit {
    pub(crate) fn new(initial_fast_forward: bool, texts: EvaluatedInput, now: Timestamp) -> Self {
        Self {
            initial: texts.initial,
            hint: texts.hint,
            suggestions: texts.suggestions,
            message: ShownMessage::new(initial_fast_forward, texts.message, now),
            answer: None,
            refusal: None,
        }
    }

    /// The answer taken, or the one `valid` is deciding on.
    pub(crate) fn answer(&self) -> Option<&str> {
        self.answer.as_deref()
    }

    /// Why the answer last submitted was refused.
    pub(crate) fn refusal(&self) -> Option<InputRefusal> {
        self.refusal
    }

    pub(crate) fn take(&mut self, answer: String) {
        self.answer = Some(answer);
        self.refusal = None;
    }

    /// Leaves the question open, with `refusal` as the reason, if it is not for a failure.
    pub(crate) fn refuse(&mut self, refusal: Option<InputRefusal>) {
        self.answer = None;
        self.refusal = refusal;
    }

    pub(crate) fn save(&self) -> SavedInput {
        SavedInput {
            message: self.message.save(),
            initial: self.initial.as_ref().map(SavedTexts::<String>::save),
            hint: self.hint.as_ref().map(SavedTexts::<String>::save),
            suggestions: (self.suggestions.iter())
                .map(SavedTexts::<String>::save)
                .collect(),
            answer: self.answer.clone(),
            refusal: self.refusal.map(|refusal| match refusal {
                InputRefusal::Characters => SavedRefusal::Characters,
                InputRefusal::TooShort => SavedRefusal::TooShort,
                InputRefusal::TooLong => SavedRefusal::TooLong,
                InputRefusal::Pattern => SavedRefusal::Pattern,
                InputRefusal::Valid => SavedRefusal::Valid,
            }),
        }
    }

    pub(crate) fn restore(saved: &SavedInput, times: Times) -> Result<Self, Broken> {
        Ok(Self {
            initial: saved.initial.clone().map(SavedTexts::<String>::restore),
            hint: saved.hint.clone().map(SavedTexts::<String>::restore),
            suggestions: (saved.suggestions.iter().cloned())
                .map(SavedTexts::<String>::restore)
                .collect(),
            message: ShownMessage::restore(&saved.message, times)?,
            answer: saved.answer.clone(),
            refusal: saved.refusal.map(|refusal| match refusal {
                SavedRefusal::Characters => InputRefusal::Characters,
                SavedRefusal::TooShort => InputRefusal::TooShort,
                SavedRefusal::TooLong => InputRefusal::TooLong,
                SavedRefusal::Pattern => InputRefusal::Pattern,
                SavedRefusal::Valid => InputRefusal::Valid,
            }),
        })
    }
}

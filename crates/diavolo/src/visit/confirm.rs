use super::impl_visit;
use super::message::ShownMessage;
use crate::boa_ctx::{EvaluatedResponse, EvaluatedTexts};

use crate::clock::Timestamp;
use crate::saved::{Broken, SavedConfirm, SavedResponses, SavedText, SavedTexts, Times};

// A confirm is visited when its message is, so the message keeps the visit time.
impl_visit!(ConfirmVisit, Confirm, visited_at = |s| s.message.shown_at());

#[derive(Debug)]
pub(crate) struct ConfirmVisit {
    pub response_texts: Option<EvaluatedResponse>,
    pub confirmed: Option<bool>,
    pub message: ShownMessage,
}

impl ConfirmVisit {
    pub(crate) fn new(
        initial_fast_forward: bool,
        texts: EvaluatedTexts,
        response_texts: Option<EvaluatedResponse>,
        now: Timestamp,
    ) -> Self {
        Self {
            response_texts,
            confirmed: None,
            message: ShownMessage::new(initial_fast_forward, texts, now),
        }
    }

    pub(crate) fn save(&self) -> SavedConfirm {
        SavedConfirm {
            message: self.message.save(),
            responses: self.response_texts.as_ref().map(|texts| SavedResponses {
                yes: SavedTexts::<SavedText>::save(&texts.yes),
                no: SavedTexts::<SavedText>::save(&texts.no),
            }),
            confirmed: self.confirmed,
        }
    }

    pub(crate) fn restore(saved: &SavedConfirm, times: Times) -> Result<Self, Broken> {
        let responses = saved.responses.as_ref().map(|texts| {
            Ok(EvaluatedResponse {
                yes: texts.yes.restore()?,
                no: texts.no.restore()?,
            })
        });
        Ok(Self {
            response_texts: responses.transpose()?,
            confirmed: saved.confirmed,
            message: ShownMessage::restore(&saved.message, times)?,
        })
    }
}

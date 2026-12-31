//! The latest visits to lines, in a saved dialogue. Each type of visit says itself, beside its
//! fields, how it is saved and restored.

use super::{SavedTexts, SavedValue, as_text};
use dialogue::{EventName, GotoTarget, ItemKey, NodeKey, ParamName, Qualified};

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The variants are those of [`LineVisits`](crate::visit_log::LineVisits). Times are since the
/// start of the dialogue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavedVisit {
    Message(SavedMessage),
    Confirm(SavedConfirm),
    Choice(SavedChoice),
    Selection(SavedSelection),
    Input(SavedInput),
    Set(SavedPassed),
    Compute(SavedCompute),
    Goto(SavedGoto),
    Call(SavedCallVisit),
    Event(SavedEventVisit),
    Wait(SavedWait),
    Return(SavedPassed),
}

/// A visit of which nothing is kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedPassed {
    pub visited_at: Duration,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedMessage {
    pub shown_at: Duration,
    pub texts: SavedTexts,
    pub progress: SavedProgress,
    pub total_fast_forward: Duration,
    pub initial_fast_forward: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavedProgress {
    Typing,
    Completed(Duration),
    Skipped(Duration),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedConfirm {
    pub message: SavedMessage,
    pub responses: Option<SavedResponses>,
    pub confirmed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedResponses {
    pub yes: SavedTexts,
    pub no: SavedTexts,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedChoice {
    pub visited_at: Duration,
    pub message: Option<SavedMessage>,
    pub items: Vec<SavedChoiceItem>,
    pub selected: Option<SavedSelected>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedChoiceItem {
    #[serde(with = "as_text")]
    pub key: ItemKey,
    pub texts: SavedTexts,
    pub enabled: bool,
    pub calls: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedSelected {
    #[serde(with = "as_text")]
    pub key: ItemKey,
    pub at: Duration,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedSelection {
    pub visited_at: Duration,
    pub message: Option<SavedMessage>,
    pub items: Vec<SavedSelectionItem>,
    /// How many items must be selected, and may be.
    pub min: usize,
    pub max: usize,
    /// The range of the sum of the quantities.
    pub min_total: Option<i64>,
    pub max_total: Option<i64>,
    pub committed: Option<SavedCommitted>,
    pub rejected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedSelectionItem {
    #[serde(with = "as_text")]
    pub key: ItemKey,
    pub texts: SavedTexts,
    pub quantity: i64,
    pub min: i64,
    pub max: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedCommitted {
    pub items: Vec<SavedQuantity>,
    pub at: Duration,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedQuantity {
    #[serde(with = "as_text")]
    pub key: ItemKey,
    pub quantity: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedInput {
    pub message: SavedMessage,
    pub initial: Option<SavedTexts<String>>,
    pub hint: Option<SavedTexts<String>>,
    pub suggestions: Vec<SavedTexts<String>>,
    pub answer: Option<String>,
    pub refusal: Option<SavedRefusal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavedRefusal {
    Characters,
    TooShort,
    TooLong,
    Pattern,
    Valid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedCompute {
    pub visited_at: Duration,
    pub value: SavedValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedGoto {
    pub visited_at: Duration,
    #[serde(with = "as_text")]
    pub target: GotoTarget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedCallVisit {
    pub visited_at: Duration,
    pub target: Qualified<NodeKey>,
    pub args: Vec<(ParamName, SavedValue)>,
    pub returned: Option<SavedResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedEventVisit {
    pub visited_at: Duration,
    pub event: EventName,
    pub args: Vec<(ParamName, SavedValue)>,
    pub completed: Option<SavedCompleted>,
}

/// What a called node returned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedResult {
    pub at: Duration,
    pub value: SavedValue,
}

/// When an event was completed, with its result if it has one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedCompleted {
    pub at: Duration,
    pub result: Option<SavedValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedWait {
    pub visited_at: Duration,
    pub wait: Duration,
    pub total_fast_forward: Duration,
}

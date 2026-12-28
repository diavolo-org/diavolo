//! A dialogue that is running, as data for the host to save.
//!
//! These types are what is written, and are kept apart from those the runner works with, so that
//! those can change without a change of the format. What is read may be broken or made up, so
//! everything the runner relies on is checked when a dialogue is resumed.

mod text;
mod value;
mod visit;

pub(crate) use text::*;
pub(crate) use value::*;
pub(crate) use visit::*;

use crate::arg_value::ArgValue;
use crate::clock::Timestamp;
use dialogue::{EventName, LineId, NodeKey, ParamName, Qualified};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A running dialogue as data, to save it and go on with it later: made by
/// [`Runner::save`](crate::Runner::save), and given to [`Runner::resume`](crate::Runner::resume).
///
/// It is written and read with [`serde`], in any format, e.g. as a part of the game's own save
/// data. What is in it is up to diavolo. It has the number of its format, and reading one of
/// another format fails.
///
/// The dialogue itself is not in it, nor its actors: the host gives them again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedDialogue {
    /// Before the rest, also in the order of the names, so that one of another format is told by
    /// it, and not by what else differs.
    format: Format,
    pub(crate) state: SavedState,
}

impl SavedDialogue {
    pub(crate) fn new(state: SavedState) -> Self {
        Self {
            format: Format,
            state,
        }
    }

    /// The values the args had, as a JSON object string, e.g. to start the dialogue again with
    /// them when it can no longer be resumed.
    pub fn args_json(&self) -> Result<String, ResumeError> {
        Ok(serde_json::Value::Object(self.state.args_to_json()?).to_string())
    }
}

/// The number of the format of [`SavedDialogue`]: raise [`Format::NUMBER`] with any change of it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Format;

impl Format {
    const NUMBER: u32 = 1;
}

impl Serialize for Format {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::NUMBER.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Format {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = u32::deserialize(deserializer)?;
        if number != Self::NUMBER {
            return Err(de::Error::custom(format_args!(
                "the dialogue was saved in format {number}, but this diavolo reads format {}",
                Self::NUMBER
            )));
        }
        Ok(Self)
    }
}

/// Why [`Runner::save`](crate::Runner::save) could not save the dialogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SaveError {
    /// The dialogue has failed ([`Runner::failure`](crate::Runner::failure)), so it cannot go on
    /// later either.
    #[error("the dialogue has failed")]
    Failed,
    /// The host has not taken what the dialogue told it, which would be lost: call
    /// [`Runner::take_outputs`](crate::Runner::take_outputs) before saving.
    #[error("the dialogue has outputs that have not been taken")]
    OutputsNotTaken,
}

/// Why [`Runner::resume`](crate::Runner::resume) could not go on with a saved dialogue.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ResumeError {
    /// The dialogue does not fit the context, as when starting it: e.g. it has a param now that
    /// neither the saved dialogue nor the context gives a value for.
    #[error(transparent)]
    Start(#[from] crate::StartError),
    /// A node that was running is not the same any more: it is gone, or its lines, their types and
    /// ids, its params, the events it sent or the default of the choice shown are others.
    #[error(
        "node '{node}'{} has changed since the dialogue was saved in it",
        crate::runner::in_file(file)
    )]
    Changed {
        node: NodeKey,
        /// The path of the imported file the node is in, `None` for the dialogue's own.
        file: Option<String>,
    },
    /// The saved dialogue is not as [`Runner::save`](crate::Runner::save) made it.
    #[error("the saved dialogue is broken: {0}")]
    Broken(String),
}

impl From<Broken> for ResumeError {
    fn from(Broken(what): Broken) -> Self {
        Self::Broken(what.to_owned())
    }
}

/// What is wrong with a saved dialogue that no runner can have saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Broken(pub &'static str);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedState {
    pub started_at: SavedDate,
    /// The dialogue's time.
    pub now: Duration,
    pub random: SavedRandom,
    pub args: Vec<(String, SavedValue)>,
    /// Every node called so far.
    pub nodes: Vec<SavedNode>,
    /// The nodes running, each called by the one before it. None once the dialogue has ended.
    pub calls: Vec<SavedCall>,
    /// The events not completed yet, in the order they were sent.
    pub events: Vec<SavedEvent>,
    pub next_event: u64,
    /// Set once the dialogue has ended.
    pub exit_code: Option<u8>,
}

impl SavedState {
    pub(crate) fn args_to_json(
        &self,
    ) -> Result<serde_json::Map<String, serde_json::Value>, Broken> {
        self.args
            .iter()
            .map(|(name, value)| Ok((name.clone(), ArgValue::try_from(value)?.to_json())))
            .collect()
    }
}

/// A time of the real world.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedDate {
    before_epoch: bool,
    from_epoch: Duration,
}

impl From<SystemTime> for SavedDate {
    fn from(time: SystemTime) -> Self {
        match time.duration_since(UNIX_EPOCH) {
            Ok(from_epoch) => Self {
                before_epoch: false,
                from_epoch,
            },
            Err(error) => Self {
                before_epoch: true,
                from_epoch: error.duration(),
            },
        }
    }
}

impl SavedDate {
    pub(crate) fn to_system_time(self) -> Option<SystemTime> {
        if self.before_epoch {
            UNIX_EPOCH.checked_sub(self.from_epoch)
        } else {
            UNIX_EPOCH.checked_add(self.from_epoch)
        }
    }
}

/// As text: JSON is often read with numbers that cannot hold them all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedRandom {
    #[serde(with = "as_text")]
    pub seed: u64,
    #[serde(with = "as_text")]
    pub state: u64,
}

/// A node that has been called, and what of its lines tells whether it is still the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedNode {
    /// The path of the file it is in, `None` for the dialogue's own.
    pub file: Option<String>,
    pub node: NodeKey,
    pub lines: Vec<SavedLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedLine {
    pub id: Option<LineId>,
    /// The key of its [`LineKind`](dialogue::LineKind).
    pub kind: String,
    /// How many visits there were, by calls that have ended too.
    pub visits: usize,
}

/// A node that runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedCall {
    /// Its index in [`SavedState::nodes`].
    pub node: usize,
    /// The line it is at.
    pub line: usize,
    pub params: Vec<(ParamName, SavedValue)>,
    pub visits: Vec<SavedVisits>,
}

impl SavedCall {
    /// The latest visit to `line`.
    pub(crate) fn latest_visit(&self, line: usize) -> Option<&SavedVisit> {
        let mut visits = self.visits.iter();
        visits.find(|v| v.line == line).map(|v| &v.latest)
    }
}

/// The visits one call made to a line: at least one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedVisits {
    pub line: usize,
    pub count: usize,
    pub latest: SavedVisit,
}

/// An event that is not completed yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedEvent {
    pub id: u64,
    /// The path of the file of the line that sent it, `None` for the dialogue's own.
    pub file: Option<String>,
    /// What the line calls it.
    pub event: Qualified<EventName>,
    pub args: Vec<(String, SavedValue)>,
    /// `None` if the call that sent it has ended.
    pub sender: Option<SavedSender>,
}

/// The visit that sent an event: the latest that a call made to a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedSender {
    pub call: usize,
    pub line: usize,
}

/// Reads the times of a saved dialogue, none of which can be after the time it was saved at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Times {
    now: Duration,
}

impl Times {
    /// Far more than a dialogue takes, and few enough to be counted with.
    const MAX: Duration = Duration::from_secs(1 << 36);

    pub(crate) fn until(now: Duration) -> Result<Self, Broken> {
        if now > Self::MAX {
            return Err(Broken("its time is too long"));
        }
        Ok(Self { now })
    }

    pub(crate) fn duration(self, duration: Duration) -> Result<Duration, Broken> {
        if duration > self.now {
            return Err(Broken("a time in it is after the one it was saved at"));
        }
        Ok(duration)
    }

    pub(crate) fn timestamp(self, since_start: Duration) -> Result<Timestamp, Broken> {
        Ok(Timestamp::default().after(self.duration(since_start)?))
    }
}

/// For `#[serde(with = "as_text")]`: a value written as its text.
///
/// Also for types that write themselves so, but only read formats that tell the types of what is
/// in them, as those of YAML do.
pub(crate) mod as_text {
    use super::*;
    use std::fmt::Display;
    use std::str::FromStr;

    pub(crate) fn serialize<T: Display, S: Serializer>(
        value: &T,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(value)
    }

    pub(crate) fn deserialize<'de, T: FromStr<Err: Display>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<T, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }
}

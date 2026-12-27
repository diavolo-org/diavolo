mod data;

use crate::dialogue::de::strict;
use crate::dialogue::texts::{Markup, Texts};

pub use data::MessageData;

use face_tag::FaceTag;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// A message line, or the message part of a `confirm` or a choice's `options.message`.
///
/// `owner` is the speaker, one of the dialogue's actors. A message without one is spoken by no
/// actor: narration, or with `options.kind: system` a system message from the game itself.
///
/// On its own it is read and written with its text under `texts`, as a choice's
/// `options.message` is. A message line, whose text is under `message` beside `owner` and
/// `options`, is read and written by [`Line`](crate::Line) from these parts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub texts: Texts<Markup>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub owner: Option<Owner>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub options: Option<MessageOptions>,
}

impl Message {
    /// The speaker, `None` when no actor speaks the message.
    pub fn owner(&self) -> Option<Owner> {
        self.owner
    }

    /// What kind of message it is, from `options.kind`; [`MessageKind::Speech`] when not written.
    pub fn kind(&self) -> MessageKind {
        self.options
            .as_ref()
            .and_then(|options| options.kind)
            .unwrap_or_default()
    }

    /// The host's own data about the message (`options.data`), if written.
    pub fn data(&self) -> Option<&MessageData> {
        self.options.as_ref()?.data.as_ref()
    }

    /// The speaker's facial expression, from `options.face_tag`.
    pub fn face_tag(&self) -> Option<FaceTag> {
        self.options.as_ref().and_then(|options| options.face_tag)
    }

    /// Whether it is a system message (`options.kind: system`).
    pub fn is_system(&self) -> bool {
        self.kind() == MessageKind::System
    }
}

impl PartialEq for Message {
    fn eq(&self, other: &Self) -> bool {
        self.texts == other.texts && self.owner == other.owner && self.options == other.options
    }
}

/// What kind of message a line shows (`options.kind`).
///
/// It does not change how the dialogue runs: it tells the host how to present the message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// Part of the story: an actor's line, or narration when it has no `owner`. It is what a
    /// message is when `kind` is left out.
    #[default]
    Speech,
    /// A message from the game itself rather than from the story, such as "Save the game?".
    /// It has no `owner`. A host can refuse dialogues that contain one (e.g. a dialogue
    /// written by an AI agent), so that only the game shows system messages.
    System,
}
/// The actor who speaks a message, numbered from 0. Whether it names one of the dialogue's
/// actors is checked against [`ActorCount`](crate::ActorCount).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Owner(u8);

impl Owner {
    pub const fn new(id: u8) -> Self {
        Self(id)
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

impl From<u8> for Owner {
    fn from(id: u8) -> Self {
        Self(id)
    }
}

impl From<Owner> for u8 {
    fn from(owner: Owner) -> Self {
        owner.0
    }
}

impl fmt::Display for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageOptions {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub kind: Option<MessageKind>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub face_tag: Option<FaceTag>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub speed: Option<TypingSpeedFactor>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub font: Option<FontProperties>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub listeners: Option<Listeners>,
    /// The host's own data about the message, which the dialogue does not read.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub data: Option<MessageData>,
}

#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Listeners(BTreeSet<u8>);

#[derive(Debug, PartialEq, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TypingSpeedFactor(f32);

impl std::ops::Deref for TypingSpeedFactor {
    type Target = f32;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<f32> for TypingSpeedFactor {
    fn from(value: f32) -> Self {
        TypingSpeedFactor(value)
    }
}

impl Default for TypingSpeedFactor {
    fn default() -> Self {
        Self(1.0)
    }
}

#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontProperties {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub weight: Option<u16>,
    #[serde(
        default,
        deserialize_with = "strict::some_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<String>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub size: Option<f32>,
}

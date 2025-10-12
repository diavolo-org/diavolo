use crate::dialogue::de::strict;
use crate::dialogue::texts::Texts;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// A message line, or the message part of a `confirm` or a choice's `options.message`.
///
/// `owner` is `None` when it was not written, so that it serializes back the same way; use
/// [`Message::owner`] for the speaker. Equality ignores that: an omitted `owner` equals
/// `owner: 0`.
///
/// On its own it is read and written with its text under `texts`, as a choice's
/// `options.message` is. A message line, whose text is under `message` beside `owner` and
/// `options`, is read and written by [`Line`](crate::Line) from these parts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub texts: Texts,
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
    /// The speaker, [`Owner::DEFAULT`] when `owner` was not written.
    pub fn owner(&self) -> Owner {
        self.owner.unwrap_or_default()
    }
}

impl PartialEq for Message {
    fn eq(&self, other: &Self) -> bool {
        self.texts == other.texts && self.owner() == other.owner() && self.options == other.options
    }
}

/// The actor who speaks a message, numbered from 0. Whether it names one of the dialogue's
/// actors is checked against [`ActorCount`](crate::ActorCount).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Owner(u8);

impl Owner {
    /// The speaker used when `owner` is not written.
    pub const DEFAULT: Self = Self(0);

    pub const fn new(id: u8) -> Self {
        Self(id)
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

impl Default for Owner {
    fn default() -> Self {
        Self::DEFAULT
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
        deserialize_with = "strict::some_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub emotion: Option<String>,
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

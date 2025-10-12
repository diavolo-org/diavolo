use super::de::strict;
use super::line::Owner;

use serde::{Deserialize, Serialize};
use std::fmt;

/// The `actor` section: how many actors speak in the dialogue.
///
/// Every key is optional, but `actor` itself must not be empty (`actor: {}`): to use only the
/// defaults, leave `actor` out. Whether `count` was written is kept, so that a dialogue that
/// leaves it out serializes back without it. Equality ignores that: an omitted `count` equals
/// `count: 1`.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
// `remote = "Self"` makes the derives inherent functions (`ActorInfo::deserialize`), wrapped by
// the trait impls below so that deserializing rejects an empty section; as with `Dialogue`.
#[serde(remote = "Self", deny_unknown_fields)]
pub struct ActorInfo {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    count: Option<ActorCount>,
}

impl<'de> Deserialize<'de> for ActorInfo {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let actor = ActorInfo::deserialize(deserializer)?;
        // Destructured, so that a new key cannot be added without being counted here.
        let ActorInfo { count } = actor;
        if count.is_none() {
            return Err(serde::de::Error::custom(
                "actor must not be empty; leave it out to use the defaults",
            ));
        }
        Ok(actor)
    }
}

impl Serialize for ActorInfo {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        ActorInfo::serialize(self, serializer)
    }
}

impl ActorInfo {
    /// An `actor` section with `count` written explicitly.
    pub fn new(count: impl Into<ActorCount>) -> Self {
        Self {
            count: Some(count.into()),
        }
    }

    /// The number of actors, [`ActorCount::DEFAULT`] when not written.
    pub fn count(&self) -> ActorCount {
        self.count.unwrap_or_default()
    }

    /// Whether nothing was written, so that serializing leaves the section out.
    pub(crate) fn is_unspecified(&self) -> bool {
        self.count.is_none()
    }
}

impl From<ActorCount> for ActorInfo {
    fn from(count: ActorCount) -> Self {
        Self::new(count)
    }
}

impl From<u8> for ActorInfo {
    fn from(count: u8) -> Self {
        Self::new(count)
    }
}

impl PartialEq for ActorInfo {
    fn eq(&self, other: &Self) -> bool {
        self.count() == other.count()
    }
}

impl Eq for ActorInfo {}

/// How many actors speak in a dialogue (`actor.count`).
///
/// Owners are numbered from 0, so a count of 2 allows owners 0 and 1, and a count of 0 allows
/// no message at all. Whether an owner names an actor is asked here ([`contains`]), so that no
/// caller has to do the arithmetic on raw numbers.
///
/// [`contains`]: ActorCount::contains
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ActorCount(u8);

impl ActorCount {
    /// The count used when `actor.count` is not written.
    pub const DEFAULT: Self = Self(1);

    pub const fn new(count: u8) -> Self {
        Self(count)
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// Whether any message may be written, i.e. there is at least one actor.
    pub const fn allows_messages(self) -> bool {
        self.0 > 0
    }

    /// Whether `owner` names one of the actors.
    pub fn contains(self, owner: Owner) -> bool {
        owner.get() < self.0
    }

    /// The highest owner allowed, or `None` when there is no actor.
    pub fn max_owner(self) -> Option<Owner> {
        self.0.checked_sub(1).map(Owner::new)
    }
}

impl Default for ActorCount {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl From<u8> for ActorCount {
    fn from(count: u8) -> Self {
        Self(count)
    }
}

impl From<ActorCount> for u8 {
    fn from(count: ActorCount) -> Self {
        count.0
    }
}

impl fmt::Display for ActorCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_one_unspecified_actor() {
        let actor = ActorInfo::default();
        assert_eq!(actor.count(), ActorCount::new(1));
        assert!(actor.is_unspecified());
        assert!(!ActorInfo::new(1).is_unspecified());
    }

    #[test]
    fn zero_actors() {
        let count = ActorCount::new(0);
        assert!(!count.allows_messages());
        assert_eq!(count.max_owner(), None);
        assert!(!count.contains(Owner::new(0)));
        assert!(!count.contains(Owner::new(u8::MAX)));
    }

    #[test]
    fn one_actor() {
        let count = ActorCount::new(1);
        assert!(count.allows_messages());
        assert_eq!(count.max_owner(), Some(Owner::new(0)));
        assert!(count.contains(Owner::new(0)));
        assert!(!count.contains(Owner::new(1)));
    }

    #[test]
    fn max_actors() {
        let count = ActorCount::new(u8::MAX);
        assert_eq!(count.max_owner(), Some(Owner::new(u8::MAX - 1)));
        assert!(count.contains(Owner::new(u8::MAX - 1)));
        assert!(!count.contains(Owner::new(u8::MAX)));
    }

    #[test]
    fn equality_ignores_whether_num_was_written() {
        assert_eq!(ActorInfo::default(), ActorInfo::new(1));
        assert_ne!(ActorInfo::default(), ActorInfo::new(2));
        assert_eq!(ActorInfo::from(3), ActorInfo::new(ActorCount::new(3)));
    }

    #[test]
    fn empty_section_is_rejected() {
        let error = serde_yaml::from_str::<ActorInfo>("{}").unwrap_err();
        assert!(
            error.to_string().contains("actor must not be empty"),
            "{error}"
        );
    }

    #[test]
    fn unknown_field_is_rejected() {
        let error = serde_yaml::from_str::<ActorInfo>("count: 2\ncuont: 3\n").unwrap_err();
        assert!(
            error.to_string().contains("unknown field `cuont`"),
            "{error}"
        );
    }

    #[test]
    fn round_trip_keeps_explicit_count() {
        let actor: ActorInfo = serde_yaml::from_str("count: 1\n").unwrap();
        assert_eq!(serde_yaml::to_string(&actor).unwrap(), "count: 1\n");
    }
}

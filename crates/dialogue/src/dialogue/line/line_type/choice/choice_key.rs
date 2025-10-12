use crate::dialogue::ident::{IDENT_RULE, Ident, ParseIdentError};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

/// The key of a choice, a key of the `choice` map in a dialogue file.
///
/// A choice written as a sequence gets the keys `"0"`, `"1"`, ... in order. A key is always a
/// string, also in the dialogue's JavaScript context: there `prev.selected` of a sequence choice
/// is `"0"`, not `0`.
///
/// A key is an [`Ident`], like every name in a dialogue file: it starts with an ASCII letter or
/// `_`, and goes on with ASCII letters, digits or `_` (`^[A-Za-z_][A-Za-z0-9_]*$`). The keys
/// of a sequence choice are the one exception: an index in canonical decimal form (`0`, or
/// digits not starting with `0`) is a key too, so they can be written and parsed back. Every
/// way to make one from a string checks this. Whether the key exists in a choice is checked
/// elsewhere: by validation for `options.default`, and by the runner when a choice is selected.
///
/// It hashes, compares and orders as its string, so a map keyed by it can be looked up with a
/// `&str`.
#[derive(Debug, Clone)]
pub struct ChoiceKey(Repr);

#[derive(Debug, Clone)]
enum Repr {
    Ident(Ident),
    /// An index in canonical decimal form, kept as written so the key can be borrowed as a
    /// `&str`.
    Index(String),
}

/// Why a string cannot be a [`ChoiceKey`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseChoiceKeyError {
    #[error("choice key must not be empty")]
    Empty,
    #[error(
        "choice key {0:?} is neither an identifier nor an index: {rule}, \
         or be an index such as `0` or `12`",
        rule = IDENT_RULE
    )]
    Invalid(String),
}

impl ChoiceKey {
    /// The key of the `index`-th item of a choice written as a sequence.
    pub(crate) fn from_index(index: usize) -> Self {
        ChoiceKey(Repr::Index(index.to_string()))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Ident(ident) => ident.as_str(),
            Repr::Index(index) => index,
        }
    }

    /// The key as an [`Ident`], or `None` if it is an index.
    pub fn as_ident(&self) -> Option<&Ident> {
        match &self.0 {
            Repr::Ident(ident) => Some(ident),
            Repr::Index(_) => None,
        }
    }

    /// Whether the key is an index, as the keys of a choice written as a sequence are.
    pub fn is_index(&self) -> bool {
        matches!(self.0, Repr::Index(_))
    }
}

impl TryFrom<String> for ChoiceKey {
    type Error = ParseChoiceKeyError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        if is_index(&s) {
            return Ok(ChoiceKey(Repr::Index(s)));
        }
        match Ident::try_from(s) {
            Ok(ident) => Ok(ChoiceKey(Repr::Ident(ident))),
            Err(ParseIdentError::Empty) => Err(ParseChoiceKeyError::Empty),
            Err(ParseIdentError::NotIdentifier(s)) => Err(ParseChoiceKeyError::Invalid(s)),
        }
    }
}

impl From<Ident> for ChoiceKey {
    fn from(ident: Ident) -> Self {
        ChoiceKey(Repr::Ident(ident))
    }
}

/// Whether `s` is an index in canonical decimal form: `0`, or digits not starting with `0`.
fn is_index(s: &str) -> bool {
    s == "0" || (!s.starts_with('0') && !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

impl FromStr for ChoiceKey {
    type Err = ParseChoiceKeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

impl Serialize for ChoiceKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ChoiceKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        crate::dialogue::de::strict::string(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl std::fmt::Display for ChoiceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(self.as_str())
    }
}

// An ident and an index never have the same string, so comparing the strings is enough.
impl PartialEq for ChoiceKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for ChoiceKey {}

/// Hashes as its string, as `Borrow<str>` requires.
impl Hash for ChoiceKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl PartialOrd for ChoiceKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ChoiceKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialEq<str> for ChoiceKey {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ChoiceKey {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Lets a map keyed by `ChoiceKey` be looked up with a `&str`. `ChoiceKey` hashes and compares
/// as its string, as `Borrow` requires.
impl std::borrow::Borrow<str> for ChoiceKey {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for ChoiceKey {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_accepted() {
        for key in ["0", "12", "yes", "buy_item", "_", "Yes2", "next", "default"] {
            let choice_key: ChoiceKey = key.parse().unwrap_or_else(|e| panic!("{key:?}: {e}"));
            assert_eq!(choice_key.as_str(), key);
        }
    }

    #[test]
    fn invalid_keys_are_rejected() {
        assert_eq!("".parse::<ChoiceKey>(), Err(ParseChoiceKeyError::Empty));
        for key in [
            " a", "a ", "a\n", "buy item", "買う", "a-b", "a.b", "$a", "😀", "01", "00", "1a",
            "-1", "１",
        ] {
            assert_eq!(
                key.parse::<ChoiceKey>(),
                Err(ParseChoiceKeyError::Invalid(key.to_owned())),
                "{key:?}"
            );
        }
    }

    #[test]
    fn from_index() {
        for index in [0, 3, 12] {
            let key = ChoiceKey::from_index(index);
            assert_eq!(key.as_str().parse::<ChoiceKey>(), Ok(key.clone()));
        }
        assert_eq!(ChoiceKey::from_index(3), "3");
        assert!(ChoiceKey::from_index(3).is_index());
        assert_eq!(ChoiceKey::from_index(3).as_ident(), None);
    }

    #[test]
    fn behaves_as_its_string() {
        let choice_key: ChoiceKey = "yes".parse().unwrap();
        assert_eq!(choice_key.to_string(), "yes");
        assert_eq!(choice_key, *"yes");
        assert_eq!(choice_key, "yes");
        assert_ne!(choice_key, "no");

        let map: indexmap::IndexMap<ChoiceKey, u8> = [(choice_key, 1)].into_iter().collect();
        assert_eq!(map.get("yes"), Some(&1));
        assert_eq!(map.get("no"), None);
    }

    #[test]
    fn ordered_as_its_string() {
        let mut keys: Vec<ChoiceKey> = ["b", "a", "c"].iter().map(|k| k.parse().unwrap()).collect();
        keys.sort();
        assert_eq!(keys, ["a", "b", "c"]);
    }

    #[test]
    fn deserializing_checks_the_key() {
        let choice_key: ChoiceKey = serde_yaml::from_str("yes").unwrap();
        assert_eq!(choice_key, "yes");
        assert_eq!(serde_yaml::to_string(&choice_key).unwrap(), "yes\n");

        for (yaml, expected) in [
            ("''", "must not be empty"),
            ("' yes'", "is neither an identifier nor an index"),
            ("buy-item", "is neither an identifier nor an index"),
        ] {
            let error = serde_yaml::from_str::<ChoiceKey>(yaml).unwrap_err();
            assert!(error.to_string().contains(expected), "{yaml}: {error}");
        }
    }

    #[test]
    fn named_keys_are_idents() {
        let key: ChoiceKey = "yes".parse().unwrap();
        assert!(!key.is_index());
        assert_eq!(key.as_ident().map(Ident::as_str), Some("yes"));
        let ident: Ident = "no".parse().unwrap();
        assert_eq!(ChoiceKey::from(ident), "no");
    }

    #[test]
    fn hashes_as_its_string() {
        use std::collections::HashSet;
        let keys: HashSet<ChoiceKey> = [ChoiceKey::from_index(0), "yes".parse().unwrap()].into();
        assert!(keys.contains("0"));
        assert!(keys.contains("yes"));
        assert!(!keys.contains("no"));
    }
}

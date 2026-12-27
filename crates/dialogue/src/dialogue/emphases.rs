//! The kinds of emphasis a dialogue declares (`emphases` in a dialogue file), which its
//! `<em kind=...>` tags name.

use super::ident::{IDENT_RULE, ident_newtype};

use indexmap::IndexSet;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};

ident_newtype! {
    /// The name of a kind of emphasis, one of `emphases` in a dialogue file, by which an
    /// `<em kind=...>` names it. It follows the rule for every name.
    pub struct EmphasisName(Ident);
    error = ParseEmphasisNameError;
}

/// Why a string cannot be an [`EmphasisName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseEmphasisNameError {
    #[error("the name of an emphasis must not be empty")]
    Empty,
    #[error("the name of an emphasis '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

/// The kinds of emphasis a dialogue declares (`emphases` in a dialogue file), in the order they
/// are written. Each is declared once.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(transparent)]
pub struct Emphases(IndexSet<EmphasisName>);

/// Two kinds of emphasis of the same name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("emphasis '{0}' is declared twice")]
pub struct DuplicateEmphasisError(pub EmphasisName);

impl Emphases {
    /// Kinds declared in the order given. Fails if one is declared twice.
    pub fn new(
        names: impl IntoIterator<Item = EmphasisName>,
    ) -> Result<Self, DuplicateEmphasisError> {
        let mut set = IndexSet::new();
        for name in names {
            if let Some(name) = set.replace(name) {
                return Err(DuplicateEmphasisError(name));
            }
        }
        Ok(Self(set))
    }

    /// Whether `name` is declared.
    pub fn contains(&self, name: &str) -> bool {
        self.0.contains(name)
    }

    /// The names, in the order they are written.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &EmphasisName> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'de> Deserialize<'de> for Emphases {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Emphases::new(Vec::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_in_order() {
        let emphases: Emphases = serde_yaml::from_str("[item, danger]").unwrap();
        let names: Vec<_> = emphases.iter().map(EmphasisName::as_str).collect();
        assert_eq!(names, ["item", "danger"]);
        assert!(emphases.contains("danger"));
        assert_eq!(
            serde_yaml::to_string(&emphases).unwrap(),
            "- item\n- danger\n"
        );
    }

    #[test]
    fn errors_say_why() {
        for (yaml, expected) in [
            ("[a, b, a]", "emphasis 'a' is declared twice"),
            ("[a b]", "'a b' is not an identifier"),
            ("['']", "must not be empty"),
            ("a", "expected a sequence"),
        ] {
            let error = serde_yaml::from_str::<Emphases>(yaml).unwrap_err();
            assert!(error.to_string().contains(expected), "{yaml}: {error}");
        }
    }
}

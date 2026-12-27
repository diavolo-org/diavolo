use super::imports::{ImportName, ParseImportNameError};

use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::str::FromStr;

/// A name as a dialogue file refers to it: of something the file declares itself (`buy`), or,
/// after the name of an import and a `.`, of something that file declares (`shop.buy`).
///
/// It names a node ([`NodeKey`](crate::NodeKey)) in a `call`, an event
/// ([`EventName`](crate::EventName)) in an `emit` or an `await`, a record type
/// ([`TypeName`](crate::TypeName)) wherever a type is written, and a kind of emphasis
/// ([`EmphasisName`](crate::EmphasisName)) in an `<em>` tag.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Qualified<N> {
    /// The import the name is declared in, `None` for the file itself.
    pub import: Option<ImportName>,
    pub name: N,
}

/// Why a string is not a [`Qualified`] name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseQualifiedError<E> {
    /// What is before the `.` is not the name of an import.
    #[error(transparent)]
    Import(ParseImportNameError),
    /// The name itself is not one.
    #[error(transparent)]
    Name(E),
}

/// A name the file declares itself.
impl<N> From<N> for Qualified<N> {
    fn from(name: N) -> Self {
        Self { import: None, name }
    }
}

impl<N: Display> Display for Qualified<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(import) = &self.import {
            write!(f, "{import}.")?;
        }
        self.name.fmt(f)
    }
}

impl<N: FromStr> FromStr for Qualified<N> {
    type Err = ParseQualifiedError<N::Err>;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (import, name) = match s.split_once('.') {
            Some((import, name)) => {
                let import = import.parse().map_err(ParseQualifiedError::Import)?;
                (Some(import), name)
            }
            None => (None, s),
        };
        let name = name.parse().map_err(ParseQualifiedError::Name)?;
        Ok(Self { import, name })
    }
}

impl<N: Display> Serialize for Qualified<N> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de, N> Deserialize<'de> for Qualified<N>
where
    N: FromStr,
    N::Err: Display,
{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeKey, TypeName};

    #[test]
    fn reads_and_writes_names() {
        let own: Qualified<NodeKey> = "buy".parse().unwrap();
        assert_eq!(own, Qualified::from("buy".parse::<NodeKey>().unwrap()));
        let imported: Qualified<NodeKey> = "shop.buy".parse().unwrap();
        assert_eq!(imported.import.as_deref(), Some("shop"));
        assert_eq!(imported.name, "buy");
        for name in ["buy", "shop.buy"] {
            assert_eq!(
                name.parse::<Qualified<NodeKey>>().unwrap().to_string(),
                name
            );
        }
        assert!("game.Quest".parse::<Qualified<TypeName>>().is_ok());
    }

    #[test]
    fn refuses_what_is_not_a_name() {
        for name in ["", ".", ".buy", "shop.", "a.b.c", "1.buy", "shop. buy"] {
            assert!(name.parse::<Qualified<NodeKey>>().is_err(), "{name}");
        }
        assert!("game.quest".parse::<Qualified<TypeName>>().is_err());
    }
}

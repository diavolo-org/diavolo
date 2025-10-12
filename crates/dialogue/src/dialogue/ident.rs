//! The one rule for the names a dialogue file gives: node names, line ids, item keys and
//! param names.

use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

/// How a name is written, for error messages and docs.
pub(crate) const IDENT_RULE: &str =
    "it must start with an ASCII letter or `_`, and contain only ASCII letters, digits and `_`";

/// A name in a dialogue file: it starts with an ASCII letter or `_`, and goes on with ASCII
/// letters, digits or `_` (`^[A-Za-z_][A-Za-z0-9_]*$`). Every way to make one from a string
/// checks this.
///
/// It is the common part of [`NodeKey`](crate::NodeKey), [`LineId`](crate::LineId),
/// [`ItemKey`](crate::ItemKey) and [`ParamName`](crate::ParamName), which wrap it and add
/// their own rules where they need them. Such a name is also a JavaScript identifier, so it
/// can be used as `lines.<id>` or as a variable; whether it is free to use as a variable (not
/// a reserved word or a global) is checked only where it is one, by `ParamName`.
///
/// It hashes, compares and orders as its string, so a map keyed by it (or by a type wrapping
/// it) can be looked up with a `&str`.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Serialize)]
#[serde(transparent)]
pub struct Ident(String);

/// Why a string cannot be an [`Ident`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseIdentError {
    #[error("name must not be empty")]
    Empty,
    #[error("'{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

impl Ident {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

impl TryFrom<String> for Ident {
    type Error = ParseIdentError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        if s.is_empty() {
            Err(ParseIdentError::Empty)
        } else if !is_ident(&s) {
            Err(ParseIdentError::NotIdentifier(s))
        } else {
            Ok(Ident(s))
        }
    }
}

impl FromStr for Ident {
    type Err = ParseIdentError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.to_owned().try_into()
    }
}

impl<'de> Deserialize<'de> for Ident {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl From<Ident> for String {
    fn from(ident: Ident) -> Self {
        ident.0
    }
}

impl fmt::Display for Ident {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

impl Deref for Ident {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Ident {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for Ident {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Ident {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Ident {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// Defines a newtype over [`Ident`] for one kind of name, with everything that makes it behave
/// as its string.
///
/// ```ignore
/// ident_newtype! {
///     /// Docs of the type.
///     pub struct NodeKey(Ident);
///     error = ParseNodeKeyError;
///     // Optional: a further rule, `fn(Ident) -> Result<Ident, ParseNodeKeyError>`.
///     check = check_node_key;
/// }
/// ```
///
/// The error type is written by hand, so each kind of name words its own messages, and it must
/// have the variants `Empty` and `NotIdentifier(String)`: the macro converts a
/// [`ParseIdentError`] into them. Making the name from a string (`TryFrom<String>`, `FromStr`,
/// `Deserialize`) checks the rule of [`Ident`], then `check` if given.
///
/// The type hashes, compares and orders as its string, so a map keyed by it can be looked up
/// with a `&str` (`Borrow<str>`), and it displays with the formatter's width and alignment.
macro_rules! ident_newtype {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident(Ident);
        error = $error:ty;
        $(check = $check:path;)?
    ) => {
        $(#[$meta])*
        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, ::serde::Serialize)]
        #[serde(transparent)]
        $vis struct $name($crate::dialogue::ident::Ident);

        impl $name {
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }

            pub fn as_ident(&self) -> &$crate::dialogue::ident::Ident {
                &self.0
            }

            pub fn into_inner(self) -> String {
                self.0.into_inner()
            }
        }

        impl From<$crate::dialogue::ident::ParseIdentError> for $error {
            fn from(error: $crate::dialogue::ident::ParseIdentError) -> Self {
                match error {
                    $crate::dialogue::ident::ParseIdentError::Empty => Self::Empty,
                    $crate::dialogue::ident::ParseIdentError::NotIdentifier(s) => {
                        Self::NotIdentifier(s)
                    }
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = $error;

            fn try_from(s: String) -> Result<Self, Self::Error> {
                let ident = $crate::dialogue::ident::Ident::try_from(s)?;
                $(let ident = $check(ident)?;)?
                Ok($name(ident))
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = $error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                s.to_owned().try_into()
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: ::serde::Deserializer<'de>,
            {
                <String as ::serde::Deserialize>::deserialize(deserializer)?
                    .try_into()
                    .map_err(::serde::de::Error::custom)
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> Self {
                name.into_inner()
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.pad(self.as_str())
            }
        }

        impl ::std::ops::Deref for $name {
            type Target = str;

            fn deref(&self) -> &str {
                self.as_str()
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        /// Lets a map keyed by this type be looked up with a `&str`. It hashes and compares as
        /// its string, as `Borrow` requires.
        impl ::std::borrow::Borrow<str> for $name {
            fn borrow(&self) -> &str {
                self.as_str()
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.as_str() == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.as_str() == *other
            }
        }
    };
}

pub(crate) use ident_newtype;

/// Whether `s` is a name: it starts with an ASCII letter or `_`, and goes on with ASCII
/// letters, digits or `_` (`^[A-Za-z_][A-Za-z0-9_]*$`). The empty string is not one.
fn is_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    bytes
        .next()
        .is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
        && bytes.all(|b| b == b'_' || b.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idents_are_accepted() {
        for s in ["a", "_", "_a", "A1", "buy_potion", "step2", "if", "next"] {
            assert!(is_ident(s), "{s:?}");
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names that are refused")]
    fn non_idents_are_rejected() {
        for s in [
            "", "1a", "0", "a-b", "a.b", "a b", " a", "a ", "$a", "a$", "購入", "café", "a\n", "ａ",
        ] {
            assert!(!is_ident(s), "{s:?}");
        }
    }

    #[test]
    fn parsing_checks_the_rule() {
        assert_eq!("".parse::<Ident>(), Err(ParseIdentError::Empty));
        assert_eq!(
            "a-b".parse::<Ident>(),
            Err(ParseIdentError::NotIdentifier("a-b".to_owned()))
        );
        let ident: Ident = "buy_potion".parse().unwrap();
        assert_eq!(ident, "buy_potion");
        assert_eq!(String::from(ident), "buy_potion");
    }

    #[test]
    fn serde_is_transparent_and_checked() {
        let ident: Ident = serde_yaml::from_str("step2").unwrap();
        assert_eq!(serde_yaml::to_string(&ident).unwrap(), "step2\n");
        let error = serde_yaml::from_str::<Ident>("'a b'").unwrap_err();
        assert!(
            error.to_string().contains("is not an identifier"),
            "{error}"
        );
    }

    #[test]
    fn behaves_as_its_string() {
        let ident: Ident = "top".parse().unwrap();
        assert_eq!(format!("{ident:>5}"), "  top");
        let map: std::collections::HashMap<Ident, u8> = [(ident, 1)].into();
        assert_eq!(map.get("top"), Some(&1));
    }
}

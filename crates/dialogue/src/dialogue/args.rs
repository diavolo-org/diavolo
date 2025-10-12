mod arg_name;
mod arg_var;

pub use arg_name::{ArgName, ParseArgNameError};
pub use arg_var::{ArgType, ArgVar, Mutability, ParseArgTypeError, ParseArgVarError};

use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The args a dialogue declares (`args` in a dialogue file), in declaration order. Each name
/// is declared once.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Args(IndexMap<ArgName, ArgVar>);

/// Two declarations of the same arg.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("arg '{0}' is declared twice")]
pub struct DuplicateArgError(pub ArgName);

impl Args {
    /// Args declared in the order given. Fails if a name is declared twice.
    pub fn new(
        args: impl IntoIterator<Item = (ArgName, ArgVar)>,
    ) -> Result<Self, DuplicateArgError> {
        let mut map = IndexMap::new();
        for (name, var) in args {
            match map.entry(name) {
                Entry::Occupied(entry) => return Err(DuplicateArgError(entry.key().clone())),
                Entry::Vacant(entry) => {
                    entry.insert(var);
                }
            }
        }
        Ok(Args(map))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The declaration of the arg named `name`.
    pub fn get(&self, name: &str) -> Option<&ArgVar> {
        self.0.get(name)
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// Names and declarations, in declaration order.
    pub fn iter(&self) -> ArgsIter<'_> {
        ArgsIter(self.0.iter())
    }

    /// Names, in declaration order.
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &ArgName> + Clone {
        self.0.keys()
    }
}

/// The names and declarations of [`Args`], in declaration order. Made by [`Args::iter`].
#[derive(Debug, Clone)]
pub struct ArgsIter<'a>(indexmap::map::Iter<'a, ArgName, ArgVar>);

impl<'a> Iterator for ArgsIter<'a> {
    type Item = (&'a ArgName, &'a ArgVar);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl ExactSizeIterator for ArgsIter<'_> {}

impl DoubleEndedIterator for ArgsIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back()
    }
}

impl<'a> IntoIterator for &'a Args {
    type Item = (&'a ArgName, &'a ArgVar);
    type IntoIter = ArgsIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Serialize for Args {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (name, var) in self {
            map.serialize_entry(name, var)?;
        }
        map.end()
    }
}

/// Written by hand so that a name declared twice is an error, not the later one silently
/// replacing the earlier: neither `serde_yaml` nor `IndexMap` reports it.
impl<'de> Deserialize<'de> for Args {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Args;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of arg names to arg types")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut args = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(name) = map.next_key::<ArgName>()? {
                    match args.entry(name) {
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(DuplicateArgError(entry.key().clone())));
                        }
                        Entry::Vacant(entry) => {
                            entry.insert(map.next_value::<ArgVar>()?);
                        }
                    }
                }
                Ok(Args(args))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> ArgName {
        s.parse().unwrap()
    }

    fn var(s: &str) -> ArgVar {
        s.parse().unwrap()
    }

    #[test]
    fn keeps_declaration_order_and_round_trips() {
        let yaml = "gold: mut integer\nname: string\nalive: boolean\n";
        let args: Args = serde_yaml::from_str(yaml).unwrap();
        let names: Vec<_> = args.keys().map(ArgName::as_str).collect();
        assert_eq!(names, ["gold", "name", "alive"]);
        assert_eq!(args.get("gold"), Some(&var("mut integer")));
        assert_eq!(serde_yaml::to_string(&args).unwrap(), yaml);
    }

    #[test]
    fn a_name_declared_twice_is_rejected() {
        let error = serde_yaml::from_str::<Args>("gold: integer\ngold: string\n").unwrap_err();
        assert!(
            error.to_string().contains("arg 'gold' is declared twice"),
            "{error}"
        );
        assert_eq!(
            Args::new([
                (name("gold"), var("integer")),
                (name("gold"), var("string"))
            ]),
            Err(DuplicateArgError(name("gold")))
        );
    }

    #[test]
    fn new_keeps_order() {
        let args = Args::new([(name("b"), var("string")), (name("a"), var("number"))]).unwrap();
        let names: Vec<_> = args.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
        assert_eq!(args.len(), 2);
    }
}

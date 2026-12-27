mod param_name;
mod param_path;
mod param_var;

pub use param_name::{ParamName, ParseParamNameError};
pub use param_path::{ParamPath, ParamPathError, ParseParamPathError};
pub use param_var::{Mutability, ParamType, ParamVar, ParseParamTypeError, ParseParamVarError};

use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The params a dialogue declares (`params` in a dialogue file), in declaration order. Each name
/// is declared once.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Params(IndexMap<ParamName, ParamVar>);

/// Two declarations of the same param.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("param '{0}' is declared twice")]
pub struct DuplicateParamError(pub ParamName);

impl Params {
    /// Params declared in the order given. Fails if a name is declared twice.
    pub fn new(
        params: impl IntoIterator<Item = (ParamName, ParamVar)>,
    ) -> Result<Self, DuplicateParamError> {
        let mut map = IndexMap::new();
        for (name, var) in params {
            match map.entry(name) {
                Entry::Occupied(entry) => return Err(DuplicateParamError(entry.key().clone())),
                Entry::Vacant(entry) => {
                    entry.insert(var);
                }
            }
        }
        Ok(Params(map))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The declaration of the param named `name`.
    pub fn get(&self, name: &str) -> Option<&ParamVar> {
        self.0.get(name)
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// Names and declarations, in declaration order.
    pub fn iter(&self) -> ParamsIter<'_> {
        ParamsIter(self.0.iter())
    }

    /// Names, in declaration order.
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &ParamName> + Clone {
        self.0.keys()
    }
}

/// The names and declarations of [`Params`], in declaration order. Made by [`Params::iter`].
#[derive(Debug, Clone)]
pub struct ParamsIter<'a>(indexmap::map::Iter<'a, ParamName, ParamVar>);

impl<'a> Iterator for ParamsIter<'a> {
    type Item = (&'a ParamName, &'a ParamVar);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl ExactSizeIterator for ParamsIter<'_> {}

impl DoubleEndedIterator for ParamsIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back()
    }
}

impl<'a> IntoIterator for &'a Params {
    type Item = (&'a ParamName, &'a ParamVar);
    type IntoIter = ParamsIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Serialize for Params {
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
impl<'de> Deserialize<'de> for Params {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Params;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of param names to param types")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut params = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(name) = map.next_key::<ParamName>()? {
                    match params.entry(name) {
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(DuplicateParamError(
                                entry.key().clone(),
                            )));
                        }
                        Entry::Vacant(entry) => {
                            entry.insert(map.next_value::<ParamVar>()?);
                        }
                    }
                }
                Ok(Params(params))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> ParamName {
        s.parse().unwrap()
    }

    fn var(s: &str) -> ParamVar {
        s.parse().unwrap()
    }

    #[test]
    fn keeps_declaration_order_and_round_trips() {
        let yaml = "gold: mut integer\nname: string\nalive: boolean\n";
        let params: Params = serde_yaml::from_str(yaml).unwrap();
        let names: Vec<_> = params.keys().map(ParamName::as_str).collect();
        assert_eq!(names, ["gold", "name", "alive"]);
        assert_eq!(params.get("gold"), Some(&var("mut integer")));
        assert_eq!(serde_yaml::to_string(&params).unwrap(), yaml);
    }

    #[test]
    fn a_name_declared_twice_is_rejected() {
        let error = serde_yaml::from_str::<Params>("gold: integer\ngold: string\n").unwrap_err();
        assert!(
            error.to_string().contains("param 'gold' is declared twice"),
            "{error}"
        );
        assert_eq!(
            Params::new([
                (name("gold"), var("integer")),
                (name("gold"), var("string"))
            ]),
            Err(DuplicateParamError(name("gold")))
        );
    }

    #[test]
    fn new_keeps_order() {
        let params = Params::new([(name("b"), var("string")), (name("a"), var("number"))]).unwrap();
        let names: Vec<_> = params.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
        assert_eq!(params.len(), 2);
    }
}

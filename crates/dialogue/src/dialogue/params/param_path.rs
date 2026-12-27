use super::{ParamName, ParamType, Params, ParseParamNameError};
use crate::dialogue::ident::{Ident, ParseIdentError};
use crate::dialogue::qualified::Qualified;
use crate::dialogue::type_scope::TypeScope;
use crate::dialogue::types::TypeName;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A param, or a value in it: what a `set` line changes, written `gold`, `bag.potion` or
/// `player.bag.potion`. Each name after the first is a key of a map or a field of a record.
///
/// A value in a list cannot be named: a list is changed only as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParamPath {
    pub param: ParamName,
    /// The names that lead from the param to the value, none for the param itself.
    pub path: Vec<Ident>,
}

/// Why a string cannot be a [`ParamPath`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseParamPathError {
    #[error(transparent)]
    Param(#[from] ParseParamNameError),
    #[error("in '{path}': {error}")]
    Name {
        path: String,
        error: ParseIdentError,
    },
}

/// Why a [`ParamPath`] names nothing that a dialogue can change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParamPathError {
    #[error("param '{0}' is not declared under `params`")]
    Undeclared(ParamName),
    #[error("param '{0}' is not declared `mut`")]
    NotMutable(ParamName),
    #[error("type '{ty}' has no field '{field}'")]
    UnknownField {
        ty: Qualified<TypeName>,
        field: Ident,
    },
    #[error("'{at}' is a list, which is changed only as a whole")]
    InList { at: ParamPath },
    #[error("'{at}' is of type {ty}, which holds no other values")]
    InScalar { at: ParamPath, ty: ParamType },
    /// Reported on its own where the type is written.
    #[error("type '{0}' is not declared under `types`")]
    UndeclaredType(Qualified<TypeName>),
}

impl ParamPath {
    /// Whether `other` is a value in the one this names. Not so for itself.
    pub fn contains(&self, other: &ParamPath) -> bool {
        self.param == other.param
            && self.path.len() < other.path.len()
            && other.path.starts_with(&self.path)
    }

    /// The type of what the path names, one of `params`, which must be `mut`. It comes with what
    /// the names in it refer to, as a record's fields may be written in another file than
    /// `types` is of.
    pub fn resolve<'t>(
        &self,
        params: &'t Params,
        types: &'t TypeScope,
    ) -> Result<(&'t ParamType, &'t TypeScope), ParamPathError> {
        let var = params
            .get(&self.param)
            .ok_or_else(|| ParamPathError::Undeclared(self.param.clone()))?;
        if !var.is_mutable() {
            return Err(ParamPathError::NotMutable(self.param.clone()));
        }
        let mut resolved = (var.param_type(), types);
        for (index, name) in self.path.iter().enumerate() {
            let at = || ParamPath {
                param: self.param.clone(),
                path: self.path[..index].to_vec(),
            };
            let (ty, types) = resolved;
            resolved = match ty {
                ParamType::Map(inner) => (&**inner, types),
                ParamType::Record(record_name) => {
                    let (record, types) = types
                        .record(record_name)
                        .ok_or_else(|| ParamPathError::UndeclaredType(record_name.clone()))?;
                    let field = record
                        .get(name)
                        .ok_or_else(|| ParamPathError::UnknownField {
                            ty: record_name.clone(),
                            field: name.clone(),
                        })?;
                    (&field.ty, types)
                }
                ParamType::List(_) => return Err(ParamPathError::InList { at: at() }),
                scalar => {
                    return Err(ParamPathError::InScalar {
                        at: at(),
                        ty: scalar.clone(),
                    });
                }
            };
        }
        Ok(resolved)
    }
}

impl fmt::Display for ParamPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.param)?;
        self.path.iter().try_for_each(|name| write!(f, ".{name}"))
    }
}

impl FromStr for ParamPath {
    type Err = ParseParamPathError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut names = s.split('.');
        let param = names.next().unwrap_or_default().parse()?;
        let path = names
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|error| ParseParamPathError::Name {
                path: s.to_owned(),
                error,
            })?;
        Ok(Self { param, path })
    }
}

impl From<ParamName> for ParamPath {
    fn from(param: ParamName) -> Self {
        Self {
            param,
            path: Vec::new(),
        }
    }
}

impl Serialize for ParamPath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ParamPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

use super::events::Event;
use super::imports::{ImportName, Imports};
use super::params::{ParamType, Params};
use super::qualified::Qualified;
use super::types::{RecordType, TypeName, Types};

use indexmap::IndexMap;
use std::collections::HashSet;
use std::sync::Arc;

/// What the names of record types written in one file refer to: the types it declares, and
/// those of the files it imports.
///
/// The same name can refer to different types in two files, so a type goes together with the
/// scope of the file it is written in. Cheap to clone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TypeScope(Arc<Inner>);

#[derive(Debug, PartialEq, Default)]
struct Inner {
    types: Types,
    imports: IndexMap<ImportName, TypeScope>,
}

impl TypeScope {
    pub(crate) fn new(types: &Types, imports: &Imports) -> Self {
        Self(Arc::new(Inner {
            types: types.clone(),
            imports: imports
                .iter()
                .filter_map(|(name, import)| {
                    Some((name.clone(), import.file()?.type_scope().clone()))
                })
                .collect(),
        }))
    }

    /// The record type `name` refers to, and the scope its own fields are written in. Always
    /// found for a type written in the file of the scope.
    pub fn record(&self, name: &Qualified<TypeName>) -> Option<(&RecordType, &TypeScope)> {
        let scope = match &name.import {
            None => self,
            Some(import) => self.0.imports.get(import)?,
        };
        Some((scope.0.types.get(&name.name)?, scope))
    }
}

/// Whether two declarations of an event, each with the scope it is written in, are the same:
/// they have params of the same names and types, and a result of the same type. What a record
/// type is called does not matter, only its fields.
pub(crate) fn same_event(a: (&Event, &TypeScope), b: (&Event, &TypeScope)) -> bool {
    let mut same = Same::default();
    let ((a, a_scope), (b, b_scope)) = (a, b);
    same.params((a.params(), a_scope), (b.params(), b_scope))
        && match (a.result(), b.result()) {
            (Some(a), Some(b)) => same.types((a, a_scope), (b, b_scope)),
            (None, None) => true,
            _ => false,
        }
}

/// Compares types, remembering the record types found to be the same, so that each two are
/// compared once however often they are used.
#[derive(Default)]
struct Same(HashSet<(*const RecordType, *const RecordType)>);

impl Same {
    fn params(&mut self, a: (&Params, &TypeScope), b: (&Params, &TypeScope)) -> bool {
        a.0.len() == b.0.len()
            && a.0.iter().all(|(name, var)| {
                b.0.get(name).is_some_and(|other| {
                    self.types((var.param_type(), a.1), (other.param_type(), b.1))
                })
            })
    }

    fn types(&mut self, a: (&ParamType, &TypeScope), b: (&ParamType, &TypeScope)) -> bool {
        match (a.0, b.0) {
            (ParamType::Map(x), ParamType::Map(y)) | (ParamType::List(x), ParamType::List(y)) => {
                self.types((x, a.1), (y, b.1))
            }
            (ParamType::Record(x), ParamType::Record(y)) => {
                match (a.1.record(x), b.1.record(y)) {
                    (Some(x), Some(y)) => self.records(x, y),
                    // Reported as an undeclared type.
                    _ => true,
                }
            }
            (x, y) => x == y,
        }
    }

    fn records(&mut self, a: (&RecordType, &TypeScope), b: (&RecordType, &TypeScope)) -> bool {
        // Marked before its fields are compared: a type that contains itself, reported as such,
        // must not be compared without end.
        if std::ptr::eq(a.0, b.0) || !self.0.insert((a.0, b.0)) {
            return true;
        }
        a.0.len() == b.0.len()
            && a.0.iter().all(|(name, field)| {
                b.0.get(name).is_some_and(|other| {
                    field.optional == other.optional
                        && self.types((&field.ty, a.1), (&other.ty, b.1))
                })
            })
    }
}

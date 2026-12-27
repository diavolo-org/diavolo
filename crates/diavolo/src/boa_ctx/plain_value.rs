use boa_engine::JsValue;
use std::fmt;

/// What an expression gave, as far as a line reads it where only a number or a boolean will do.
/// Displays as the value it was, for errors.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlainValue {
    kind: Kind,
    shown: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Bool(bool),
    Number(f64),
    Other,
}

impl PlainValue {
    pub(super) fn new(value: &JsValue) -> Self {
        let kind = if let Some(value) = value.as_boolean() {
            Kind::Bool(value)
        } else {
            value.as_number().map_or(Kind::Other, Kind::Number)
        };
        Self {
            kind,
            shown: value.display().to_string(),
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self.kind {
            Kind::Bool(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn as_number(&self) -> Option<f64> {
        match self.kind {
            Kind::Number(n) => Some(n),
            _ => None,
        }
    }
}

impl fmt::Display for PlainValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown)
    }
}

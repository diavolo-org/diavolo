use super::events::EventName;
use super::imports::ImportName;
use super::node_key::NodeKey;
use super::types::TypeName;

use std::fmt::Display;

/// A line of a dialogue: its node and its index within that node, counted from 0.
///
/// Always names an existing line, so it is used where a line is reported, such as in
/// validation errors. Only this crate makes one, which keeps that so. Displayed as
/// `node[index]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LineLocation {
    node_key: NodeKey,
    index: usize,
}

impl LineLocation {
    /// The caller must make sure `node_key` names a node and `index` one of its lines.
    pub(crate) fn new(node_key: NodeKey, index: usize) -> Self {
        LineLocation { node_key, index }
    }

    /// The node the line belongs to.
    pub fn node_key(&self) -> &NodeKey {
        &self.node_key
    }

    /// The line's index within its node, counted from 0.
    pub fn index(&self) -> usize {
        self.index
    }
}

impl Display for LineLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}[{}]", self.node_key, self.index)
    }
}

/// Where a validation error was found: at a line, or in the declarations of params, types,
/// events or imports.
///
/// Displayed as the line (`main[2]`) or as the path of the declaration in the file (`params`,
/// `nodes.shop.params`, `nodes.shop.mutates`, `types.Quest`, `events.start_battle`, `imports.shop`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DialogueLocation {
    /// A line.
    Line(LineLocation),
    /// The dialogue's `params`.
    Params,
    /// The `params` of a node, which always exists.
    NodeParams(NodeKey),
    /// The `mutates` of a node, which always exists.
    NodeMutates(NodeKey),
    /// A record type under `types`, which is always declared.
    Type(TypeName),
    /// An event under `events`, which is always declared.
    Event(EventName),
    /// An import under `imports`, which is always declared.
    Import(ImportName),
}

impl DialogueLocation {
    /// The line, if it is at one.
    pub fn line(&self) -> Option<&LineLocation> {
        match self {
            DialogueLocation::Line(line) => Some(line),
            _ => None,
        }
    }
}

impl From<LineLocation> for DialogueLocation {
    fn from(line: LineLocation) -> Self {
        DialogueLocation::Line(line)
    }
}

impl PartialEq<LineLocation> for DialogueLocation {
    fn eq(&self, other: &LineLocation) -> bool {
        self.line() == Some(other)
    }
}

impl Display for DialogueLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DialogueLocation::Line(line) => line.fmt(f),
            DialogueLocation::Params => f.write_str("params"),
            DialogueLocation::NodeParams(node) => write!(f, "nodes.{node}.params"),
            DialogueLocation::NodeMutates(node) => write!(f, "nodes.{node}.mutates"),
            DialogueLocation::Type(name) => write!(f, "types.{name}"),
            DialogueLocation::Event(name) => write!(f, "events.{name}"),
            DialogueLocation::Import(name) => write!(f, "imports.{name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display() {
        assert_eq!(LineLocation::new(NodeKey::main(), 2).to_string(), "main[2]");
    }

    #[test]
    fn locations_outside_lines_are_paths() {
        let line = LineLocation::new(NodeKey::main(), 2);
        assert_eq!(DialogueLocation::from(line.clone()).to_string(), "main[2]");
        assert_eq!(DialogueLocation::from(line.clone()), line);
        assert_eq!(DialogueLocation::Params.to_string(), "params");
        assert_eq!(DialogueLocation::Params.line(), None);
        assert_eq!(
            DialogueLocation::NodeParams(NodeKey::main()).to_string(),
            "nodes.main.params"
        );
        assert_eq!(
            DialogueLocation::Type("Quest".parse().unwrap()).to_string(),
            "types.Quest"
        );
        assert_eq!(
            DialogueLocation::Event("start_battle".parse().unwrap()).to_string(),
            "events.start_battle"
        );
    }

    #[test]
    fn accessors() {
        let location = LineLocation::new(NodeKey::main(), 2);
        assert_eq!(location.node_key(), &NodeKey::main());
        assert_eq!(location.index(), 2);
    }
}

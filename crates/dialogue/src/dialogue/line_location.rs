use super::node_key::NodeKey;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display() {
        assert_eq!(LineLocation::new(NodeKey::main(), 2).to_string(), "main[2]");
    }

    #[test]
    fn accessors() {
        let location = LineLocation::new(NodeKey::main(), 2);
        assert_eq!(location.node_key(), &NodeKey::main());
        assert_eq!(location.index(), 2);
    }
}

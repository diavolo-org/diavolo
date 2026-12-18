use dialogue::NodeKey;

/// Where execution is within a called node: the node, and the line being run.
///
/// A freshly called node starts before its first line; [`advance`](Self::advance) moves to
/// line 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub node_key: NodeKey,
    pub line_position: LinePosition,
}

impl Cursor {
    /// A cursor before the first line of `node_key`.
    pub(crate) fn start(node_key: NodeKey) -> Self {
        Cursor {
            node_key,
            line_position: LinePosition::BEFORE_START,
        }
    }

    pub(crate) fn advance(&mut self) {
        self.line_position = self.line_position.next();
    }

    pub(crate) fn goto(&mut self, index: usize) {
        self.line_position = LinePosition::at(index);
    }
}

/// A line index within a node, or the position before its first line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LinePosition(Option<usize>);

impl LinePosition {
    pub(crate) const BEFORE_START: Self = LinePosition(None);

    pub(crate) fn at(index: usize) -> Self {
        LinePosition(Some(index))
    }

    /// The line index, or `None` before the first line.
    pub(crate) fn index(self) -> Option<usize> {
        self.0
    }

    /// The following position: line 0 before the start, otherwise the next line.
    pub(crate) fn next(self) -> Self {
        LinePosition(Some(self.0.map_or(0, |index| index + 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_position_next() {
        assert_eq!(LinePosition::BEFORE_START.next(), LinePosition::at(0));
        assert_eq!(LinePosition::at(3).next(), LinePosition::at(4));
        assert_eq!(LinePosition::BEFORE_START.index(), None);
        assert_eq!(LinePosition::at(3).index(), Some(3));
    }

    #[test]
    fn cursor_moves() {
        let mut cursor = Cursor::start(NodeKey::main());
        assert_eq!(cursor.line_position.index(), None);
        cursor.advance();
        assert_eq!(cursor.line_position.index(), Some(0));
        cursor.goto(5);
        assert_eq!(cursor.line_position.index(), Some(5));
    }
}

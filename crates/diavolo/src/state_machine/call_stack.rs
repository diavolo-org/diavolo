use super::cursor::{Cursor, LinePosition};
use dialogue::NodeKey;

/// One called node on the [`CallStack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    pub cursor: Cursor,
    /// Which visit of the caller's `call` line made this call, as an index into that line's
    /// visits; `None` for `main`, which nothing called. The caller line may be visited again
    /// before this frame returns (when a node calls itself), so its last visit is not enough.
    pub caller_visit: Option<usize>,
}

#[derive(Debug, Default)]
pub(crate) struct CallStack(Vec<Frame>);

impl CallStack {
    pub(crate) fn call(&mut self, node_key: NodeKey, caller_visit: Option<usize>) {
        const MAX_DEPTH: usize = 1024;
        if self.0.len() >= MAX_DEPTH {
            panic!("Maximum call stack depth ({}) exceeded.", MAX_DEPTH);
        }
        self.0.push(Frame {
            cursor: Cursor::start(node_key),
            caller_visit,
        });
    }

    /// Removes the current frame, returning it.
    pub(crate) fn pop(&mut self) -> Option<Frame> {
        self.0.pop()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn advance(&mut self) {
        self.last_mut().cursor.advance();
    }

    pub(crate) fn goto(&mut self, index: usize) {
        self.last_mut().cursor.goto(index);
    }

    pub(crate) fn cursor(&self) -> &Cursor {
        &self.last().cursor
    }

    pub(crate) fn current_node_key(&self) -> &NodeKey {
        &self.cursor().node_key
    }

    pub(crate) fn current_line_position(&self) -> LinePosition {
        self.cursor().line_position
    }

    fn last(&self) -> &Frame {
        self.0.last().expect(EMPTY_ERROR)
    }

    fn last_mut(&mut self) -> &mut Frame {
        self.0.last_mut().expect(EMPTY_ERROR)
    }
}

const EMPTY_ERROR: &str = "CallStack should have at least one element";

use super::cursor::{Cursor, LinePosition};
use dialogue::NodeKey;

/// Which call of a node a [`Frame`] is. Each call gets a larger id than every call before it,
/// so a frame's nested calls have larger ids than it, and calls made before it smaller ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FrameId(u64);

impl FrameId {
    /// The largest id: with it, the latest visit of every frame counts.
    #[cfg(test)]
    pub(crate) const MAX: Self = FrameId(u64::MAX);
}

/// One called node on the [`CallStack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    pub id: FrameId,
    pub cursor: Cursor,
}

#[derive(Debug, Default)]
pub(crate) struct CallStack {
    frames: Vec<Frame>,
    /// The id the next call gets.
    next_id: u64,
}

impl CallStack {
    pub(crate) fn call(&mut self, node_key: NodeKey) {
        const MAX_DEPTH: usize = 1024;
        if self.frames.len() >= MAX_DEPTH {
            panic!("Maximum call stack depth ({}) exceeded.", MAX_DEPTH);
        }
        let id = FrameId(self.next_id);
        self.next_id += 1;
        self.frames.push(Frame {
            id,
            cursor: Cursor::start(node_key),
        });
    }

    /// Removes the current frame, returning it.
    pub(crate) fn pop(&mut self) -> Option<Frame> {
        self.frames.pop()
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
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

    pub(crate) fn current_frame_id(&self) -> FrameId {
        self.last().id
    }

    pub(crate) fn current_node_key(&self) -> &NodeKey {
        &self.cursor().node_key
    }

    pub(crate) fn current_line_position(&self) -> LinePosition {
        self.cursor().line_position
    }

    fn last(&self) -> &Frame {
        self.frames.last().expect(EMPTY_ERROR)
    }

    fn last_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().expect(EMPTY_ERROR)
    }
}

const EMPTY_ERROR: &str = "CallStack should have at least one element";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_call_gets_a_larger_id() {
        let mut stack = CallStack::default();
        stack.call(NodeKey::main());
        let main = stack.current_frame_id();
        stack.call(NodeKey::main());
        let nested = stack.current_frame_id();
        stack.pop();
        stack.call(NodeKey::main());
        let next = stack.current_frame_id();

        assert!(main < nested);
        assert!(nested < next, "an id is not reused after its frame returns");
    }
}

pub(crate) mod cursor;

use crate::arg_value::ArgValue;
use cursor::{Cursor, LinePosition};
use dialogue::{NodeKey, ParamName};

/// Which call of a node a [`Frame`] is. Each call gets a larger id than every call before it,
/// so a frame's nested calls have larger ids than it, and calls made before it smaller ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FrameId(u64);

impl FrameId {
    /// The largest id: with it, the latest visit of every frame counts.
    #[cfg(test)]
    pub(crate) const MAX: Self = FrameId(u64::MAX);
}

/// The `call` line visit that made a [`Frame`], which its return value goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallSite {
    /// The caller's cursor at the `call` line.
    pub cursor: Cursor,
    /// The index of the visit among that line's visits.
    pub visit_index: usize,
}

/// The value each param of a called node got from the `call`, in the order the node declares
/// them. JavaScript reads them as `params.<name>`.
pub(crate) type CallParams = Vec<(ParamName, ArgValue)>;

/// One called node on the [`CallStack`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Frame {
    pub id: FrameId,
    pub cursor: Cursor,
    /// The visit that called this node, or `None` for `main` started by the runner.
    pub call_site: Option<CallSite>,
    pub params: CallParams,
}

/// Calls nested deeper than [`CallStack::MAX_DEPTH`], e.g. by a node calling itself endlessly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallStackOverflow;

impl std::fmt::Display for CallStackOverflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "maximum call stack depth ({}) exceeded",
            CallStack::MAX_DEPTH
        )
    }
}

impl std::error::Error for CallStackOverflow {}

#[derive(Debug, Default)]
pub(crate) struct CallStack {
    frames: Vec<Frame>,
    /// The id the next call gets.
    next_id: u64,
}

impl CallStack {
    pub(crate) const MAX_DEPTH: usize = 1024;

    /// Starts `node_key` in a new frame, before its first line, with its params' values.
    pub(crate) fn call(
        &mut self,
        node_key: NodeKey,
        call_site: Option<CallSite>,
        params: CallParams,
    ) -> Result<(), CallStackOverflow> {
        if self.frames.len() >= Self::MAX_DEPTH {
            return Err(CallStackOverflow);
        }
        let id = FrameId(self.next_id);
        self.next_id += 1;
        self.frames.push(Frame {
            id,
            cursor: Cursor::start(node_key),
            call_site,
            params,
        });
        Ok(())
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

    /// The current frame's cursor, `None` if no node is running.
    pub(crate) fn try_cursor(&self) -> Option<&Cursor> {
        self.frames.last().map(|frame| &frame.cursor)
    }

    pub(crate) fn current_frame_id(&self) -> FrameId {
        self.last().id
    }

    /// The current frame's params, none if no node is running.
    pub(crate) fn current_params(&self) -> &[(ParamName, ArgValue)] {
        self.frames.last().map_or(&[], |frame| &frame.params)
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
        stack.call(NodeKey::main(), None, Vec::new()).unwrap();
        let main = stack.current_frame_id();
        stack.call(NodeKey::main(), None, Vec::new()).unwrap();
        let nested = stack.current_frame_id();
        stack.pop();
        stack.call(NodeKey::main(), None, Vec::new()).unwrap();
        let next = stack.current_frame_id();

        assert!(main < nested);
        assert!(nested < next, "an id is not reused after its frame returns");
    }

    #[test]
    fn calls_past_max_depth_fail() {
        let mut stack = CallStack::default();
        for _ in 0..CallStack::MAX_DEPTH {
            stack.call(NodeKey::main(), None, Vec::new()).unwrap();
        }
        assert_eq!(
            stack.call(NodeKey::main(), None, Vec::new()),
            Err(CallStackOverflow)
        );
    }
}

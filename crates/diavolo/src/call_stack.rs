pub(crate) mod cursor;

use crate::arg_value::ArgValue;
use crate::files::NodeId;
use cursor::{Cursor, LinePosition};
use dialogue::ParamName;

/// Which call of a node a [`Frame`] is. Each call gets a larger id than every call before it,
/// so a frame's nested calls have larger ids than it, and calls made before it smaller ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FrameId(u64);

impl FrameId {
    /// An id no call gets.
    #[cfg(test)]
    pub(crate) const MAX: Self = FrameId(u64::MAX);
}

/// The visit that made a [`Frame`]: to a `call` line, which its return value goes to, or to a
/// choice, which it is opened over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallSite {
    pub caller: Caller,
    /// The caller's cursor at the line.
    pub cursor: Cursor,
    /// The call that made the visit, whose latest to the line it stays while the called node runs.
    pub frame: FrameId,
}

/// The kind of line that calls a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Caller {
    /// A `call` line. The dialogue goes on after it once the node ends.
    Call,
    /// A choice, one of whose items was selected. The dialogue goes back to it once the node
    /// ends.
    Choice,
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

impl Frame {
    /// The visit to the choice it is opened over, if a choice called it.
    fn choice_site(&self) -> Option<&CallSite> {
        (self.call_site.as_ref()).filter(|site| site.caller == Caller::Choice)
    }
}

/// Calls nested deeper than the maximum depth (1024), e.g. by a node calling itself endlessly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStackOverflow;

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

    /// Starts `node` in a new frame, before its first line, with its params' values.
    pub(crate) fn call(
        &mut self,
        node: NodeId,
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
            cursor: Cursor::start(node),
            call_site,
            params,
        });
        Ok(())
    }

    /// Every frame, `main` started by the runner first.
    pub(crate) fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// Removes the current frame, returning it.
    pub(crate) fn pop(&mut self) -> Option<Frame> {
        self.frames.pop()
    }

    /// Ends the calls down to the latest one a choice made, that one included, so that the choice
    /// is the current line again. Returns the frames removed: none if no choice made a call.
    pub(crate) fn pop_to_choice(&mut self) -> Vec<Frame> {
        let opened = (self.frames.iter()).rposition(|frame| frame.choice_site().is_some());
        opened.map_or_else(Vec::new, |index| self.frames.split_off(index))
    }

    /// The visits to choices that nodes are open over, the first opened first.
    pub(crate) fn choice_sites(&self) -> impl Iterator<Item = &CallSite> {
        self.frames.iter().filter_map(Frame::choice_site)
    }

    /// Removes every frame, returning them.
    pub(crate) fn clear(&mut self) -> Vec<Frame> {
        std::mem::take(&mut self.frames)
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

    pub(crate) fn current_node(&self) -> &NodeId {
        &self.cursor().node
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
        stack.call(NodeId::main(), None, Vec::new()).unwrap();
        let main = stack.current_frame_id();
        stack.call(NodeId::main(), None, Vec::new()).unwrap();
        let nested = stack.current_frame_id();
        stack.pop();
        stack.call(NodeId::main(), None, Vec::new()).unwrap();
        let next = stack.current_frame_id();

        assert!(main < nested);
        assert!(nested < next, "an id is not reused after its frame returns");
    }

    #[test]
    fn calls_past_max_depth_fail() {
        let mut stack = CallStack::default();
        for _ in 0..CallStack::MAX_DEPTH {
            stack.call(NodeId::main(), None, Vec::new()).unwrap();
        }
        assert_eq!(
            stack.call(NodeId::main(), None, Vec::new()),
            Err(CallStackOverflow)
        );
    }
}

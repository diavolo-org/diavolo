use super::cursor::{Cursor, LinePosition};
use dialogue::NodeKey;

use std::ops::{Deref, DerefMut};

#[derive(Debug, Default)]
pub(crate) struct CallStack(Vec<Cursor>);

impl Deref for CallStack {
    type Target = Vec<Cursor>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for CallStack {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl CallStack {
    pub(crate) fn call(&mut self, node_key: NodeKey) {
        const MAX_DEPTH: usize = 1024;
        if self.len() >= MAX_DEPTH {
            panic!("Maximum call stack depth ({}) exceeded.", MAX_DEPTH);
        }
        self.push(Cursor::start(node_key));
    }

    pub(crate) fn advance(&mut self) {
        self.last_mut().advance();
    }

    pub(crate) fn goto(&mut self, index: usize) {
        self.last_mut().goto(index);
    }

    pub(crate) fn cursor(&self) -> &Cursor {
        self.last()
    }

    pub(crate) fn current_node_key(&self) -> &NodeKey {
        &self.cursor().node_key
    }

    pub(crate) fn current_line_position(&self) -> LinePosition {
        self.cursor().line_position
    }

    fn last(&self) -> &Cursor {
        self.0.last().expect(EMPTY_ERROR)
    }

    fn last_mut(&mut self) -> &mut Cursor {
        self.0.last_mut().expect(EMPTY_ERROR)
    }
}

const EMPTY_ERROR: &str = "CallStack should have at least one element";

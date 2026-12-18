pub(crate) mod call_stack;
pub(crate) mod cursor;

use crate::clock::Timestamp;
use call_stack::CallStack;
use dialogue::{Line, LineIf, LineType, Node, Nodes};

/// Where a running dialogue is, and whether fast forward is held.
///
/// It keeps no lines itself: the queries look the current line up in the [`Nodes`] given.
#[derive(Debug, Default)]
pub(crate) struct StateMachine {
    pub call_stack: CallStack,
    /// Since when fast forward has counted, while it is on: when it was entered, or when the
    /// time held so far was last committed to the visited message.
    fast_forward: Option<Timestamp>,
}

impl StateMachine {
    pub(crate) fn is_fast_forward(&self) -> bool {
        self.fast_forward.is_some()
    }

    /// Since when fast forward has counted, `None` while it is off.
    pub(crate) fn fast_forward_since(&self) -> Option<Timestamp> {
        self.fast_forward
    }

    /// Turns fast forward on at `now`. It changes nothing if it is on already.
    pub(crate) fn enter_fast_forward(&mut self, now: Timestamp) {
        self.fast_forward.get_or_insert(now);
    }

    /// Keeps fast forward on but counts it from `now`, returning since when it had counted.
    /// `None`, and nothing changes, while it is off.
    pub(crate) fn restart_fast_forward(&mut self, now: Timestamp) -> Option<Timestamp> {
        self.fast_forward
            .as_mut()
            .map(|since| std::mem::replace(since, now))
    }

    /// Turns fast forward off, returning since when it had counted, `None` if it was off.
    pub(crate) fn release_fast_forward(&mut self) -> Option<Timestamp> {
        self.fast_forward.take()
    }

    /// Whether the current node has no line after the current position, so advancing would
    /// leave it. True also before the start of a node with no lines. False while no node runs.
    pub(crate) fn has_no_next_line(&self, nodes: &Nodes) -> bool {
        let Some(cursor) = self.call_stack.try_cursor() else {
            return false;
        };
        nodes.get(&cursor.node_key).is_some_and(|node| {
            cursor
                .line_position
                .next()
                .index()
                .is_some_and(|next| next >= node.len())
        })
    }

    /// The type of the current line, `None` before a node's first line or while no node runs.
    pub(crate) fn current_line_type<'d>(&self, nodes: &'d Nodes) -> Option<&'d LineType> {
        self.current_line(nodes).map(|line| &line.r#type)
    }

    /// The `if` of the current line, `None` if it has none or there is no current line.
    pub(crate) fn current_line_if<'d>(&self, nodes: &'d Nodes) -> Option<&'d LineIf> {
        self.current_line(nodes).and_then(|line| line.r#if.as_ref())
    }

    fn current_line<'d>(&self, nodes: &'d Nodes) -> Option<&'d Line> {
        let index = self.call_stack.try_cursor()?.line_position.index()?;
        self.current_node(nodes)?.get(index)
    }

    fn current_node<'d>(&self, nodes: &'d Nodes) -> Option<&'d Node> {
        nodes.get(&self.call_stack.try_cursor()?.node_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dialogue;
    use dialogue::NodeKey;
    use std::time::Duration;

    fn dialogue(yaml: &str) -> Dialogue {
        yaml.parse().unwrap()
    }

    fn started() -> StateMachine {
        let mut state_machine = StateMachine::default();
        state_machine
            .call_stack
            .call(NodeKey::main(), None, Vec::new())
            .unwrap();
        state_machine
    }

    fn at(secs: u64) -> Timestamp {
        Timestamp::default().after(Duration::from_secs(secs))
    }

    #[test]
    fn no_line_while_no_node_runs() {
        let dialogue = dialogue("nodes:\n  main:\n  - message: hi\n");
        let state_machine = StateMachine::default();
        assert!(state_machine.current_line_type(dialogue.nodes()).is_none());
        assert!(state_machine.current_line_if(dialogue.nodes()).is_none());
        assert!(!state_machine.has_no_next_line(dialogue.nodes()));
    }

    #[test]
    fn the_current_line_follows_the_cursor() {
        let dialogue =
            dialogue("nodes:\n  main:\n  - message: hi\n  - choice: [a]\n    if: 'true'\n");
        let nodes = dialogue.nodes();
        let mut state_machine = started();
        assert!(
            state_machine.current_line_type(nodes).is_none(),
            "before the first line"
        );

        state_machine.call_stack.advance();
        assert!(matches!(
            state_machine.current_line_type(nodes),
            Some(LineType::Message(_))
        ));
        assert!(state_machine.current_line_if(nodes).is_none());

        state_machine.call_stack.advance();
        assert!(matches!(
            state_machine.current_line_type(nodes),
            Some(LineType::Choice(_))
        ));
        assert!(state_machine.current_line_if(nodes).is_some());
    }

    #[test]
    fn has_no_next_line_on_the_last_line() {
        let dialogue = dialogue("nodes:\n  main:\n  - message: a\n  - message: b\n");
        let nodes = dialogue.nodes();
        let mut state_machine = started();
        assert!(!state_machine.has_no_next_line(nodes), "before the start");
        state_machine.call_stack.advance();
        assert!(!state_machine.has_no_next_line(nodes), "on the first line");
        state_machine.call_stack.advance();
        assert!(state_machine.has_no_next_line(nodes), "on the last line");
        state_machine.call_stack.goto(5);
        assert!(state_machine.has_no_next_line(nodes), "past the end");
    }

    #[test]
    fn a_node_without_lines_has_no_next_line_from_the_start() {
        let dialogue = dialogue("nodes:\n  main: []\n");
        assert!(started().has_no_next_line(dialogue.nodes()));
    }

    #[test]
    fn fast_forward_restarts_and_releases() {
        let mut state_machine = StateMachine::default();
        assert_eq!(state_machine.restart_fast_forward(at(1)), None);
        assert!(
            !state_machine.is_fast_forward(),
            "restarting does not turn it on"
        );

        state_machine.enter_fast_forward(at(1));
        state_machine.enter_fast_forward(at(2));
        assert_eq!(
            state_machine.fast_forward_since(),
            Some(at(1)),
            "entering again changes nothing"
        );

        assert_eq!(state_machine.restart_fast_forward(at(3)), Some(at(1)));
        assert_eq!(state_machine.fast_forward_since(), Some(at(3)));

        assert_eq!(state_machine.release_fast_forward(), Some(at(3)));
        assert!(!state_machine.is_fast_forward());
        assert_eq!(state_machine.release_fast_forward(), None);
    }
}

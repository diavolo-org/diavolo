use super::clock::Timestamp;
use super::line_state::call::Returned;
use super::line_state::choice::Selected;
use super::line_state::selection::Committed;
use super::line_state::*;
use super::runner::EvaluatedLine;
use super::call_stack::{CallParams, FrameId};
use super::call_stack::cursor::Cursor;
use boa_engine::JsValue;
use dialogue::{GotoTarget, LineId, LineType, NodeKey};

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

#[derive(Debug, Default)]
pub(crate) struct VisitingStates(HashMap<NodeKey, NodeVisits>);

impl VisitingStates {
    pub(crate) fn ensure_node(&mut self, node_key: NodeKey, node: &dialogue::Node) {
        if self.contains_key(&node_key) {
            tracing::debug!("Node already initialized for node_key: {}", node_key);
            return;
        }

        tracing::debug!("Initializing node for node_key: {}", node_key);
        let vs_node = self.entry(node_key).or_default();

        for line in node.iter() {
            vs_node.push((line.id.clone(), VisitingCounting::from(&line.r#type)));
        }
    }

    /// Records a visit to the line at `cursor` by `frame`, returning its index among the
    /// line's visits (`None` for an `exit` line, which keeps none).
    pub(crate) fn visit_line(
        &mut self,
        cursor: &Cursor,
        frame: FrameId,
        initial_fast_forward: bool,
        evaluated_line: EvaluatedLine,
        now: Timestamp,
    ) -> Option<usize> {
        let visiting_counting = self
            .get_mut(&cursor.node_key)
            .expect("Node must be initialized before visiting lines")
            .get_mut(
                cursor
                    .line_position
                    .index()
                    .expect("Line position must be initialized before visiting"),
            )
            .map(|(_, vc)| vc)
            .expect("Line must be initialized before visiting");

        let index = match visiting_counting {
            VisitingCounting::Message(states) => {
                states.push(frame, MessageState::new(
                    initial_fast_forward,
                    evaluated_line.into_message_or_panic(),
                    now,
                ))
            }
            VisitingCounting::Confirm(states) => {
                let (texts, response_texts) = evaluated_line.into_confirm_or_panic();
                states.push(frame, ConfirmState::new(
                    initial_fast_forward,
                    texts,
                    response_texts,
                    now,
                ))
            }
            VisitingCounting::Choice(states) => {
                let (choice_texts, texts) = evaluated_line.into_choice_or_panic();
                states.push(frame, ChoiceState::new(
                    initial_fast_forward,
                    choice_texts,
                    texts,
                    now,
                ))
            }
            VisitingCounting::Selection(states) => {
                let (item_texts, texts, bounds) = evaluated_line.into_selection_or_panic();
                states.push(frame, SelectionState::new(
                    initial_fast_forward,
                    item_texts,
                    texts,
                    bounds,
                    now,
                ))
            }
            VisitingCounting::Eval(states) => {
                states.push(frame, EvalState::new(evaluated_line.into_eval_or_panic(), now))
            }
            VisitingCounting::Goto(states) => {
                let (target, _line_index) = evaluated_line.into_goto_or_panic();
                states.push(frame, GotoState::new(target, now))
            }
            VisitingCounting::Call(states) => {
                let (target, args) = evaluated_line.into_call_or_panic();
                states.push(frame, CallState::new(target, args, now))
            }
            VisitingCounting::Return(states) => {
                // The value goes to the caller's `CallState`; this only checks the line type.
                let _value = evaluated_line.into_return_or_panic();
                states.push(frame, ReturnState::new(now))
            }
            VisitingCounting::Exit => {
                tracing::warn!("Visiting an Exit line does not require visiting state");
                return None;
            }
        };
        Some(index)
    }

    pub(crate) fn line_visits(&self, node_key: &NodeKey) -> Option<&LineVisits> {
        self.get(node_key).map(Deref::deref)
    }

    /// The latest visit to the line at `cursor` that `frame` can see (see
    /// [`LineStates::latest`]), if it is a `T` line.
    pub(crate) fn visiting_state_mut<T: LineState>(
        &mut self,
        cursor: &Cursor,
        frame: FrameId,
    ) -> Option<&mut T> {
        self.line_states_mut::<T>(cursor)
            .and_then(|s| s.latest_mut(frame))
    }

    /// Every visit to the line at `cursor`, if it is a `T` line.
    pub(crate) fn line_states_mut<T: LineState>(
        &mut self,
        cursor: &Cursor,
    ) -> Option<&mut LineStates<T>> {
        self.visiting_counting_mut(cursor).and_then(T::states_mut)
    }

    /// The latest visit to the line at `cursor` that `frame` can see, if it is a line that is
    /// shown, as the state of its kind.
    pub(crate) fn shown_state(&self, cursor: &Cursor, frame: FrameId) -> Option<ShownState<'_>> {
        self.visiting_counting(cursor)?.shown_state(frame)
    }

    fn visiting_counting(&self, cursor: &Cursor) -> Option<&VisitingCounting> {
        let index = cursor.line_position.index()?;
        self.get(&cursor.node_key)
            .and_then(|node| node.get(index).map(|(_, vc)| vc))
    }

    fn visiting_counting_mut(&mut self, cursor: &Cursor) -> Option<&mut VisitingCounting> {
        let index = cursor.line_position.index()?;
        self.get_mut(&cursor.node_key)
            .and_then(|node| node.get_mut(index).map(|(_, vc)| vc))
    }
}

impl Deref for VisitingStates {
    type Target = HashMap<NodeKey, NodeVisits>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for VisitingStates {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Debug, Default)]
pub(crate) struct NodeVisits(LineVisits);

impl Deref for NodeVisits {
    type Target = LineVisits;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for NodeVisits {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// The visiting counts of a node's lines in order, each with its id from the dialogue file (if it has one).
#[derive(Debug, Default)]
pub(crate) struct LineVisits(Vec<(Option<LineId>, VisitingCounting)>);

impl Deref for LineVisits {
    type Target = Vec<(Option<LineId>, VisitingCounting)>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for LineVisits {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Debug)]
pub(crate) enum VisitingCounting {
    Message(LineStates<MessageState>),
    Choice(LineStates<ChoiceState>),
    Selection(LineStates<SelectionState>),
    Confirm(LineStates<ConfirmState>),
    Eval(LineStates<EvalState>),
    Goto(LineStates<GotoState>),
    Call(LineStates<CallState>),
    Return(LineStates<ReturnState>),
    Exit,
}

/// The visit to a line that is shown, as the state of its kind: what a view is made from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ShownState<'a> {
    Message(&'a MessageState),
    Confirm(&'a ConfirmState),
    Choice(&'a ChoiceState),
    Selection(&'a SelectionState),
}

impl VisitingCounting {
    /// The latest visit that `frame` can see, if the line is one that is shown and has one.
    fn shown_state(&self, frame: FrameId) -> Option<ShownState<'_>> {
        match self {
            VisitingCounting::Message(s) => s.latest(frame).map(ShownState::Message),
            VisitingCounting::Confirm(s) => s.latest(frame).map(ShownState::Confirm),
            VisitingCounting::Choice(s) => s.latest(frame).map(ShownState::Choice),
            VisitingCounting::Selection(s) => s.latest(frame).map(ShownState::Selection),
            VisitingCounting::Eval(_)
            | VisitingCounting::Goto(_)
            | VisitingCounting::Call(_)
            | VisitingCounting::Return(_)
            | VisitingCounting::Exit => None,
        }
    }

    pub(crate) fn is_visited(&self) -> bool {
        match self {
            VisitingCounting::Message(s) => !s.is_empty(),
            VisitingCounting::Confirm(s) => !s.is_empty(),
            VisitingCounting::Choice(s) => !s.is_empty(),
            VisitingCounting::Selection(s) => !s.is_empty(),
            VisitingCounting::Eval(s) => !s.is_empty(),
            VisitingCounting::Goto(s) => !s.is_empty(),
            VisitingCounting::Call(s) => !s.is_empty(),
            VisitingCounting::Return(s) => !s.is_empty(),
            VisitingCounting::Exit => false,
        }
    }

    pub(crate) fn visited_count(&self) -> usize {
        match self {
            VisitingCounting::Message(s) => s.len(),
            VisitingCounting::Confirm(s) => s.len(),
            VisitingCounting::Choice(s) => s.len(),
            VisitingCounting::Selection(s) => s.len(),
            VisitingCounting::Eval(s) => s.len(),
            VisitingCounting::Goto(s) => s.len(),
            VisitingCounting::Call(s) => s.len(),
            VisitingCounting::Return(s) => s.len(),
            VisitingCounting::Exit => 0,
        }
    }

    /// How many times `frame` itself visited the line; visits by its nested calls (a node
    /// calling itself) and by other calls of the node are not counted.
    pub(crate) fn visited_count_in(&self, frame: FrameId) -> usize {
        match self {
            VisitingCounting::Message(s) => s.count_in(frame),
            VisitingCounting::Confirm(s) => s.count_in(frame),
            VisitingCounting::Choice(s) => s.count_in(frame),
            VisitingCounting::Selection(s) => s.count_in(frame),
            VisitingCounting::Eval(s) => s.count_in(frame),
            VisitingCounting::Goto(s) => s.count_in(frame),
            VisitingCounting::Call(s) => s.count_in(frame),
            VisitingCounting::Return(s) => s.count_in(frame),
            VisitingCounting::Exit => 0,
        }
    }
}

impl From<&LineType> for VisitingCounting {
    fn from(line_type: &LineType) -> Self {
        match line_type {
            LineType::Message(_) => VisitingCounting::Message(MessageStates::default()),
            LineType::Confirm(_) => VisitingCounting::Confirm(ConfirmStates::default()),
            LineType::Choice(_) => VisitingCounting::Choice(ChoiceStates::default()),
            LineType::Selection(_) => VisitingCounting::Selection(SelectionStates::default()),
            LineType::Eval(_) => VisitingCounting::Eval(EvalStates::default()),
            LineType::Goto(_) => VisitingCounting::Goto(GotoStates::default()),
            LineType::Call(_) => VisitingCounting::Call(CallStates::default()),
            LineType::Return(_) => VisitingCounting::Return(ReturnStates::default()),
            LineType::Exit(_) => VisitingCounting::Exit,
        }
    }
}

/// Every visit to one line, in the order they were made, each with the frame that made it.
#[derive(Debug)]
pub(crate) struct LineStates<T: LineState> {
    states: Vec<T>,
    /// The frame of each visit in `states`, at the same index.
    frames: Vec<FrameId>,
}

impl<T: LineState> Default for LineStates<T> {
    fn default() -> Self {
        LineStates {
            states: Vec::new(),
            frames: Vec::new(),
        }
    }
}

/// Read-only: a visit is added with [`LineStates::push`], which records its frame.
impl<T: LineState> Deref for LineStates<T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        &self.states
    }
}

impl<T: LineState> LineStates<T> {
    /// Adds a visit by `frame`, returning its index.
    pub(crate) fn push(&mut self, frame: FrameId, state: T) -> usize {
        self.states.push(state);
        self.frames.push(frame);
        self.states.len() - 1
    }

    /// The visit at `index`, as [`push`](Self::push) returned it.
    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.states.get_mut(index)
    }

    /// The latest visit that `frame` can see: one it made itself or one made before it was
    /// called. Visits by its nested calls (a node calling itself) are skipped; they belong to
    /// those calls, which have larger ids.
    pub(crate) fn latest(&self, frame: FrameId) -> Option<&T> {
        self.latest_index(frame).map(|index| &self.states[index])
    }

    /// The latest visit that `frame` can see; see [`latest`](Self::latest).
    pub(crate) fn latest_mut(&mut self, frame: FrameId) -> Option<&mut T> {
        self.latest_index(frame)
            .map(move |index| &mut self.states[index])
    }

    /// How many of the visits `frame` itself made.
    pub(crate) fn count_in(&self, frame: FrameId) -> usize {
        self.frames
            .iter()
            .filter(|&&visit_frame| visit_frame == frame)
            .count()
    }

    fn latest_index(&self, frame: FrameId) -> Option<usize> {
        self.frames.iter().rposition(|&visit_frame| visit_frame <= frame)
    }
}

type MessageStates = LineStates<MessageState>;
type ConfirmStates = LineStates<ConfirmState>;
type ChoiceStates = LineStates<ChoiceState>;
type SelectionStates = LineStates<SelectionState>;
type EvalStates = LineStates<EvalState>;
type GotoStates = LineStates<GotoState>;
type CallStates = LineStates<CallState>;
type ReturnStates = LineStates<ReturnState>;

// These read the latest visit that `frame` can see; see `LineStates::latest`.

impl ConfirmStates {
    pub(crate) fn confirmed(&self, frame: FrameId) -> Option<bool> {
        self.latest(frame).and_then(|s| s.confirmed)
    }
}

impl ChoiceStates {
    pub(crate) fn selected(&self, frame: FrameId) -> Option<&Selected> {
        self.latest(frame).and_then(|s| s.selected())
    }
}

impl SelectionStates {
    pub(crate) fn committed(&self, frame: FrameId) -> Option<&Committed> {
        self.latest(frame).and_then(|s| s.committed())
    }
}

impl EvalStates {
    /// The value of the script on the visit.
    pub(crate) fn value(&self, frame: FrameId) -> Option<&JsValue> {
        self.latest(frame).map(|s| s.value())
    }
}

impl GotoStates {
    /// The target the visit jumped to.
    pub(crate) fn target(&self, frame: FrameId) -> Option<&GotoTarget> {
        self.latest(frame).map(|s| &s.target)
    }
}

impl CallStates {
    /// The node the visit called.
    pub(crate) fn target(&self, frame: FrameId) -> Option<&NodeKey> {
        self.latest(frame).map(|s| s.target())
    }

    /// The value each param of the called node got.
    pub(crate) fn args(&self, frame: FrameId) -> Option<&CallParams> {
        self.latest(frame).map(|s| s.args())
    }

    pub(crate) fn returned(&self, frame: FrameId) -> Option<&Returned> {
        self.latest(frame).and_then(|s| s.returned())
    }
}

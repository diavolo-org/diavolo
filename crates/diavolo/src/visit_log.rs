use super::call_stack::cursor::Cursor;
use super::call_stack::{CallParams, FrameId};
use super::clock::Timestamp;
use super::files::NodeId;
use super::kept_value::KeptValue;
use super::runner::EvaluatedLine;
use super::visit::call::Returned;
use super::visit::choice::Selected;
use super::visit::selection::Committed;
use super::visit::*;
use dialogue::{GotoTarget, LineId, LineType, NodeKey, Qualified};

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

#[derive(Debug, Default)]
pub(crate) struct VisitLog(HashMap<NodeId, NodeVisits>);

impl VisitLog {
    pub(crate) fn ensure_node(&mut self, node_id: NodeId, node: &dialogue::Node) {
        if self.contains_key(&node_id) {
            tracing::debug!("Node already initialized for node_id: {}", node_id);
            return;
        }

        tracing::debug!("Initializing node for node_id: {}", node_id);
        let node_visits = self.entry(node_id).or_default();

        for line in node.iter() {
            node_visits.push((line.id.clone(), LineVisits::from(&line.r#type)));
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
        let line_visits = self
            .get_mut(&cursor.node)
            .expect("Node must be initialized before visiting lines")
            .get_mut(
                cursor
                    .line_position
                    .index()
                    .expect("Line position must be initialized before visiting"),
            )
            .map(|(_, line_visits)| line_visits)
            .expect("Line must be initialized before visiting");

        let index = match line_visits {
            LineVisits::Message(visits) => visits.push(
                frame,
                MessageVisit::new(
                    initial_fast_forward,
                    evaluated_line.into_message_or_panic(),
                    now,
                ),
            ),
            LineVisits::Confirm(visits) => {
                let (texts, response_texts) = evaluated_line.into_confirm_or_panic();
                visits.push(
                    frame,
                    ConfirmVisit::new(initial_fast_forward, texts, response_texts, now),
                )
            }
            LineVisits::Choice(visits) => {
                let (items, texts) = evaluated_line.into_choice_or_panic();
                visits.push(
                    frame,
                    ChoiceVisit::new(initial_fast_forward, items, texts, now),
                )
            }
            LineVisits::Selection(visits) => {
                let (item_texts, texts, bounds) = evaluated_line.into_selection_or_panic();
                visits.push(
                    frame,
                    SelectionVisit::new(initial_fast_forward, item_texts, texts, bounds, now),
                )
            }
            LineVisits::Input(visits) => visits.push(
                frame,
                InputVisit::new(
                    initial_fast_forward,
                    evaluated_line.into_input_or_panic(),
                    now,
                ),
            ),
            LineVisits::Set(visits) => {
                evaluated_line.into_set_or_panic();
                visits.push(frame, SetVisit::new(now))
            }
            LineVisits::Compute(visits) => visits.push(
                frame,
                ComputeVisit::new(evaluated_line.into_compute_or_panic(), now),
            ),
            LineVisits::Goto(visits) => {
                let (target, _line_index) = evaluated_line.into_goto_or_panic();
                visits.push(frame, GotoVisit::new(target, now))
            }
            LineVisits::Call(visits) => {
                let (target, args) = evaluated_line.into_call_or_panic();
                visits.push(frame, CallVisit::new(target, args, now))
            }
            LineVisits::Event(visits) => {
                let event = evaluated_line.into_event_or_panic();
                visits.push(frame, EventVisit::new(event.name, event.args, now))
            }
            LineVisits::Wait(visits) => visits.push(
                frame,
                WaitVisit::new(evaluated_line.into_wait_or_panic(), now),
            ),
            LineVisits::Return(visits) => {
                // The value goes to the caller's `CallVisit`; this only checks the line type.
                let _value = evaluated_line.into_return_or_panic();
                visits.push(frame, ReturnVisit::new(now))
            }
            LineVisits::Exit => {
                tracing::warn!("An exit line keeps no visits");
                return None;
            }
        };
        Some(index)
    }

    pub(crate) fn node_visits(&self, node_id: &NodeId) -> Option<&NodeVisits> {
        self.get(node_id)
    }

    /// The latest visit to the line at `cursor` that `frame` made (see
    /// [`VisitsOf::latest`]), if it is a `T` line.
    pub(crate) fn latest_visit_mut<T: Visit>(
        &mut self,
        cursor: &Cursor,
        frame: FrameId,
    ) -> Option<&mut T> {
        self.visits_mut::<T>(cursor)
            .and_then(|s| s.latest_mut(frame))
    }

    /// Every visit to the line at `cursor`, if it is a `T` line.
    pub(crate) fn visits_mut<T: Visit>(&mut self, cursor: &Cursor) -> Option<&mut VisitsOf<T>> {
        self.line_visits_mut(cursor).and_then(T::visits_mut)
    }

    /// The latest visit to the line at `cursor` that `frame` made, if it is a line that is
    /// shown, as the visit of its line type.
    pub(crate) fn shown_visit(&self, cursor: &Cursor, frame: FrameId) -> Option<ShownVisit<'_>> {
        self.line_visits(cursor)?.shown_visit(frame)
    }

    /// The index of the latest visit to the choice at `cursor` that `frame` can see.
    pub(crate) fn latest_choice_index(&self, cursor: &Cursor, frame: FrameId) -> Option<usize> {
        match self.line_visits(cursor)? {
            LineVisits::Choice(visits) => visits.latest_index(frame),
            _ => None,
        }
    }

    /// The visit with index `visit_index` to the choice at `cursor`.
    pub(crate) fn choice_visit(&self, cursor: &Cursor, visit_index: usize) -> Option<&ChoiceVisit> {
        match self.line_visits(cursor)? {
            LineVisits::Choice(visits) => visits.get(visit_index),
            _ => None,
        }
    }

    fn line_visits(&self, cursor: &Cursor) -> Option<&LineVisits> {
        let index = cursor.line_position.index()?;
        self.get(&cursor.node)
            .and_then(|node| node.get(index).map(|(_, line_visits)| line_visits))
    }

    fn line_visits_mut(&mut self, cursor: &Cursor) -> Option<&mut LineVisits> {
        let index = cursor.line_position.index()?;
        self.get_mut(&cursor.node)
            .and_then(|node| node.get_mut(index).map(|(_, line_visits)| line_visits))
    }
}

impl Deref for VisitLog {
    type Target = HashMap<NodeId, NodeVisits>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for VisitLog {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// The visits to each of a node's lines, in the order of the lines, each with its id from the
/// dialogue file (if it has one).
#[derive(Debug, Default)]
pub(crate) struct NodeVisits(Vec<(Option<LineId>, LineVisits)>);

impl Deref for NodeVisits {
    type Target = Vec<(Option<LineId>, LineVisits)>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for NodeVisits {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Every visit to one line, kept as the visits of its line type (an `exit` line keeps none).
#[derive(Debug)]
pub(crate) enum LineVisits {
    Message(VisitsOf<MessageVisit>),
    Choice(VisitsOf<ChoiceVisit>),
    Selection(VisitsOf<SelectionVisit>),
    Input(VisitsOf<InputVisit>),
    Confirm(VisitsOf<ConfirmVisit>),
    Set(VisitsOf<SetVisit>),
    Compute(VisitsOf<ComputeVisit>),
    Goto(VisitsOf<GotoVisit>),
    Call(VisitsOf<CallVisit>),
    /// Of an `emit` or an `await` line.
    Event(VisitsOf<EventVisit>),
    Wait(VisitsOf<WaitVisit>),
    Return(VisitsOf<ReturnVisit>),
    Exit,
}

/// The visit to a line that is shown, as the visit of its line type: what a view is made from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ShownVisit<'a> {
    Message(&'a MessageVisit),
    Confirm(&'a ConfirmVisit),
    Choice(&'a ChoiceVisit),
    Selection(&'a SelectionVisit),
    Input(&'a InputVisit),
}

impl LineVisits {
    /// The latest visit that `frame` made, if the line is one that is shown and has one.
    fn shown_visit(&self, frame: FrameId) -> Option<ShownVisit<'_>> {
        match self {
            LineVisits::Message(s) => s.latest(frame).map(ShownVisit::Message),
            LineVisits::Confirm(s) => s.latest(frame).map(ShownVisit::Confirm),
            LineVisits::Choice(s) => s.latest(frame).map(ShownVisit::Choice),
            LineVisits::Selection(s) => s.latest(frame).map(ShownVisit::Selection),
            LineVisits::Input(s) => s.latest(frame).map(ShownVisit::Input),
            LineVisits::Set(_)
            | LineVisits::Compute(_)
            | LineVisits::Goto(_)
            | LineVisits::Call(_)
            | LineVisits::Event(_)
            | LineVisits::Wait(_)
            | LineVisits::Return(_)
            | LineVisits::Exit => None,
        }
    }

    pub(crate) fn is_visited(&self) -> bool {
        match self {
            LineVisits::Message(s) => !s.is_empty(),
            LineVisits::Confirm(s) => !s.is_empty(),
            LineVisits::Choice(s) => !s.is_empty(),
            LineVisits::Selection(s) => !s.is_empty(),
            LineVisits::Input(s) => !s.is_empty(),
            LineVisits::Set(s) => !s.is_empty(),
            LineVisits::Compute(s) => !s.is_empty(),
            LineVisits::Goto(s) => !s.is_empty(),
            LineVisits::Call(s) => !s.is_empty(),
            LineVisits::Event(s) => !s.is_empty(),
            LineVisits::Wait(s) => !s.is_empty(),
            LineVisits::Return(s) => !s.is_empty(),
            LineVisits::Exit => false,
        }
    }

    pub(crate) fn visited_count(&self) -> usize {
        match self {
            LineVisits::Message(s) => s.len(),
            LineVisits::Confirm(s) => s.len(),
            LineVisits::Choice(s) => s.len(),
            LineVisits::Selection(s) => s.len(),
            LineVisits::Input(s) => s.len(),
            LineVisits::Set(s) => s.len(),
            LineVisits::Compute(s) => s.len(),
            LineVisits::Goto(s) => s.len(),
            LineVisits::Call(s) => s.len(),
            LineVisits::Event(s) => s.len(),
            LineVisits::Wait(s) => s.len(),
            LineVisits::Return(s) => s.len(),
            LineVisits::Exit => 0,
        }
    }

    /// How many times `frame` itself visited the line; visits by its nested calls (a node
    /// calling itself) and by other calls of the node are not counted.
    pub(crate) fn visited_count_in(&self, frame: FrameId) -> usize {
        match self {
            LineVisits::Message(s) => s.count_in(frame),
            LineVisits::Confirm(s) => s.count_in(frame),
            LineVisits::Choice(s) => s.count_in(frame),
            LineVisits::Selection(s) => s.count_in(frame),
            LineVisits::Input(s) => s.count_in(frame),
            LineVisits::Set(s) => s.count_in(frame),
            LineVisits::Compute(s) => s.count_in(frame),
            LineVisits::Goto(s) => s.count_in(frame),
            LineVisits::Call(s) => s.count_in(frame),
            LineVisits::Event(s) => s.count_in(frame),
            LineVisits::Wait(s) => s.count_in(frame),
            LineVisits::Return(s) => s.count_in(frame),
            LineVisits::Exit => 0,
        }
    }
}

impl From<&LineType> for LineVisits {
    fn from(line_type: &LineType) -> Self {
        match line_type {
            LineType::Message(_) => LineVisits::Message(MessageVisits::default()),
            LineType::Confirm(_) => LineVisits::Confirm(ConfirmVisits::default()),
            LineType::Choice(_) => LineVisits::Choice(ChoiceVisits::default()),
            LineType::Selection(_) => LineVisits::Selection(SelectionVisits::default()),
            LineType::Input(_) => LineVisits::Input(InputVisits::default()),
            LineType::Set(_) => LineVisits::Set(SetVisits::default()),
            LineType::Compute(_) => LineVisits::Compute(ComputeVisits::default()),
            LineType::Goto(_) => LineVisits::Goto(GotoVisits::default()),
            LineType::Call(_) => LineVisits::Call(CallVisits::default()),
            LineType::Emit(_) | LineType::Await(_) => LineVisits::Event(EventVisits::default()),
            LineType::Wait(_) => LineVisits::Wait(WaitVisits::default()),
            LineType::Return(_) => LineVisits::Return(ReturnVisits::default()),
            LineType::Exit(_) => LineVisits::Exit,
        }
    }
}

/// Every visit to one line, in the order they were made, each with the frame that made it.
#[derive(Debug)]
pub(crate) struct VisitsOf<T: Visit> {
    visits: Vec<T>,
    /// The frame of each visit in `visits`, at the same index.
    frames: Vec<FrameId>,
}

impl<T: Visit> Default for VisitsOf<T> {
    fn default() -> Self {
        VisitsOf {
            visits: Vec::new(),
            frames: Vec::new(),
        }
    }
}

/// Read-only: a visit is added with [`VisitsOf::push`], which records its frame.
impl<T: Visit> Deref for VisitsOf<T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        &self.visits
    }
}

impl<T: Visit> VisitsOf<T> {
    /// Adds a visit by `frame`, returning its index.
    pub(crate) fn push(&mut self, frame: FrameId, visit: T) -> usize {
        self.visits.push(visit);
        self.frames.push(frame);
        self.visits.len() - 1
    }

    /// The visit at `index`, as [`push`](Self::push) returned it.
    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.visits.get_mut(index)
    }

    /// The latest visit that `frame` made itself. What other calls of the node did, earlier or
    /// nested ones (a node calling itself), belongs to those calls: a node starts each call
    /// knowing nothing of them but the counts.
    pub(crate) fn latest(&self, frame: FrameId) -> Option<&T> {
        self.latest_index(frame).map(|index| &self.visits[index])
    }

    /// The index of the latest visit that `frame` made itself; see [`latest`](Self::latest).
    pub(crate) fn latest_index(&self, frame: FrameId) -> Option<usize> {
        self.frames
            .iter()
            .rposition(|&visit_frame| visit_frame == frame)
    }

    /// The latest visit that `frame` made itself; see [`latest`](Self::latest).
    pub(crate) fn latest_mut(&mut self, frame: FrameId) -> Option<&mut T> {
        self.latest_index(frame)
            .map(move |index| &mut self.visits[index])
    }

    /// How many of the visits `frame` itself made.
    pub(crate) fn count_in(&self, frame: FrameId) -> usize {
        self.frames
            .iter()
            .filter(|&&visit_frame| visit_frame == frame)
            .count()
    }
}

type MessageVisits = VisitsOf<MessageVisit>;
type ConfirmVisits = VisitsOf<ConfirmVisit>;
type ChoiceVisits = VisitsOf<ChoiceVisit>;
type SelectionVisits = VisitsOf<SelectionVisit>;
type InputVisits = VisitsOf<InputVisit>;
type SetVisits = VisitsOf<SetVisit>;
type ComputeVisits = VisitsOf<ComputeVisit>;
type GotoVisits = VisitsOf<GotoVisit>;
type CallVisits = VisitsOf<CallVisit>;
type EventVisits = VisitsOf<EventVisit>;
type WaitVisits = VisitsOf<WaitVisit>;
type ReturnVisits = VisitsOf<ReturnVisit>;

// These read the latest visit that `frame` made; see `VisitsOf::latest`.

impl ConfirmVisits {
    pub(crate) fn confirmed(&self, frame: FrameId) -> Option<bool> {
        self.latest(frame).and_then(|s| s.confirmed)
    }
}

impl ChoiceVisits {
    pub(crate) fn selected(&self, frame: FrameId) -> Option<&Selected> {
        self.latest(frame).and_then(|s| s.selected())
    }
}

impl SelectionVisits {
    pub(crate) fn committed(&self, frame: FrameId) -> Option<&Committed> {
        self.latest(frame).and_then(|s| s.committed())
    }
}

impl InputVisits {
    pub(crate) fn answer(&self, frame: FrameId) -> Option<&str> {
        self.latest(frame).and_then(|s| s.answer())
    }
}

impl ComputeVisits {
    /// The value of the expression on the visit, and the index of the visit.
    pub(crate) fn value(&self, frame: FrameId) -> Option<(usize, &KeptValue)> {
        let index = self.latest_index(frame)?;
        Some((index, self.visits[index].value()))
    }
}

impl GotoVisits {
    /// The target the visit jumped to.
    pub(crate) fn target(&self, frame: FrameId) -> Option<&GotoTarget> {
        self.latest(frame).map(|s| &s.target)
    }
}

impl CallVisits {
    /// The node the visit called.
    pub(crate) fn target(&self, frame: FrameId) -> Option<&Qualified<NodeKey>> {
        self.latest(frame).map(|s| s.target())
    }

    /// The value each param of the called node got.
    pub(crate) fn args(&self, frame: FrameId) -> Option<&CallParams> {
        self.latest(frame).map(|s| s.args())
    }

    /// What the called node returned, once it has, and the index of the visit.
    pub(crate) fn returned(&self, frame: FrameId) -> Option<(usize, &Returned)> {
        let index = self.latest_index(frame)?;
        Some((index, self.visits[index].returned()?))
    }
}

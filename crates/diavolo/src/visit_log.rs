use super::call_stack::cursor::Cursor;
use super::call_stack::{CallParams, FrameId};
use super::clock::Timestamp;
use super::files::NodeId;
use super::kept_value::KeptValue;
use super::runner::EvaluatedLine;
use super::saved::{Broken, SavedVisits, Times};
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

    /// Records a visit to the line at `cursor` by `frame`. An `exit` line keeps none.
    pub(crate) fn visit_line(
        &mut self,
        cursor: &Cursor,
        frame: FrameId,
        initial_fast_forward: bool,
        evaluated_line: EvaluatedLine,
        now: Timestamp,
    ) {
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

        match line_visits {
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
                visits.push(frame, EventVisit::new(event.name.name, event.args, now))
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
            }
        }
    }

    /// Forgets what `frame`, a call of `node` that has ended, did: nothing can read it any more,
    /// but for how many visits there were.
    pub(crate) fn end_call(&mut self, node: &NodeId, frame: FrameId) {
        let lines = self.get_mut(node).into_iter().flat_map(|node| &mut node.0);
        for (_, line_visits) in lines {
            line_visits.end_call(frame);
        }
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
        self.line_visits_mut(cursor)
            .and_then(T::visits_mut)
            .and_then(|s| s.latest_mut(frame))
    }

    /// The latest visit to the line at `cursor` that `frame` made, if it is a line that is
    /// shown, as the visit of its line type.
    pub(crate) fn shown_visit(&self, cursor: &Cursor, frame: FrameId) -> Option<ShownVisit<'_>> {
        self.line_visits(cursor)?.shown_visit(frame)
    }

    /// The latest visit to the choice at `cursor` that `frame` made.
    pub(crate) fn choice_visit(&self, cursor: &Cursor, frame: FrameId) -> Option<&ChoiceVisit> {
        match self.line_visits(cursor)? {
            LineVisits::Choice(visits) => visits.latest(frame),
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

/// The visits to one line, kept as the visits of its line type (an `exit` line keeps none).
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

/// Does the same with the visits of whatever type of line `$line_visits` is of, or `$exit` for an
/// `exit` line, which keeps none.
macro_rules! match_visits {
    ($line_visits:expr, $visits:ident => $do:expr, Exit => $exit:expr) => {
        match $line_visits {
            LineVisits::Message($visits) => $do,
            LineVisits::Confirm($visits) => $do,
            LineVisits::Choice($visits) => $do,
            LineVisits::Selection($visits) => $do,
            LineVisits::Input($visits) => $do,
            LineVisits::Set($visits) => $do,
            LineVisits::Compute($visits) => $do,
            LineVisits::Goto($visits) => $do,
            LineVisits::Call($visits) => $do,
            LineVisits::Event($visits) => $do,
            LineVisits::Wait($visits) => $do,
            LineVisits::Return($visits) => $do,
            LineVisits::Exit => $exit,
        }
    };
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
        self.visited_count() > 0
    }

    pub(crate) fn visited_count(&self) -> usize {
        match_visits!(self, visits => visits.count(), Exit => 0)
    }

    /// How many times `frame` itself visited the line; visits by its nested calls (a node
    /// calling itself) and by other calls of the node are not counted.
    pub(crate) fn visited_count_in(&self, frame: FrameId) -> usize {
        match_visits!(self, visits => visits.count_in(frame), Exit => 0)
    }

    /// The visits `frame` made, to be saved as those to line `line`.
    pub(crate) fn save(&self, line: usize, frame: FrameId) -> Option<SavedVisits> {
        match_visits!(self, visits => visits.save(line, frame), Exit => None)
    }

    /// Sets how many visits there were, before any is restored.
    pub(crate) fn restore_count(&mut self, count: usize) {
        match_visits!(self, visits => visits.count = count, Exit => ())
    }

    /// Restores the visits `frame` made, which are among those counted already.
    pub(crate) fn restore(
        &mut self,
        frame: FrameId,
        saved: &SavedVisits,
        times: Times,
    ) -> Result<(), Broken> {
        match_visits!(
            self,
            visits => visits.restore(frame, saved, times),
            Exit => Err(Broken("it has a visit to an exit line"))
        )
    }

    /// Forgets what `frame`, which has ended, did.
    fn end_call(&mut self, frame: FrameId) {
        match_visits!(self, visits => visits.end_call(frame), Exit => ())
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

/// The visits to one line: how many there were, and of those by each call of its node that still
/// runs, the latest. Nothing reads an older one, so a dialogue that goes on for long does not keep
/// more and more.
#[derive(Debug)]
pub(crate) struct VisitsOf<T: Visit> {
    /// How many there were, by calls that have ended too.
    count: usize,
    /// Those by each call that made any, an earlier call first.
    calls: Vec<VisitsInCall<T>>,
}

/// The visits one call of a node made to a line: at least one.
#[derive(Debug)]
struct VisitsInCall<T> {
    frame: FrameId,
    count: usize,
    latest: T,
    /// Which visit to the line `latest` is, counting those by every call.
    latest_index: usize,
}

impl<T: Visit> Default for VisitsOf<T> {
    fn default() -> Self {
        VisitsOf {
            count: 0,
            calls: Vec::new(),
        }
    }
}

impl<T: Visit> VisitsOf<T> {
    /// Adds a visit by `frame`, in place of the one it made before.
    pub(crate) fn push(&mut self, frame: FrameId, visit: T) {
        let latest_index = self.count;
        self.count += 1;
        match self.calls.iter_mut().rfind(|call| call.frame == frame) {
            Some(call) => {
                call.count += 1;
                call.latest = visit;
                call.latest_index = latest_index;
            }
            None => self.calls.push(VisitsInCall {
                frame,
                count: 1,
                latest: visit,
                latest_index,
            }),
        }
    }

    /// How many visits there were.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// How many of the visits `frame` itself made.
    pub(crate) fn count_in(&self, frame: FrameId) -> usize {
        self.in_call(frame).map_or(0, |call| call.count)
    }

    /// The latest visit that `frame` made itself. What other calls of the node did, earlier or
    /// nested ones (a node calling itself), belongs to those calls: a node starts each call
    /// knowing nothing of them but the counts.
    pub(crate) fn latest(&self, frame: FrameId) -> Option<&T> {
        self.in_call(frame).map(|call| &call.latest)
    }

    /// The latest visit that `frame` made itself, with an index no other visit to the line has;
    /// see [`latest`](Self::latest).
    fn latest_with_index(&self, frame: FrameId) -> Option<(usize, &T)> {
        self.in_call(frame)
            .map(|call| (call.latest_index, &call.latest))
    }

    /// The latest visit that `frame` made itself; see [`latest`](Self::latest).
    pub(crate) fn latest_mut(&mut self, frame: FrameId) -> Option<&mut T> {
        (self.calls.iter_mut())
            .rfind(|call| call.frame == frame)
            .map(|call| &mut call.latest)
    }

    /// How many visits are kept.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.calls.len()
    }

    /// Forgets the visits of `frame`, which has ended, but for how many there were.
    fn end_call(&mut self, frame: FrameId) {
        self.calls.retain(|call| call.frame != frame);
    }

    fn save(&self, line: usize, frame: FrameId) -> Option<SavedVisits> {
        self.in_call(frame).map(|call| SavedVisits {
            line,
            count: call.count,
            latest: call.latest.to_saved(),
        })
    }

    fn restore(&mut self, frame: FrameId, saved: &SavedVisits, times: Times) -> Result<(), Broken> {
        let others = self.calls.iter().map(|call| call.count).sum::<usize>();
        if saved.count == 0 || saved.count > self.count - others {
            return Err(Broken("its counts of visits do not fit"));
        }
        if self.in_call(frame).is_some() {
            return Err(Broken("a call in it visited a line twice"));
        }
        self.calls.push(VisitsInCall {
            frame,
            count: saved.count,
            latest: T::from_saved(&saved.latest, times)?,
            // Any that no other visit has, now or later: there were as many visits as calls.
            latest_index: self.calls.len(),
        });
        Ok(())
    }

    /// From the latest call, as it is mostly the one asked for.
    fn in_call(&self, frame: FrameId) -> Option<&VisitsInCall<T>> {
        self.calls.iter().rfind(|call| call.frame == frame)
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
        let (index, visit) = self.latest_with_index(frame)?;
        Some((index, visit.value()))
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
        let (index, visit) = self.latest_with_index(frame)?;
        Some((index, visit.returned()?))
    }
}

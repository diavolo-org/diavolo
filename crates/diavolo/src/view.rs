mod choice;
mod confirm;
pub(crate) mod message;
mod selection;

pub use choice::{ChoiceItem, ChoiceView};
pub use confirm::{ConfirmResponses, ConfirmView};
use message::{MessageLifecycle, MessageView};
use selection::SelectionStatus;
pub use selection::{SelectionItem, SelectionView};

use super::clock::Timestamp;
use super::data::Data;
use super::dialogue_ctx::ViewActor;
use super::engine::Engine;
use super::line_state::{ChoiceState, ConfirmState, LineState, MessageState, SelectionState};

use dialogue::{
    Choice, Confirm, ItemKey, LineType, Message, MessageKind, Nodes, Selection, TypingSpeedFactor,
};

use std::borrow::Cow;
use std::time::Duration;

#[derive(Debug, Default, PartialEq, Clone)]
pub enum View<'a> {
    #[default]
    None,
    Terminated(u8),
    Message(MessageView<'a>),
    Confirm(ConfirmView<'a>),
    Choice(ChoiceView<'a>),
    Selection(SelectionView<'a>),
}

impl<'a> View<'a> {
    pub fn into_owned(self) -> View<'static> {
        match self {
            View::None => View::None,
            View::Terminated(code) => View::Terminated(code),
            View::Message(mv) => View::Message(mv.into_owned()),
            View::Confirm(cv) => View::Confirm(cv.into_owned()),
            View::Choice(cv) => View::Choice(cv.into_owned()),
            View::Selection(sv) => View::Selection(sv.into_owned()),
        }
    }
}

impl View<'_> {
    pub(crate) fn new<'a>(engine: &'a Engine, data: &'a Data, nodes: &'a Nodes) -> View<'a> {
        let state_machine = &data.state_machine;
        if state_machine.call_stack.is_empty() {
            View::Terminated(data.exit_code.unwrap_or_default())
        } else {
            let line_type = data
                .state_machine
                .current_line_type(nodes)
                .expect("Current line type should exist when call stack is not empty");

            match line_type {
                LineType::Message(message) => {
                    View::Message(Self::message_view(engine, data, message, None))
                }
                LineType::Confirm(confirm) => {
                    View::Confirm(Self::confirm_view(engine, data, confirm))
                }
                LineType::Choice(choice) => View::Choice(Self::choice_view(engine, data, choice)),
                LineType::Selection(selection) => {
                    View::Selection(Self::selection_view(engine, data, selection))
                }
                _ => todo!("Unimplemented line type"),
            }
        }
    }

    pub(crate) fn update<'a>(
        &mut self,
        engine: &'a Engine,
        data: &'a mut Data,
        nodes: &'a Nodes,
    ) -> bool {
        let view = Self::new(engine, data, nodes);

        if *self != view {
            *self = view.into_owned();
            true
        } else {
            false
        }
    }

    fn message_view<'a>(
        engine: &'a Engine,
        data: &'a Data,
        message: &'a Message,
        message_state: Option<&'a MessageState>,
    ) -> MessageView<'a> {
        let config = engine.config();
        let state_machine = &data.state_machine;

        let actor = message.owner().map(|owner| {
            data.dialogue_ctx
                .actors()
                .get(owner)
                .expect("actor for the message owner should exist")
                .view_actor(config.language())
        });

        let message_state =
            message_state.unwrap_or_else(|| data.visiting_state_or_panic::<MessageState>());

        let text = &message_state.texts.get(config.language());

        let line_speed_factor = message
            .options
            .as_ref()
            .and_then(|opts| opts.speed)
            .unwrap_or_default();

        let lifecycle = Self::lifecycle(
            line_speed_factor,
            data.clock.now(),
            state_machine.fast_forward,
            message_state,
            config.typing(),
            text,
            config.language(),
        );

        MessageView::new(actor, message.kind(), text, &message_state.texts, lifecycle)
    }

    fn confirm_view<'a>(
        engine: &'a Engine,
        data: &'a Data,
        confirm: &'a Confirm,
    ) -> ConfirmView<'a> {
        let config = engine.config();
        let cs = data.visiting_state_or_panic::<ConfirmState>();

        let responses = cs.response_texts.as_ref().map(|response_texts| {
            let yes = response_texts.yes.get(config.language());
            let no = response_texts.no.get(config.language());
            ConfirmResponses::new(Cow::Borrowed(yes), Cow::Borrowed(no))
        });

        let message_view =
            Self::message_view(engine, data, &confirm.message, Some(&cs.message_state));

        ConfirmView::new(cs.confirmed, responses, message_view)
    }

    fn choice_view<'a>(engine: &'a Engine, data: &'a Data, choice: &'a Choice) -> ChoiceView<'a> {
        let cs = data.visiting_state_or_panic::<ChoiceState>();
        let options = choice.options.as_ref();

        let items = cs
            .texts()
            .iter()
            .map(|(key, texts)| {
                let text = texts.get(engine.config().language());
                ChoiceItem::new(Cow::Borrowed(key), Cow::Borrowed(text))
            })
            .collect::<Vec<_>>();
        let default = options.and_then(|options| options.default.as_ref().map(Cow::Borrowed));
        let selected = cs.selected().map(|s| Cow::Borrowed(&s.choice_key));

        let message = options.and_then(|options| {
            options
                .message
                .as_ref()
                .map(|message| Self::message_view(engine, data, message, cs.message().state()))
        });

        // The timeout counts from when the message completed, or from the visit without one.
        // While the message is still typing, none of it has passed. The message view works
        // out when it typed out, which the state records only on the next action.
        let started_at = match &message {
            None => Some(cs.visited_at()),
            Some(message) => message.completed_at(),
        };
        let remaining = options.and_then(|options| options.timeout).map(|timeout| {
            let timeout = timeout.as_duration();
            match started_at {
                Some(started_at) => timeout.saturating_sub(data.clock.now().since(started_at)),
                None => timeout,
            }
        });

        ChoiceView::new(items, default, remaining, selected, message)
    }

    fn selection_view<'a>(
        engine: &'a Engine,
        data: &'a Data,
        selection: &'a Selection,
    ) -> SelectionView<'a> {
        let ss = data.visiting_state_or_panic::<SelectionState>();

        let items = ss
            .texts()
            .iter()
            .map(|(key, texts)| {
                let text = texts.get(engine.config().language());
                let range = ss.range(key).expect("every item has a range");
                SelectionItem::new(
                    Cow::Borrowed(key),
                    Cow::Borrowed(text),
                    ss.quantity(key),
                    range,
                )
            })
            .collect();
        let message = selection
            .message()
            .map(|message| Self::message_view(engine, data, message, ss.message().state()));

        let status = if ss.committed().is_some() {
            SelectionStatus::Committed
        } else if ss.is_rejected() {
            SelectionStatus::Rejected
        } else {
            SelectionStatus::Open
        };

        SelectionView::new(items, ss.limits(), status, message)
    }

    /// How far the message has gone at `now`: the characters typed so far, or when it
    /// completed, by a skip or by typing its whole text out.
    ///
    /// When it typed out is worked out from the typing speed, not stamped when it is first
    /// seen, so it does not depend on how often the host updates the view.
    fn lifecycle(
        line_speed_factor: TypingSpeedFactor,
        now: Timestamp,
        fast_forward: Option<Timestamp>,
        message_state: &MessageState,
        typing: &super::engine::config::TypingConfig,
        text: &str,
        language_tag: &language_tags::LanguageTag,
    ) -> MessageLifecycle {
        use std::ops::{Add, AddAssign};

        if let Some(completed_at) = message_state.completed_at() {
            return MessageLifecycle::Completed(completed_at);
        }

        let visited_at = message_state.visited_at();
        let factor = typing.fast_forward_factor();
        let start_delay = (!message_state.initial_fast_forward)
            .then(|| typing.start_delay())
            .unwrap_or_default();
        let chars_per_second = typing.chars_per_second(text, language_tag, *line_speed_factor);

        let mut total_fast_forward = message_state.total_fast_forward;
        if let Some(start) = fast_forward {
            total_fast_forward.add_assign(now.since(start));
        }

        let effective_elapsed = now
            .since(visited_at)
            // Fast-forwarded time counts `fast_forward_factor` times: once as elapsed time, and
            // `fast_forward_factor - 1` more times here.
            .add(total_fast_forward.mul_f32(factor - 1.0))
            .saturating_sub(start_delay);

        let visible_chars_count = effective_elapsed.mul_f32(chars_per_second).as_secs() as usize;

        let chars_count = text.chars().count();
        if visible_chars_count < chars_count {
            return MessageLifecycle::Typing(visible_chars_count);
        }
        if chars_count == 0 {
            return MessageLifecycle::Completed(visited_at);
        }

        // The typing time the whole text takes, counted like `effective_elapsed` before the
        // start delay is taken off.
        let needed = start_delay.as_secs_f64() + chars_count as f64 / chars_per_second as f64;
        let factor = factor as f64;
        // Fast forward committed to the message has been taken into account by now: it is only
        // committed after the message has been completed if it typed out (see
        // `Runner::settle_message`), so the message typed out after it was.
        let committed = message_state.total_fast_forward.as_secs_f64() * (factor - 1.0);
        let typed_at = |since_visit: f64| {
            Duration::try_from_secs_f64(since_visit.max(0.0))
                .map_or(now, |since_visit| visited_at.after(since_visit))
        };
        let completed_at = match fast_forward {
            // Typed out in fast forward: from its start, the typing goes `factor` times as fast.
            Some(start) if start.since(visited_at).as_secs_f64() + committed < needed => {
                let at_start = start.since(visited_at).as_secs_f64() + committed;
                typed_at(start.since(visited_at).as_secs_f64() + (needed - at_start) / factor)
            }
            _ => typed_at(needed - committed),
        };

        MessageLifecycle::Completed(completed_at.clamp(visited_at, now))
    }
}

pub enum Selectable<'a> {
    /// The confirm's response texts, `None` when it does not write them.
    Confirm(Option<&'a ConfirmResponses<'a>>),
    Choice(Vec<(&'a ItemKey, &'a str)>),
    /// A selection's items, with their quantities and ranges, while they can be changed.
    Selection(&'a [SelectionItem<'a>]),
}

impl View<'_> {
    /// The message shown, if any: a message's, a confirm's, or a choice's or a selection's
    /// `options.message`.
    pub(crate) fn shown_message(&self) -> Option<&MessageView<'_>> {
        match &self {
            View::Message(message_view) => Some(message_view),
            View::Confirm(confirm_view) => Some(confirm_view.message_view()),
            View::Choice(choice_view) => choice_view.message_view(),
            View::Selection(selection_view) => selection_view.message_view(),
            _ => None,
        }
    }

    /// The speaker of the message shown. `None` when no message is shown, and when no actor
    /// speaks it: narration, or a system message (see [`View::message_kind`]).
    pub fn actor(&self) -> Option<&ViewActor> {
        self.shown_message().and_then(MessageView::actor)
    }

    /// What kind of message is shown (`options.kind`), `None` when no message is shown.
    pub fn message_kind(&self) -> Option<MessageKind> {
        self.shown_message().map(MessageView::kind)
    }

    /// Whether the message shown is a system message (`options.kind: system`): one from the
    /// game itself rather than from the story, which the host may show apart.
    pub fn is_system_message(&self) -> bool {
        self.message_kind() == Some(MessageKind::System)
    }

    pub fn message(&self) -> Option<&str> {
        match &self {
            View::Message(message_view) => Some(message_view.visible_str()),
            View::Confirm(confirm_view) => Some(confirm_view.message_view().visible_str()),
            View::Choice(choice_view) => choice_view
                .message_view()
                .map(|message_view| message_view.visible_str()),
            View::Selection(selection_view) => selection_view
                .message_view()
                .map(|message_view| message_view.visible_str()),
            _ => None,
        }
    }

    pub fn selectable(&self) -> Option<Selectable<'_>> {
        match &self {
            View::Choice(_) => self.choices().map(Selectable::Choice),
            View::Confirm(confirm_view) => confirm_view
                .can_answer()
                .then_some(Selectable::Confirm(confirm_view.responses())),
            View::Selection(selection_view) => selection_view
                .can_edit()
                .then_some(Selectable::Selection(selection_view.items())),
            _ => None,
        }
    }

    /// The texts of the confirm's responses, `None` when no confirm is shown or it does not
    /// write them.
    pub fn responses(&self) -> Option<&ConfirmResponses<'_>> {
        match &self {
            View::Confirm(confirm_view) => confirm_view.responses(),
            _ => None,
        }
    }

    pub fn choices(&self) -> Option<Vec<(&ItemKey, &str)>> {
        match &self {
            View::Choice(choice_view) => choice_view
                .items_available()
                .map(|items| items.iter().map(|item| (item.key(), item.text())).collect()),
            _ => None,
        }
    }

    pub fn has_message(&self) -> bool {
        match &self {
            View::Message(_) | View::Confirm(_) => true,
            View::Choice(choice_view) => choice_view.has_message(),
            View::Selection(selection_view) => selection_view.has_message(),
            _ => false,
        }
    }

    pub fn has_available_selectable(&self) -> bool {
        self.has_available_choice() || self.has_available_confirm()
    }

    pub fn has_available_confirm(&self) -> bool {
        matches!(self, View::Confirm(confirm) if confirm.can_answer())
    }

    pub fn has_available_choice(&self) -> bool {
        matches!(self, View::Choice(choice) if choice.is_available())
    }

    /// Whether a selection's items can be selected now: its message, if any, has completed,
    /// and it has not been committed.
    pub fn has_available_selection(&self) -> bool {
        matches!(self, View::Selection(selection) if selection.can_edit())
    }
}

// These methods may not need.
impl View<'static> {
    pub fn is_message(&self) -> bool {
        matches!(self, View::Message(_))
    }

    pub fn is_choice(&self) -> bool {
        matches!(self, View::Choice(_))
    }

    pub fn is_selection(&self) -> bool {
        matches!(self, View::Selection(_))
    }

    pub fn is_terminated(&self) -> bool {
        matches!(self, View::Terminated(_))
    }

    pub fn as_message(&self) -> Option<&MessageView<'_>> {
        match &self {
            View::Message(message_view) => Some(message_view),
            View::Confirm(confirm_view) => Some(confirm_view.message_view()),
            View::Choice(choice_view) => choice_view.message_view(),
            View::Selection(selection_view) => selection_view.message_view(),
            _ => None,
        }
    }

    pub fn as_selection(&self) -> Option<&SelectionView<'_>> {
        match &self {
            View::Selection(selection_view) => Some(selection_view),
            _ => None,
        }
    }

    pub fn as_choice(&self) -> Option<&ChoiceView<'_>> {
        match &self {
            View::Choice(choice_view) => Some(choice_view),
            _ => None,
        }
    }
}

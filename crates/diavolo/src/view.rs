mod choice;
mod confirm;
mod input;
pub(crate) mod message;
mod selection;

pub use choice::{ChoiceItem, ChoiceView};
pub use confirm::{ConfirmResponses, ConfirmView};
pub use input::InputView;
pub use selection::{SelectionItem, SelectionView};

use message::{MessageLifecycle, MessageView};
use selection::SelectionStatus;

use super::boa_ctx::EvaluatedTexts;
use super::data::Data;
use super::dialogue_ctx::ViewActor;
use super::engine::Engine;
use super::input_rules::InputRules;
use super::visit::{ChoiceVisit, ConfirmVisit, InputVisit, SelectionVisit, ShownMessage, Visit};
use super::visit_log::ShownVisit;

use crate::files::Files;
use dialogue::{
    Choice, Confirm, EventName, FaceTag, Input, InputOptions, LineType, Message, MessageKind,
    Selection,
};

/// What the dialogue shows now, as the host should present it. Made by the runner from the
/// line it has stopped on; see [`Runner::update_view`](crate::Runner::update_view).
#[derive(Debug, Default, PartialEq, Clone)]
pub enum View {
    /// The dialogue waits for time to pass (a `wait` line), and goes on by itself: nothing is
    /// shown, and the player has nothing to do.
    Wait,
    /// Nothing yet: the runner has not made a view.
    #[default]
    None,
    /// The dialogue has ended, with this exit code.
    Terminated(u8),
    Message(MessageView),
    Confirm(ConfirmView),
    Choice(ChoiceView),
    Selection(SelectionView),
    Input(InputView),
    /// Waits for the host to complete an event (an `await` line). The message shown before is
    /// not in it: a host that wants to keep that on screen does so itself.
    Await {
        event: EventName,
    },
}

/// What the player can pick from now, for a host that shows it as a list.
pub enum Selectable<'a> {
    /// The confirm's response texts, `None` when it does not write them.
    Confirm(Option<&'a ConfirmResponses>),
    /// A choice's items, while one can be selected.
    Choice(&'a [ChoiceItem]),
    /// A selection's items, with their quantities and ranges, while they can be changed.
    Selection(&'a [SelectionItem]),
}

impl View {
    pub(crate) fn new(engine: &Engine, data: &Data, files: &Files) -> View {
        if data.call_stack.is_empty() {
            return View::Terminated(data.exit_code.unwrap_or_default());
        }
        let line_type = data
            .current_line_type(files)
            .expect("Current line type should exist when call stack is not empty");

        // The line and its visit, matched together: a shown line's visit is the state of its
        // own kind, which the runner makes when it visits the line.
        match (line_type, data.shown_visit()) {
            (LineType::Message(message), Some(ShownVisit::Message(state))) => {
                View::Message(Self::message_view(engine, data, message, state.message()))
            }
            (LineType::Confirm(confirm), Some(ShownVisit::Confirm(state))) => {
                View::Confirm(Self::confirm_view(engine, data, confirm, state))
            }
            (LineType::Choice(choice), Some(ShownVisit::Choice(state))) => {
                View::Choice(Self::choice_view(engine, data, choice, state))
            }
            (LineType::Selection(selection), Some(ShownVisit::Selection(state))) => {
                View::Selection(Self::selection_view(engine, data, selection, state))
            }
            (LineType::Input(input), Some(ShownVisit::Input(state))) => {
                View::Input(Self::input_view(engine, data, input, state))
            }
            (LineType::Await(call), _) => View::Await {
                event: call.event.name.clone(),
            },
            (LineType::Wait(_), _) => View::Wait,
            (line_type, state) => unreachable!(
                "the runner only stops on a line it shows, an await or a wait, after visiting it: a {:?} line with {:?}",
                line_type.kind(),
                state
            ),
        }
    }

    /// The choices that nodes are open over, the first opened first: each as it was when its
    /// item was selected.
    pub(crate) fn layers(engine: &Engine, data: &Data, files: &Files) -> Vec<ChoiceView> {
        (data.call_stack.choice_sites())
            .map(|site| {
                let line = (site.cursor.line_position.index())
                    .and_then(|index| files.node(&site.cursor.node)?.get(index));
                let visit = data.visit_log.choice_visit(&site.cursor, site.visit_index);
                let (Some(LineType::Choice(choice)), Some(visit)) =
                    (line.map(|line| &line.r#type), visit)
                else {
                    unreachable!("a node is opened by a visit to a choice")
                };
                Self::choice_view(engine, data, choice, visit)
            })
            .collect()
    }

    pub(crate) fn update(&mut self, engine: &Engine, data: &mut Data, files: &Files) -> bool {
        let view = Self::new(engine, data, files);

        if *self != view {
            *self = view;
            true
        } else {
            false
        }
    }

    fn message_view(
        engine: &Engine,
        data: &Data,
        message: &Message,
        shown: &ShownMessage,
    ) -> MessageView {
        let config = engine.config();
        let language = config.language();

        let actor = message.owner().map(|owner| {
            data.dialogue_ctx
                .actors()
                .get(owner)
                .expect("actor for the message owner should exist")
                .view_actor(language)
        });
        let (text, _) = shown.text(language);
        let line_speed = message
            .options
            .as_ref()
            .and_then(|options| options.speed)
            .unwrap_or_default();
        let lifecycle = MessageLifecycle::at(
            shown,
            config.typing(),
            language,
            line_speed,
            data.clock.now(),
            data.playback.fast_forward_since(),
        );

        MessageView::new(
            actor,
            message.kind(),
            message.face_tag(),
            text.clone(),
            message.data().cloned(),
            lifecycle,
        )
    }

    fn confirm_view(
        engine: &Engine,
        data: &Data,
        confirm: &Confirm,
        cs: &ConfirmVisit,
    ) -> ConfirmView {
        let language = engine.config().language();

        let responses = cs.response_texts.as_ref().map(|response_texts| {
            ConfirmResponses::new(
                response_texts.yes.get(language).to_owned(),
                response_texts.no.get(language).to_owned(),
            )
        });
        let message_view = Self::message_view(engine, data, &confirm.message, &cs.message);

        ConfirmView::new(cs.confirmed, responses, message_view)
    }

    fn choice_view(engine: &Engine, data: &Data, choice: &Choice, cs: &ChoiceVisit) -> ChoiceView {
        let language = engine.config().language();
        let options = choice.options.as_ref();

        let items = cs
            .items()
            .iter()
            .map(|item| {
                let text = item.texts.get(language).to_owned();
                ChoiceItem::new(item.key.clone(), text, item.enabled)
            })
            .collect();
        let default = options.and_then(|options| options.default.clone());
        let selected = cs.selected().map(|s| s.choice_key.clone());
        let message = options
            .and_then(|options| options.message.as_ref())
            .zip(cs.message().shown())
            .map(|(message, state)| Self::message_view(engine, data, message, state));

        // The timeout counts from when the message completed, or from the visit without one.
        // While the message is still typing, none of it has passed. The message view works
        // out when it typed out, which the state records only on the next action.
        let started_at = match &message {
            None => Some(cs.visited_at()),
            Some(message) => message.completed_at(),
        };
        let timeout = options
            .and_then(|options| options.timeout)
            .map(|timeout| timeout.as_duration());
        let expires_at = timeout
            .zip(started_at)
            .map(|(timeout, started_at)| started_at.after(timeout));
        let remaining = timeout.map(|timeout| match expires_at {
            Some(expires_at) => expires_at.since(data.clock.now()),
            None => timeout,
        });

        ChoiceView::new(items, default, remaining, expires_at, selected, message)
    }

    fn selection_view(
        engine: &Engine,
        data: &Data,
        selection: &Selection,
        ss: &SelectionVisit,
    ) -> SelectionView {
        let language = engine.config().language();

        let items = ss
            .texts()
            .iter()
            .map(|(key, texts)| {
                let range = ss.range(key).expect("every item has a range");
                SelectionItem::new(
                    key.clone(),
                    texts.get(language).to_owned(),
                    ss.quantity(key),
                    range,
                )
            })
            .collect();
        let message = selection
            .message()
            .zip(ss.message().shown())
            .map(|(message, state)| Self::message_view(engine, data, message, state));
        let status = if ss.committed().is_some() {
            SelectionStatus::Committed
        } else if ss.is_rejected() {
            SelectionStatus::Rejected
        } else {
            SelectionStatus::Open
        };

        SelectionView::new(items, ss.limits(), status, message)
    }

    fn input_view(engine: &Engine, data: &Data, input: &Input, visit: &InputVisit) -> InputView {
        let language = engine.config().language();
        let text = |texts: &EvaluatedTexts<String>| texts.get(language).to_owned();
        let default = InputOptions::default();
        let options = input.options.as_ref().unwrap_or(&default);

        InputView {
            initial: visit.initial.as_ref().map(text).unwrap_or_default(),
            hint: visit.hint.as_ref().map(text),
            suggestions: visit.suggestions.iter().map(text).collect(),
            keyboard: options.keyboard.unwrap_or_default(),
            rules: InputRules::new(options),
            refusal: visit.refusal(),
            message_view: Self::message_view(engine, data, &input.message, &visit.message),
        }
    }

    pub fn is_message(&self) -> bool {
        matches!(self, View::Message(_))
    }

    pub fn is_confirm(&self) -> bool {
        matches!(self, View::Confirm(_))
    }

    pub fn is_choice(&self) -> bool {
        matches!(self, View::Choice(_))
    }

    pub fn is_selection(&self) -> bool {
        matches!(self, View::Selection(_))
    }

    pub fn is_input(&self) -> bool {
        matches!(self, View::Input(_))
    }

    /// Whether the dialogue waits for the host to complete an event.
    pub fn is_await(&self) -> bool {
        matches!(self, View::Await { .. })
    }

    /// Whether the dialogue waits for time to pass, and goes on by itself.
    pub fn is_wait(&self) -> bool {
        matches!(self, View::Wait)
    }

    /// Whether the dialogue has ended.
    pub fn is_terminated(&self) -> bool {
        matches!(self, View::Terminated(_))
    }

    /// The message shown, if any: a message's, a confirm's, an input's, or a choice's or a selection's
    /// `options.message`. Every other method about the message shown goes through this.
    pub fn as_message(&self) -> Option<&MessageView> {
        match self {
            View::Message(message_view) => Some(message_view),
            View::Confirm(confirm_view) => Some(confirm_view.message_view()),
            View::Input(input_view) => Some(input_view.message_view()),
            View::Choice(choice_view) => choice_view.message_view(),
            View::Selection(selection_view) => selection_view.message_view(),
            View::None | View::Terminated(_) | View::Await { .. } | View::Wait => None,
        }
    }

    pub fn as_confirm(&self) -> Option<&ConfirmView> {
        match self {
            View::Confirm(confirm_view) => Some(confirm_view),
            _ => None,
        }
    }

    pub fn as_choice(&self) -> Option<&ChoiceView> {
        match self {
            View::Choice(choice_view) => Some(choice_view),
            _ => None,
        }
    }

    pub fn as_selection(&self) -> Option<&SelectionView> {
        match self {
            View::Selection(selection_view) => Some(selection_view),
            _ => None,
        }
    }

    pub fn as_input(&self) -> Option<&InputView> {
        match self {
            View::Input(input_view) => Some(input_view),
            _ => None,
        }
    }

    /// The speaker of the message shown. `None` when no message is shown, and when no actor
    /// speaks it: narration, or a system message (see [`View::message_kind`]).
    pub fn actor(&self) -> Option<&ViewActor> {
        self.as_message().and_then(MessageView::actor)
    }

    /// What kind of message is shown (`options.kind`), `None` when no message is shown.
    pub fn message_kind(&self) -> Option<MessageKind> {
        self.as_message().map(MessageView::kind)
    }

    /// The facial expression of the speaker of the message shown (`options.face_tag`). `None`
    /// when no message is shown, and when the message does not write it: show the usual face.
    /// When there is no picture for it, see [`FaceTag::fallbacks`].
    pub fn face_tag(&self) -> Option<FaceTag> {
        self.as_message().and_then(MessageView::face_tag)
    }

    /// Whether the message shown is a system message (`options.kind: system`): one from the
    /// game itself rather than from the story, which the host may show apart.
    pub fn is_system_message(&self) -> bool {
        self.message_kind() == Some(MessageKind::System)
    }

    /// The part of the message shown typed so far, `None` when no message is shown.
    pub fn message(&self) -> Option<&str> {
        self.as_message().map(MessageView::visible_str)
    }

    /// Whether a message is shown.
    pub fn has_message(&self) -> bool {
        self.as_message().is_some()
    }

    /// Whether a message is shown and still typing.
    pub fn is_typing(&self) -> bool {
        self.as_message()
            .is_some_and(|message_view| !message_view.is_completed())
    }

    /// What the player can pick from now: a confirm that can be answered, a choice whose item
    /// can be selected, or a selection that can be changed. `None` otherwise, also while their
    /// message types.
    pub fn selectable(&self) -> Option<Selectable<'_>> {
        match self {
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
    pub fn responses(&self) -> Option<&ConfirmResponses> {
        self.as_confirm().and_then(ConfirmView::responses)
    }

    /// The choice's items while one can be selected (see [`ChoiceView::can_select`]), `None`
    /// otherwise.
    pub fn choices(&self) -> Option<&[ChoiceItem]> {
        self.as_choice()
            .filter(|choice_view| choice_view.can_select())
            .map(ChoiceView::items)
    }

    /// Whether the player can pick from something now: [`View::selectable`] is `Some`.
    pub fn has_available_selectable(&self) -> bool {
        self.selectable().is_some()
    }

    /// Whether a confirm can be answered now (see [`ConfirmView::can_answer`]).
    pub fn has_available_confirm(&self) -> bool {
        self.as_confirm().is_some_and(ConfirmView::can_answer)
    }

    /// Whether a choice's item can be selected now (see [`ChoiceView::can_select`]).
    pub fn has_available_choice(&self) -> bool {
        self.as_choice().is_some_and(ChoiceView::can_select)
    }

    /// Whether an answer can be submitted now (see [`InputView::is_available`]).
    pub fn has_available_input(&self) -> bool {
        self.as_input().is_some_and(InputView::is_available)
    }

    /// Whether a selection's items can be changed now (see [`SelectionView::can_edit`]).
    pub fn has_available_selection(&self) -> bool {
        self.as_selection().is_some_and(SelectionView::can_edit)
    }
}

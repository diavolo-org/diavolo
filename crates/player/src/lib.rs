#![doc = include_str!("../README.md")]

pub mod selectable_list;
mod session;

// The types of `diavolo` that appear in the player's API (or that a host needs to use the
// dialogues it plays, e.g. `Dialogue` to check a dialogue file), so that a host can depend on
// this crate alone.
pub use diavolo::dialogue::{
    Declarations, LoadDialogueError, LoadDialogueErrorKind, ParseDialogueError, imported_paths,
};
pub use diavolo::dialogue::{
    EmphasisName, EventName, FaceCategory, FaceTag, ItemKey, Keyboard, ParamType,
};
pub use diavolo::dialogue::{
    SourcePosition, ValidationError, ValidationErrorKind, ValidationErrors,
};
/// The crate of [`Config::language`]'s type.
pub use diavolo::language_tags;
/// The crate of the type of an event's result ([`Player::complete_event`]).
pub use diavolo::serde_json;
pub use diavolo::{
    ArgChange, ArgValue, CharsPerSecond, ChoiceView, Config, Dialogue, Engine, EventResultError,
    InputRefusal, InputView, InvalidConfigValue, MarkedText, ResumeError, RunError, SavedDialogue,
    SelectionView, SpanKind, StartError, TextSpan, TotalRange, TypingConfig, View,
};

use diavolo::{DialogueCtx, Dispatched, Output, Rejection, Runner};
pub use selectable_list::{ListType, SelectableList};
pub use session::{EndReason, EventId, PlayId, PlayerEvent, SentEvent, Session};

use session::EventSender;
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid dialogue context: {0}")]
    Ctx(String),
    #[error("failed to parse dialogue: {0}")]
    Parse(#[from] LoadDialogueError),
    #[error("failed to instantiate runner: {0}")]
    Instantiate(#[source] StartError),
    #[error("failed to resume the dialogue: {0}")]
    Resume(#[source] ResumeError),
    #[error("invalid args: {0}")]
    Args(String),
    #[error("cannot complete the event: {0}")]
    EventResult(#[from] EventResultError),
    #[error("no dialogue is playing")]
    NotPlaying,
}

/// Plays one dialogue at a time.
///
/// Drive it from the host's loop (e.g. a UI frame or a game system): start a dialogue with
/// [`Player::play`], feed inputs with [`Player::dispatch`] (including [`Input::Tick`] with
/// the time since the last frame, every frame), and read [`Player::view`] and
/// [`Player::selectable_list`] to render it.
///
/// Every dialogue the player plays reports when it starts, its events, arg and view changes, and
/// how it ended through the player's one [`Session`], given by [`Player::new`]. The host
/// can keep that session across dialogues, and redraw only on
/// [`PlayerEvent::ViewChanged`].
///
/// `Player` is `!Send` because it owns a JS context; its [`Session`] is `Send`.
pub struct Player {
    engine: diavolo::Engine,
    runner: Option<diavolo::Runner>,
    /// The data the current dialogue was played with, for [`Player::restart`].
    data: Option<RawDialogueData>,
    selectable_list: Option<SelectableList>,
    /// Sender of the player's session. Dropped with the player, which ends the session.
    events: EventSender,
    /// The current dialogue, until its `Ended` has been sent.
    current: Option<PlayId>,
    /// The id of the next played dialogue.
    next_id: u64,
    /// Whether the view or the selection changed since the last `emit_events`.
    view_changed: bool,
    /// Whether the current line, an expired choice, has been reported as timed out.
    timeout_reported: bool,
}

impl Player {
    /// Creates a player with the default engine, and its session.
    #[allow(clippy::new_without_default)]
    pub fn new() -> (Self, Session) {
        Self::with_engine(Engine::default())
    }

    /// Creates a player with `engine`, and its session.
    pub fn with_engine(engine: Engine) -> (Self, Session) {
        let (events, session) = Session::new();
        let player = Self {
            engine,
            runner: None,
            data: None,
            selectable_list: None,
            events,
            current: None,
            next_id: 0,
            view_changed: false,
            timeout_reported: false,
        };
        (player, session)
    }

    /// The current view of the current dialogue, if any.
    pub fn view(&self) -> Option<&View> {
        self.runner.as_ref().map(Runner::view)
    }

    /// The choices that stay under what [`Player::view`] shows, the lowest first, e.g. the menus
    /// over which what is shown was opened. Each has the item it was opened by selected.
    /// [`Input::Cancel`] goes back to the last.
    pub fn layers(&self) -> &[ChoiceView] {
        self.runner.as_ref().map_or(&[], Runner::layers)
    }

    /// Whether [`Input::Cancel`] goes back to a choice now, e.g. to show a "back" button.
    pub fn can_cancel(&self) -> bool {
        self.current.is_some() && self.runner.as_ref().is_some_and(Runner::can_cancel)
    }

    /// The choice/confirm list currently presented to the user, if any.
    pub fn selectable_list(&self) -> Option<&SelectableList> {
        self.selectable_list.as_ref()
    }

    /// Current values of the current dialogue's args, in declaration order.
    pub fn args(&self) -> Option<Vec<(String, ArgValue)>> {
        self.runner.as_ref().map(Runner::args)
    }

    /// The seed of the current dialogue's random numbers: the one given as
    /// [`RawDialogueData::seed`], or the one taken when none was.
    pub fn seed(&self) -> Option<u64> {
        self.runner.as_ref().map(Runner::seed)
    }

    /// Whether a dialogue is loaded, even one that has finished. [`Player::stop`] unloads it.
    pub fn has_dialogue(&self) -> bool {
        self.runner.is_some()
    }

    /// Starts a dialogue, replacing the current one, and returns its id.
    ///
    /// The previous dialogue, if it has not ended yet, ends with [`EndReason::Replaced`].
    /// Then the new one sends [`PlayerEvent::Started`] with the returned id. On error
    /// nothing is sent and the current dialogue is kept.
    pub fn play(&mut self, data: RawDialogueData) -> Result<PlayId, Error> {
        let runner = self.instantiate(&data)?;
        self.data = Some(data);
        Ok(self.start(runner, EndReason::Replaced, Vec::new()))
    }

    /// Restarts the current dialogue from the beginning with `args`, and returns its new id.
    ///
    /// A dialogue that has finished can be restarted too, but not one that has been stopped
    /// ([`Error::NotPlaying`]). The current dialogue, if it has not ended yet, ends with
    /// [`EndReason::Restarted`]; then the restarted one sends [`PlayerEvent::Started`] with
    /// the returned id, as a newly played dialogue.
    ///
    /// On error (e.g. [`RestartArgs::New`] not matching the dialogue's args, or the
    /// dialogue failing with the given values) nothing is sent and the current dialogue is
    /// kept.
    pub fn restart(&mut self, args: RestartArgs) -> Result<PlayId, Error> {
        let (Some(runner), Some(data)) = (self.runner.as_ref(), self.data.as_ref()) else {
            return Err(Error::NotPlaying);
        };
        let args = match args {
            RestartArgs::Original => data.args.clone(),
            RestartArgs::Current => Some(runner.args_json()),
            RestartArgs::New(args) => Some(args),
        };
        // `self.data` keeps the args given to `play`, which `RestartArgs::Original` refers to.
        let restarted = RawDialogueData {
            args,
            ..data.clone()
        };
        let runner = self.instantiate(&restarted)?;
        Ok(self.start(runner, EndReason::Restarted, Vec::new()))
    }

    /// The current dialogue as it is now, as data for the host to save. It goes on unchanged.
    /// [`Player::resume`] goes on from what is saved.
    ///
    /// Not saved are where the cursor is and whether fast-forward is on. A dialogue that has ended
    /// cannot be saved ([`Error::NotPlaying`]).
    pub fn save(&self) -> Result<SavedDialogue, Error> {
        let runner = (self.runner.as_ref())
            .filter(|_| self.current.is_some())
            .ok_or(Error::NotPlaying)?;
        Ok(runner
            .save()
            .expect("a dialogue that has not ended has not failed, and its outputs are sent"))
    }

    /// Goes on with a dialogue as it was when it was [saved](Player::save), replacing the current
    /// one, and returns its new id.
    ///
    /// `data` is what [`Player::play`] would be given to play it from the beginning. The args and
    /// the random numbers go on from where they were, so [`RawDialogueData::args`] only gives
    /// values to params that were not saved, those the dialogue has got since, and
    /// [`RawDialogueData::seed`] nothing. Both are what [`Player::restart`] starts it with.
    /// For args the game has changed since, call [`Player::set_args`] after this.
    ///
    /// The session gets [`PlayerEvent::Started`] with the new id, then a [`PlayerEvent::Event`],
    /// with a new id too, for each event that was not completed yet: the host does again what it
    /// asks, or goes on with it. Fast-forward is off.
    ///
    /// The dialogue may have changed since it was saved, but not in all ways: see
    /// [`ResumeError::Changed`]. On error nothing is sent and the current dialogue is kept.
    pub fn resume(
        &mut self,
        data: RawDialogueData,
        saved: &SavedDialogue,
    ) -> Result<PlayId, Error> {
        let args = match &data.args {
            Some(args) => Some(args_not_saved(args, saved)?),
            None => None,
        };
        let (dialogue, ctx) = RawDialogueData {
            args,
            seed: None,
            ..data.clone()
        }
        .load_with_ctx()?;
        let runner =
            Runner::resume(self.engine.clone(), dialogue, ctx, saved).map_err(Error::Resume)?;
        self.data = Some(data);
        let pending = runner.pending_events();
        Ok(self.start(runner, EndReason::Replaced, pending))
    }

    /// Stops the current dialogue. If it has not ended yet, it ends with
    /// [`EndReason::Stopped`].
    ///
    /// The dialogue is discarded: it cannot be restarted, and starting it again takes another
    /// [`Player::play`]. To pause it, stop sending [`Input::Tick`] (and other inputs) instead:
    /// the dialogue's time only moves by ticks.
    pub fn stop(&mut self) {
        self.end_current(EndReason::Stopped);
        self.runner = None;
        self.data = None;
        self.selectable_list = None;
        self.view_changed = false;
        self.timeout_reported = false;
    }

    /// Sets args of the current dialogue to values changed outside it, e.g. by the game.
    ///
    /// `args` is a JSON object string of some of the args; the others keep their values.
    /// Any arg can be set, `mut` or not. The values are type-checked,
    /// and on error none of them is set.
    ///
    /// The change is not reported as [`PlayerEvent::ArgsChanged`]. Lines are evaluated when
    /// they are visited, so the current line (e.g. a message interpolating an arg) keeps
    /// its text; the new values apply from the next evaluation (`if:`, texts, `set:`).
    pub fn set_args(&mut self, args: &str) -> Result<(), Error> {
        let runner = self.runner.as_mut().ok_or(Error::NotPlaying)?;
        runner
            .set_args(args)
            .map_err(|e| Error::Args(e.to_string()))
    }

    /// Tells the dialogue that the event `id`, from [`PlayerEvent::Event`], is done, and gives
    /// its result. The dialogue goes on if it waits for the event (an `await` line).
    ///
    /// Returns whether the event was still to be completed. `false` is part of normal play, and
    /// changes nothing: the dialogue has ended since, or the line has sent another event.
    ///
    /// `result` is the event's, of the type it declares ([`SentEvent::result`]), and `None` for
    /// an event that declares none. Fails if it does not fit, and the event stays to be
    /// completed: an awaited one keeps the dialogue waiting.
    pub fn complete_event(
        &mut self,
        id: EventId,
        result: Option<serde_json::Value>,
    ) -> Result<bool, Error> {
        if self.current != Some(id.play) {
            return Ok(false);
        }
        let moves_on = self.view().is_some_and(View::is_await);
        let action = diavolo::Action::Complete {
            id: id.event,
            result,
        };
        let completed = match self.run_action(action, moves_on) {
            Some(Dispatched::Rejected(Rejection::EventResult(error))) => return Err(error.into()),
            Some(dispatched) => dispatched.is_accepted(),
            // It was completed, but the dialogue failed to run on.
            None => return Ok(true),
        };
        if completed {
            self.dispatch(Input::Tick(Duration::ZERO));
        }
        Ok(completed)
    }

    /// Handles a user input.
    pub fn dispatch(&mut self, input: Input) {
        if !self.has_dialogue() {
            tracing::trace!("Skipping input: {:?} for no dialogue", input);
            return;
        }

        let mut maybe_input = Some(input);
        while let Some(input) = maybe_input {
            maybe_input = self.update(input);
        }
        self.emit_events();
    }

    /// Builds a runner for `data`. Nothing about the player changes.
    fn instantiate(&self, data: &RawDialogueData) -> Result<Runner, Error> {
        let (dialogue, ctx) = data.load_with_ctx()?;
        Runner::new(self.engine.clone(), dialogue, ctx).map_err(Error::Instantiate)
    }

    /// Makes `runner` the current dialogue under a new id, ending the previous one, if it
    /// has not ended yet, with `reason`. `pending` are the events it had sent before it was saved.
    fn start(
        &mut self,
        runner: Runner,
        reason: EndReason,
        pending: Vec<diavolo::SentEvent>,
    ) -> PlayId {
        self.end_current(reason);
        let id = PlayId(self.next_id);
        self.next_id += 1;
        self.runner = Some(runner);
        self.selectable_list = None;
        self.current = Some(id);
        self.view_changed = false;
        self.timeout_reported = false;
        self.send(PlayerEvent::Started { id });
        for event in pending {
            self.send(PlayerEvent::Event(SentEvent::new(id, event)));
        }
        // Instantiation already runs the dialogue up to its first waiting line, which may
        // have changed args or even finished it.
        self.emit_events();
        id
    }

    /// Sends the events and arg changes, choice timeout, view change and finish of the current dialogue.
    /// Nothing is sent once it has ended.
    fn emit_events(&mut self) {
        let view_changed = std::mem::take(&mut self.view_changed);
        if self.current.is_none() {
            return;
        }
        let Some(runner) = self.runner.as_mut() else {
            return;
        };

        let exit_code = runner.exit_code();
        // The player never moves past an expired choice by itself, so it is still the view when
        // the input that expired it ends. It stays on screen until `Advance`; report it once.
        let timed_out = match runner.view() {
            View::Choice(choice) if choice.is_expired() => choice.selected().cloned(),
            _ => None,
        };
        let timed_out = match timed_out {
            None => {
                self.timeout_reported = false;
                None
            }
            Some(_) if self.timeout_reported => None,
            Some(key) => {
                self.timeout_reported = true;
                Some(key)
            }
        };

        self.emit_outputs();
        if let Some(key) = timed_out {
            self.send(PlayerEvent::ChoiceTimedOut { key });
        }
        if view_changed {
            self.send(PlayerEvent::ViewChanged);
        }
        if let Some(exit_code) = exit_code {
            self.end_current(EndReason::Finished { exit_code });
        }
    }

    /// Sends the events and the arg changes of the current dialogue, in the order they happened.
    fn emit_outputs(&mut self) {
        let (Some(play), Some(runner)) = (self.current, self.runner.as_mut()) else {
            return;
        };
        for output in runner.take_outputs() {
            self.send(match output {
                Output::ArgsChanged(changes) => PlayerEvent::ArgsChanged(changes),
                Output::Event(event) => PlayerEvent::Event(SentEvent::new(play, event)),
            });
        }
    }

    /// Sends [`PlayerEvent::Ended`] for the current dialogue, if it has not ended yet.
    fn end_current(&mut self, reason: EndReason) {
        if let Some(id) = self.current.take() {
            self.send(PlayerEvent::Ended { id, reason });
        }
    }

    fn send(&self, event: PlayerEvent) {
        // A send error means the session was dropped; the event is simply discarded.
        let _ = self.events.send(event);
    }

    fn update(&mut self, input: Input) -> Option<Input> {
        use diavolo::Action as RunnerAction;
        match input {
            Input::Tick(delta) => {
                if let Some(runner) = &mut self.runner {
                    // A `wait` line that ends runs the lines after it.
                    if let Err(error) = runner.advance_time(delta) {
                        self.fail(error);
                        return None;
                    }
                    let opened_by: Vec<_> = (runner.layers().iter())
                        .map(|layer| layer.selected().cloned())
                        .collect();
                    if runner.update_view().is_some() {
                        let view = runner.view();
                        tracing::trace!("View state changed: {:?}", view);
                        // An expired choice has already picked its default and only waits for
                        // `Advance`: the view offers nothing to select from it.
                        let next = view.selectable().map(SelectableList::from);
                        // The view also changes while the list stays the same (e.g. every tick
                        // of a choice's countdown); keep the cursor where the user left it.
                        self.selectable_list = match (self.selectable_list.take(), next) {
                            (Some(old), Some(mut next)) if old.is_same_list(&next) => {
                                next.state = old.state;
                                Some(next)
                            }
                            // Back at a choice: the cursor is on the item that was selected of
                            // it, if it is still there.
                            (_, Some(mut next)) => {
                                if let Some(Some(key)) = opened_by.get(runner.layers().len()) {
                                    next.move_to_key(key);
                                }
                                Some(next)
                            }
                            (_, None) => None,
                        };
                        self.view_changed = true;
                    }
                }
                None
            }
            Input::MoveCursor(direction) => {
                if let Some(selectable_list) = self.selectable_list.as_mut() {
                    let before = selectable_list.selected();
                    match direction {
                        Direction::Previous => selectable_list.select_previous(),
                        Direction::Next => selectable_list.select_next(),
                    }
                    // Moving past either end leaves the selection as it was.
                    self.view_changed |= selectable_list.selected() != before;
                };
                None
            }
            Input::Hover(index) | Input::Select(index) => {
                let Some(selectable_list) = self.selectable_list.as_mut() else {
                    tracing::trace!("Ignoring {input:?} without a choice/confirm list");
                    return None;
                };
                let before = selectable_list.selected();
                if index < selectable_list.len() && !selectable_list.is_enabled(index) {
                    tracing::trace!("Ignoring {input:?}: the item is not enabled");
                    return None;
                }
                if !selectable_list.select(index) {
                    tracing::warn!(
                        "Ignoring {input:?}: the list has {} items",
                        selectable_list.len()
                    );
                    return None;
                }
                self.view_changed |= selectable_list.selected() != before;
                matches!(input, Input::Select(_)).then_some(Input::Confirm)
            }
            Input::Submit(text) => self.dispatch_action(RunnerAction::Submit(text)),
            Input::Cancel => self.dispatch_action(RunnerAction::Cancel),
            Input::Confirm if self.selectable_list.is_none() => {
                tracing::trace!("Ignoring {input:?} without a choice/confirm list");
                None
            }
            Input::Increase | Input::Decrease | Input::Commit => {
                let Some(ListType::Selection(selection_list)) =
                    self.selectable_list.as_ref().map(|list| &list.r#type)
                else {
                    tracing::trace!("Ignoring {input:?} without a selection");
                    return None;
                };
                let ra = match input {
                    Input::Commit => RunnerAction::Commit,
                    _ => {
                        let selected = self
                            .selectable_list
                            .as_ref()
                            .and_then(SelectableList::selected);
                        let item = selected.and_then(|idx| selection_list.item(idx))?;
                        let step = if matches!(input, Input::Increase) {
                            1
                        } else {
                            -1
                        };
                        RunnerAction::SetQuantity(
                            item.key.clone(),
                            item.quantity().saturating_add(step),
                        )
                    }
                };
                self.dispatch_action(ra)
            }
            Input::ToggleFastForward | Input::Skip | Input::Advance | Input::Confirm => {
                let ra = match input {
                    Input::ToggleFastForward => RunnerAction::ToggleFastForward,
                    Input::Skip => RunnerAction::Skip,
                    Input::Advance => RunnerAction::Advance,
                    Input::Confirm => {
                        let selectable_list = self
                            .selectable_list
                            .as_ref()
                            .expect("selectable_list must be present when confirming selectable");
                        // Only a selection's list can be empty (its items from an expression
                        // that gave none): there is nothing to toggle.
                        let Some(selected_idx) = selectable_list.state.selected() else {
                            tracing::trace!("Ignoring {input:?} without an item under the cursor");
                            return None;
                        };
                        match &selectable_list.r#type {
                            ListType::Confirm(confirm_list) => {
                                let approved = confirm_list.is_approved(selected_idx);
                                RunnerAction::Confirm(approved)
                            }
                            ListType::Choice(choice_list) => {
                                let key = choice_list.selected_key(selected_idx);
                                RunnerAction::Select(key.clone())
                            }
                            ListType::Selection(selection_list) => {
                                let item = selection_list
                                    .item(selected_idx)
                                    .expect("the cursor is on an item");
                                RunnerAction::SetQuantity(item.key.clone(), item.toggled_quantity())
                            }
                        }
                    }
                    _ => unreachable!(),
                };
                self.dispatch_action(ra)
            }
        }
    }

    /// Dispatches `ra` to the runner, and returns the tick that shows its effect, if it was
    /// accepted.
    fn dispatch_action(&mut self, ra: diavolo::Action) -> Option<Input> {
        use diavolo::Action as RunnerAction;
        let moves_on = !matches!(
            ra,
            RunnerAction::Skip
                | RunnerAction::ToggleFastForward
                | RunnerAction::SetQuantity(..)
                | RunnerAction::SetSelected(..)
        );
        let accepted = self
            .run_action(ra, moves_on)
            .is_some_and(|dispatched| dispatched.is_accepted());
        // Show the action's effect without letting time pass.
        accepted.then_some(Input::Tick(Duration::ZERO))
    }

    /// Dispatches `ra` to the runner, which leaves the current line if `moves_on` and it is
    /// accepted. `None` if the dialogue failed, which has ended it.
    fn run_action(&mut self, ra: diavolo::Action, moves_on: bool) -> Option<Dispatched> {
        let dispatched = self
            .runner
            .as_mut()
            .expect("runner must be present when dispatching action")
            .dispatch(ra);
        match dispatched {
            Ok(dispatched) => {
                // The next line may be another choice that has already expired (e.g. with a
                // zero timeout), which never shows a view that has not; report it again.
                if dispatched.is_accepted() && moves_on {
                    self.timeout_reported = false;
                }
                Some(dispatched)
            }
            Err(error) => {
                self.fail(error);
                None
            }
        }
    }

    /// Ends the current dialogue, whose runner failed with `error`.
    fn fail(&mut self, error: RunError) {
        // What the lines before the failing one told the host has happened.
        self.emit_outputs();
        self.end_current(EndReason::Failed(error));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // The session's stream ends right after this, as the sender is dropped with `self`.
        self.end_current(EndReason::Dropped);
    }
}

/// Those of `args`, a JSON object string, that `saved` has no value for.
fn args_not_saved(args: &str, saved: &SavedDialogue) -> Result<String, Error> {
    use serde_json::{Map, Value};
    let saved = saved.args_json().map_err(Error::Resume)?;
    let object = |json: &str| {
        serde_json::from_str::<Map<String, Value>>(json)
            .map_err(|e| Error::Ctx(format!("args: {e}")))
    };
    let (mut args, saved) = (object(args)?, object(&saved)?);
    args.retain(|name, _| !saved.contains_key(name));
    Ok(Value::Object(args).to_string())
}

/// An input from the user or the UI to the current dialogue.
///
/// Unlike [`diavolo::Action`], which commands the runner directly, an input is
/// translated by the [`Player`] (e.g. [`Input::Confirm`] becomes a confirm or a
/// choice selection depending on the cursor).
#[derive(Debug, Clone)]
pub enum Input {
    /// This much time has passed (e.g. since the last frame); refreshes the view.
    ///
    /// This is the dialogue's only source of time: typing, fast-forward, choice timeouts and
    /// `wait` lines progress by the sum of these durations, never by the wall clock. To pause the
    /// dialogue, stop sending ticks; a host can also scale or cap the durations (e.g. for
    /// slow motion, or after a long hitch).
    Tick(Duration),
    Advance,
    Skip,
    ToggleFastForward,
    /// Moves the cursor of the choice/confirm list.
    MoveCursor(Direction),
    /// Moves the cursor of the choice/confirm list to the item at this index (e.g. the item
    /// under the mouse), without confirming it.
    ///
    /// Ignored when there is no list, or no item at the index that can be selected.
    Hover(usize),
    /// Confirms the item under the cursor of the choice/confirm list. On a selection, toggles
    /// the item under the cursor: selects it with quantity 1 (-1 for an item that can only go
    /// below 0), or unselects it.
    Confirm,
    /// Moves the cursor to the item at this index and confirms it (e.g. a click or a tap on
    /// the item): [`Input::Hover`] followed by [`Input::Confirm`].
    ///
    /// Ignored when there is no list, or no item at the index that can be selected. Indexes
    /// follow the list's order, as in [`SelectableList::texts`]; for a confirm, 0 is yes and 1 is no. For a
    /// selection, confirming toggles the item rather than picking it.
    Select(usize),
    /// Raises the quantity of the selection item under the cursor by one. Ignored without a
    /// selection, or where the item's range, `max` or the total do not allow it.
    Increase,
    /// Lowers the quantity of the selection item under the cursor by one; down to 0 unselects
    /// it, and below 0 is allowed where its range is (e.g. selling).
    Decrease,
    /// Commits the selection, which moves on. Ignored without a selection, or while `min` or
    /// the total are not met. Where `options.valid` refuses it, the selection stays and
    /// [`SelectionView::is_rejected`](diavolo::SelectionView::is_rejected) says so.
    Commit,
    /// Goes back to the last of [`Player::layers`], the choice that what is shown was opened
    /// from, e.g. for a "back" button. What the dialogue did since, such as changes to args,
    /// stays done. Ignored without one, or while the dialogue waits for an event to be
    /// completed: see [`Player::can_cancel`].
    Cancel,
    /// Submits the whole text the user answers an input ([`View::Input`]) with, which moves on.
    /// Ignored without one, or while its message is typing. Where the line's options refuse the
    /// answer, the question stays and [`InputView::refusal`] says why.
    ///
    /// The host keeps the text while it is typed, and may check it with [`InputView::check`].
    Submit(String),
}

/// Direction of [`Input::MoveCursor`], in the order of the list's items.
///
/// How the items are laid out (vertically, horizontally, ...) is up to the host, which maps
/// its keys to these (e.g. Up/Left to `Previous`, Down/Right to `Next`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Previous,
    Next,
}

/// The args [`Player::restart`] restarts the dialogue with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartArgs {
    /// The args given to [`Player::play`] or [`Player::resume`], however many times the dialogue
    /// has been restarted since.
    Original,
    /// The current args, including changes made by the dialogue and by
    /// [`Player::set_args`].
    Current,
    /// New args, as a JSON object string of all the args (as given to [`Player::play`]).
    New(String),
}

/// Raw (unparsed) dialogue source and its context.
#[derive(Debug, Default, Clone)]
pub struct RawDialogueData {
    /// Dialogue YAML/JSON source.
    pub raw_dialogue: String,
    /// The path of the dialogue file, with `/`. Errors name it, and the paths of
    /// [`imported_files`](Self::imported_files) start from its directory. `None` for a dialogue
    /// that is in no file.
    pub path: Option<String>,
    /// The content of every file the dialogue imports, and of those they import, by path: its
    /// path in `imports`, put together with the directory of the file that imports it, with `.`
    /// and `..` resolved. [`imported_paths`] gives the paths a file needs.
    pub imported_files: BTreeMap<String, String>,
    /// Actors as a JSON array string.
    pub actors: Option<String>,
    /// Args as a JSON object string.
    pub args: Option<String>,
    /// Whether the dialogue may show system messages (`options.kind: system`). `Some(false)`
    /// refuses a dialogue that has any, e.g. one generated by an AI agent. `None` allows them.
    pub allow_system_messages: Option<bool>,
    /// The seed of the dialogue's random numbers. With the same seed, args and answers it goes
    /// the same way again, also when it is restarted. `None` takes a new one each time, which
    /// [`Player::seed`] tells.
    pub seed: Option<u64>,
}

impl RawDialogueData {
    pub fn new(raw_dialogue: impl Into<String>) -> Self {
        Self {
            raw_dialogue: raw_dialogue.into(),
            ..Default::default()
        }
    }

    /// Sets the path of the dialogue file.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Adds an imported file, by its path (see [`imported_files`](Self::imported_files)).
    pub fn imported_file(mut self, path: impl Into<String>, source: impl Into<String>) -> Self {
        self.imported_files.insert(path.into(), source.into());
        self
    }

    /// Reads and checks the dialogue with the files it imports, as [`Player::play`] does.
    pub fn load(&self) -> Result<Dialogue, LoadDialogueError> {
        // The dialogue itself is the first file read.
        let mut dialogue = Some(&self.raw_dialogue);
        Dialogue::load(self.path.as_deref().unwrap_or_default(), |path| {
            dialogue
                .take()
                .or_else(|| self.imported_files.get(path))
                .cloned()
                .ok_or("it is not among the imported files given")
        })
    }

    /// [`RawDialogueData::load`], with the rest of the data for a runner.
    fn load_with_ctx(&self) -> Result<(Dialogue, DialogueCtx), Error> {
        let ctx = DialogueCtx::builder()
            .actors(self.actors.as_deref())
            .map_err(|e| Error::Ctx(format!("actors: {e}")))?
            .args(self.args.as_deref())
            .map_err(|e| Error::Ctx(format!("args: {e}")))?
            .allow_system_messages(self.allow_system_messages)
            .seed(self.seed)
            .build();
        Ok((self.load()?, ctx))
    }

    /// Sets the args (a JSON object string).
    pub fn args(mut self, args: impl Into<String>) -> Self {
        self.args = Some(args.into());
        self
    }

    /// Allows or refuses system messages (`options.kind: system`).
    pub fn allow_system_messages(mut self, allow: bool) -> Self {
        self.allow_system_messages = Some(allow);
        self
    }

    /// Sets the seed of the dialogue's random numbers.
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diavolo::{ArgChange, View};

    /// Args as [`Player::args`] returns them.
    fn args(values: &[(&str, ArgValue)]) -> Vec<(String, ArgValue)> {
        values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn a_dialogue_plays_with_the_files_it_imports() {
        let raw = "
imports: { game: ../game.d.yml }
nodes:
  main:
  - emit: game.shake
  - message: hi
";
        let data = RawDialogueData::new(raw)
            .path("scenes/intro.yml")
            .imported_file("game.d.yml", "events: { shake: {} }");
        let (mut player, session) = Player::new();
        player.play(data.clone()).unwrap();
        let shaken = std::iter::from_fn(|| session.try_recv())
            .any(|event| matches!(event, PlayerEvent::Event(event) if event.name == "shake"));
        assert!(shaken);
        player.restart(RestartArgs::Original).unwrap();

        let missing = RawDialogueData {
            imported_files: BTreeMap::new(),
            ..data
        };
        assert_eq!(
            player.play(missing).unwrap_err().to_string(),
            "failed to parse dialogue: game.d.yml: cannot be read: \
             it is not among the imported files given (imported by scenes/intro.yml)"
        );
    }

    const TALK: &str = r#"
params: { gold: mut integer }
events: { sound: {}, battle: { result: string } }
nodes:
  main:
  - set: { gold: gold + 1 }
  - emit: sound
  - choice: { fight: Fight, leave: Leave }
    options: { items: { fight: { call: fight } } }
  - exit: gold
  fight:
  - await: battle
  - message: '${prev.result} ${gold}'
"#;

    /// `saved`, as a file of the game gives it back.
    fn reread(saved: SavedDialogue) -> SavedDialogue {
        serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap()
    }

    /// The events a dialogue asks the host to do, with their ids.
    fn asked(events: Vec<PlayerEvent>) -> Vec<(String, EventId)> {
        (events.into_iter())
            .filter_map(|event| match event {
                PlayerEvent::Event(event) => Some((event.name.to_string(), event.id)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_saved_dialogue_goes_on_in_another_player() {
        let data = RawDialogueData::new(TALK).args(r#"{"gold": 1}"#).seed(5);
        let (mut player, session) = Player::new();
        assert!(matches!(player.save(), Err(Error::NotPlaying)));
        run(
            &mut player,
            data.clone(),
            vec![Input::Tick(FRAME), Input::Select(0)],
        );
        player.set_args(r#"{"gold": 40}"#).unwrap();
        let before = asked(events(&session));
        let saved = reread(player.save().unwrap());

        // The same data as it was played with: its args and seed do not undo what was saved.
        let (mut player, session) = Player::new();
        run(&mut player, RawDialogueData::new(CONFIRM), vec![]);
        events(&session);
        let id = player.resume(data, &saved).unwrap();
        let mut sent = events(&session).into_iter();
        assert!(matches!(
            sent.next(),
            Some(PlayerEvent::Ended {
                reason: EndReason::Replaced,
                ..
            })
        ));
        assert_eq!(sent.next(), Some(started(id)));
        let again = asked(sent.collect());
        assert_eq!(again.len(), 2);
        assert_eq!((&*again[0].0, &*again[1].0), ("sound", "battle"));
        assert_ne!(again, before, "they belong to the new play");
        assert!(
            !player
                .complete_event(before[1].1, Some("x".into()))
                .unwrap()
        );

        player.dispatch(Input::Tick(FRAME));
        assert!(player.view().unwrap().is_await());
        assert!(
            player
                .complete_event(again[1].1, Some("win".into()))
                .unwrap()
        );
        let message = player.view().unwrap().as_message().unwrap();
        assert_eq!(message.text(), "win 40");
        // Back at the choice, with the cursor where it was.
        player.dispatch(Input::Cancel);
        assert_eq!(player.selectable_list().unwrap().selected(), Some(0));
        player.dispatch(Input::Select(1));
        assert_eq!(events(&session).last(), Some(&finished(id, 40)));
        assert!(matches!(player.save(), Err(Error::NotPlaying)));

        // It starts over with what it was first played with.
        player.restart(RestartArgs::Original).unwrap();
        assert_eq!(player.args().unwrap(), args(&[("gold", 2.into())]));
        assert_eq!(player.seed(), Some(5));
    }

    #[test]
    fn a_dialogue_resumes_without_args_or_with_those_it_has_got_since() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(TALK);
        run(&mut player, data.clone().args(r#"{"gold": 1}"#), vec![]);
        let saved = player.save().unwrap();

        player.resume(data, &saved).unwrap();
        assert_eq!(player.args().unwrap(), args(&[("gold", 2.into())]));
        player.restart(RestartArgs::Current).unwrap();
        assert_eq!(player.args().unwrap(), args(&[("gold", 3.into())]));

        let changed = TALK.replace("mut integer", "mut integer, name: string");
        let data = RawDialogueData::new(changed);
        events(&session);
        let error = player.resume(data.clone(), &saved).unwrap_err();
        assert!(
            matches!(error, Error::Resume(ResumeError::Start(_))),
            "{error}"
        );
        // The one playing goes on.
        assert_eq!(events(&session), []);
        assert_eq!(player.args().unwrap(), args(&[("gold", 3.into())]));

        let data = data.args(r#"{"gold": 9, "name": "Ann"}"#);
        player.resume(data, &saved).unwrap();
        let expected = args(&[("gold", 2.into()), ("name", "Ann".into())]);
        assert_eq!(player.args().unwrap(), expected);
    }

    const CONFIRM: &str = r#"
nodes:
  main:
  - confirm: OK?
  - if: prev.approved
    exit: 1
  - exit: 2
"#;

    #[test]
    fn cancel_goes_back_to_the_item_selected() {
        let raw = r#"
nodes:
  main:
  - choice: { buy: Buy, sell: Sell, leave: Leave }
    options:
      items:
        sell: { call: goods }
  goods:
  - choice: { herb: Herb, ring: Ring }
"#;
        let (mut player, session) = Player::new();
        player.play(RawDialogueData::new(raw)).unwrap();
        player.dispatch(Input::Tick(Duration::ZERO));
        assert!(!player.can_cancel());
        // Ignored while there is nothing to go back to.
        player.dispatch(Input::Cancel);

        player.dispatch(Input::Select(1));
        assert_eq!(player.selectable_list().unwrap().texts(), ["Herb", "Ring"]);
        assert_eq!(player.selectable_list().unwrap().selected(), Some(0));
        let [menu] = player.layers() else {
            panic!("{:?}", player.layers());
        };
        assert_eq!(menu.selected().unwrap().as_str(), "sell");
        assert!(player.can_cancel());

        while session.try_recv().is_some() {}
        player.dispatch(Input::Cancel);
        assert_eq!(session.try_recv(), Some(PlayerEvent::ViewChanged));
        let list = player.selectable_list().unwrap();
        assert_eq!(list.texts(), ["Buy", "Sell", "Leave"]);
        assert_eq!(list.selected(), Some(1), "the cursor is where it was left");
        assert!(player.layers().is_empty());

        player.dispatch(Input::Select(2));
        assert!(!player.can_cancel());
        assert!(player.view().unwrap().is_terminated());
    }

    const CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

    const HP: &str = r#"
params:
  hp: mut integer
nodes:
  main:
  - confirm: Attack?
  - set: { hp: hp - 3 }
  - set: { hp: hp - 1 }
"#;

    const HP_CHECK: &str = r#"
params:
  hp: mut integer
  name: string
nodes:
  main:
  - confirm: OK?
  - if: hp === 99 && name === 'b'
    exit: 1
  - exit: 2
"#;

    const EXIT_3: &str = "nodes:\n  main:\n  - exit: 3";

    const LONG_MESSAGE: &str = r#"
nodes:
  main:
  - message: The quick brown fox jumps over the lazy dog, again and again and again.
"#;

    /// The duration of one frame at 60 fps.
    const FRAME: Duration = Duration::from_millis(16);

    /// Plays `data` and dispatches `inputs`. Returns the id of the dialogue.
    fn run(player: &mut Player, data: RawDialogueData, inputs: Vec<Input>) -> PlayId {
        let id = player.play(data).expect("play must succeed");
        for input in inputs {
            player.dispatch(input);
        }
        id
    }

    /// Receives every event available now.
    fn events(session: &Session) -> Vec<PlayerEvent> {
        std::iter::from_fn(|| session.try_recv()).collect()
    }

    /// [`events`] without [`PlayerEvent::ViewChanged`].
    fn events_except_view(session: &Session) -> Vec<PlayerEvent> {
        events(session)
            .into_iter()
            .filter(|event| *event != PlayerEvent::ViewChanged)
            .collect()
    }

    fn started(id: PlayId) -> PlayerEvent {
        PlayerEvent::Started { id }
    }

    fn ended(id: PlayId, reason: EndReason) -> PlayerEvent {
        PlayerEvent::Ended { id, reason }
    }

    fn finished(id: PlayId, exit_code: u8) -> PlayerEvent {
        ended(id, EndReason::Finished { exit_code })
    }

    fn timed_out(key: &str) -> PlayerEvent {
        PlayerEvent::ChoiceTimedOut {
            key: key.parse().unwrap(),
        }
    }

    fn view(player: &Player) -> &View {
        player.view().expect("dialogue must be playing")
    }

    fn confirm_inputs() -> Vec<Input> {
        vec![
            Input::Tick(FRAME),
            Input::Skip,
            Input::Tick(FRAME),
            Input::Confirm,
        ]
    }

    const SHOP: &str = r#"
nodes:
  main:
  - selection:
      potion: Potion
      ether: Ether
      junk: Junk
    options:
      quantity:
        max: 3
        items:
          junk: { min: -2, max: 0 }
        total: { max: 3 }
  - exit: '(prev.quantities.potion ?? 0) * 10 + (prev.quantities.junk ?? 0) + 2'
"#;

    fn quantities(player: &Player) -> Vec<i64> {
        match player.selectable_list().map(|list| &list.r#type) {
            Some(ListType::Selection(list)) => {
                list.items.iter().map(|item| item.quantity()).collect()
            }
            other => panic!("not a selection: {other:?}"),
        }
    }

    #[test]
    fn selection_items_are_toggled_changed_and_committed() {
        let (mut player, session) = Player::new();
        let id = run(
            &mut player,
            RawDialogueData::new(SHOP),
            vec![Input::Tick(FRAME)],
        );
        assert_eq!(quantities(&player), [0, 0, 0]);
        // Confirm selects the item under the cursor.
        player.dispatch(Input::Confirm);
        assert_eq!(quantities(&player), [1, 0, 0]);

        player.dispatch(Input::Increase);
        player.dispatch(Input::MoveCursor(Direction::Next));
        // The cursor stays on its item while the quantities change.
        player.dispatch(Input::Increase);
        assert_eq!(player.selectable_list().unwrap().selected(), Some(1));
        assert_eq!(quantities(&player), [2, 1, 0]);
        // The total is at its max.
        player.dispatch(Input::Increase);
        assert_eq!(quantities(&player), [2, 1, 0]);
        player.dispatch(Input::Confirm);
        assert_eq!(quantities(&player), [2, 0, 0]);

        // An item that only goes below 0 toggles to -1.
        player.dispatch(Input::Select(2));
        player.dispatch(Input::Decrease);
        assert_eq!(quantities(&player), [2, 0, -2]);
        player.dispatch(Input::Decrease);
        assert_eq!(quantities(&player), [2, 0, -2]);

        player.dispatch(Input::Commit);
        assert!(player.selectable_list().is_none());
        assert_eq!(*view(&player), View::Terminated(20));
        assert_eq!(
            events_except_view(&session),
            [started(id), finished(id, 20)]
        );
    }

    #[test]
    fn a_selection_without_items_is_only_committed() {
        let (mut player, session) = Player::new();
        let source = "nodes:\n  main:\n  - selection: '[]'\n  - exit: 4\n";
        let id = run(
            &mut player,
            RawDialogueData::new(source),
            vec![Input::Tick(FRAME)],
        );
        let list = player.selectable_list().expect("an empty selection list");
        assert!(list.is_empty());
        assert_eq!(list.selected(), None);
        for input in [
            Input::Confirm,
            Input::MoveCursor(Direction::Next),
            Input::Select(0),
            Input::Increase,
        ] {
            player.dispatch(input);
        }
        player.dispatch(Input::Commit);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 4)]);
    }

    #[test]
    fn selection_inputs_are_ignored_elsewhere() {
        let (mut player, _session) = Player::new();
        run(
            &mut player,
            RawDialogueData::new(CHOICE),
            vec![Input::Tick(FRAME)],
        );
        for input in [Input::Increase, Input::Decrease, Input::Commit] {
            player.dispatch(input);
        }
        assert!(matches!(
            player.selectable_list().map(|list| &list.r#type),
            Some(ListType::Choice(_))
        ));
    }

    #[test]
    fn session_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Session>();
        assert_send::<PlayerEvent>();
    }

    #[test]
    fn is_finished_keeps_pending_events() {
        let (mut player, session) = Player::new();
        let id = run(&mut player, RawDialogueData::new(CHOICE), vec![]);
        drop(player);
        // It is not finished while events are waiting, and asking does not lose them.
        assert!(!session.is_finished());
        assert!(!session.is_finished());
        assert_eq!(
            events(&session),
            [started(id), ended(id, EndReason::Dropped)]
        );
        assert!(session.is_finished());
    }

    #[test]
    fn inputs_without_dialogue_are_ignored() {
        let (mut player, session) = Player::new();
        // Inputs without a dialogue are ignored.
        player.dispatch(Input::Tick(FRAME));
        player.dispatch(Input::Advance);
        assert!(!player.has_dialogue());
        assert!(player.view().is_none());
        assert!(events(&session).is_empty());
    }

    #[test]
    fn confirm_finishes_dialogue() {
        let (mut player, session) = Player::new();
        let id = run(&mut player, RawDialogueData::new(CONFIRM), confirm_inputs());
        // Index 0 (= yes) is selected by default.
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
        // The session goes on as long as the player lives.
        assert!(!session.is_finished());
        assert_eq!(view(&player), &View::Terminated(1));
    }

    #[test]
    fn choice() {
        let (mut player, session) = Player::new();
        let inputs = vec![
            Input::Tick(FRAME),
            Input::MoveCursor(Direction::Next),
            Input::Confirm,
        ];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn select_is_clamped() {
        let (mut player, session) = Player::new();
        let inputs = vec![
            Input::Tick(FRAME),
            Input::MoveCursor(Direction::Next),
            Input::MoveCursor(Direction::Next),
            Input::MoveCursor(Direction::Next),
            Input::Confirm,
        ];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        // Moving past the end stays on the last item (b).
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn select_confirms_choice_at_index() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Select(1)];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn the_cursor_passes_over_items_that_are_not_enabled() {
        const DISABLED: &str = r#"
nodes:
  main:
  - choice: [a, b, c, d]
    options:
      items:
        '0': { enabled: 'false' }
        '2': { enabled: 'false' }
  - exit: Number(prev.selected)
"#;
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME)];
        let id = run(&mut player, RawDialogueData::new(DISABLED), inputs);
        let list = player.selectable_list().unwrap();
        assert_eq!(list.texts(), ["a", "b", "c", "d"]);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|index| list.is_enabled(index)),
            [false, true, false, true, false]
        );
        events(&session);

        for (input, expected) in [
            (Input::MoveCursor(Direction::Previous), 1),
            (Input::Hover(2), 1),
            (Input::Select(0), 1),
            (Input::MoveCursor(Direction::Next), 3),
            (Input::MoveCursor(Direction::Next), 3),
            (Input::MoveCursor(Direction::Previous), 1),
            (Input::MoveCursor(Direction::Next), 3),
        ] {
            let what = format!("{input:?}");
            player.dispatch(input);
            let selected = player.selectable_list().unwrap().selected();
            assert_eq!(selected, Some(expected), "{what}");
        }
        player.dispatch(Input::Confirm);
        assert_eq!(events_except_view(&session), [finished(id, 3)]);
    }

    #[test]
    fn select_confirms_confirm_at_index() {
        let (mut player, session) = Player::new();
        // 1 is "no" in a confirm.
        let inputs = vec![
            Input::Tick(FRAME),
            Input::Skip,
            Input::Tick(FRAME),
            Input::Select(1),
        ];
        let id = run(&mut player, RawDialogueData::new(CONFIRM), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 2)]);
    }

    #[test]
    fn hover_moves_cursor_without_confirming() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME)];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        events(&session);

        player.dispatch(Input::Hover(1));
        assert_eq!(player.selectable_list().unwrap().selected(), Some(1));
        assert_eq!(events(&session), [PlayerEvent::ViewChanged]);
        // Hovering over the same item changes nothing in the view, so nothing is sent.
        player.dispatch(Input::Hover(1));
        assert!(events(&session).is_empty());

        player.dispatch(Input::Confirm);
        assert_eq!(events_except_view(&session), [finished(id, 1)]);
    }

    #[test]
    fn select_and_hover_out_of_range_are_ignored() {
        let (mut player, session) = Player::new();
        // Select / Hover before the list is shown are ignored.
        let inputs = vec![Input::Select(0), Input::Hover(0), Input::Tick(FRAME)];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        events(&session);

        player.dispatch(Input::Hover(2));
        player.dispatch(Input::Select(2));
        assert_eq!(player.selectable_list().unwrap().selected(), Some(0));
        assert!(events(&session).is_empty());

        player.dispatch(Input::Select(0));
        assert_eq!(events_except_view(&session), [finished(id, 2)]);
    }

    const TIMED_CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
    options:
      default: b
      timeout: 1.0
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

    #[test]
    fn cursor_is_kept_while_the_countdown_runs() {
        let (mut player, _session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::MoveCursor(Direction::Next)];
        run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        // The view is updated whenever the remaining time changes, but the cursor stays where it
        // is.
        for _ in 0..5 {
            player.dispatch(Input::Tick(FRAME));
        }
        assert_eq!(player.selectable_list().unwrap().selected(), Some(1));
    }

    #[test]
    fn expired_choice_drops_the_list_and_waits_for_advance() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Tick(Duration::from_millis(500))];
        let id = run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id)]);
        // The timeout is reported, and the player stops with the default item (b) selected.
        player.dispatch(Input::Tick(Duration::from_millis(600)));
        assert_eq!(events_except_view(&session), [timed_out("b")]);
        let View::Choice(choice) = view(&player) else {
            panic!("the expired choice must stay on screen");
        };
        assert_eq!(choice.selected().map(|key| key.as_str()), Some("b"));
        // Nothing can be selected from an expired choice: there is no list, and Confirm is ignored.
        assert!(player.selectable_list().is_none());
        player.dispatch(Input::Confirm);
        assert!(events_except_view(&session).is_empty());
        // Advancing goes on with the default item (b).
        player.dispatch(Input::Advance);
        assert_eq!(events_except_view(&session), [finished(id, 1)]);
    }

    #[test]
    fn timeout_is_reported_once_while_waiting() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Tick(Duration::from_secs(2))];
        let id = run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), timed_out("b")]);
        // The timeout is reported only once, however long the expired choice is shown.
        for _ in 0..5 {
            player.dispatch(Input::Tick(FRAME));
        }
        assert!(events_except_view(&session).is_empty());
    }

    #[test]
    fn manual_selection_is_not_reported_as_timeout() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Select(0)];
        let id = run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 2)]);
    }

    const TIMED_CHOICE_THEN_EVAL: &str = r#"
params:
  count: mut integer
nodes:
  main:
  - choice:
      a: A
    options:
      timeout: 0.5
  - set: { count: count + 1 }
  - choice:
      c: C
      d: D
    options:
      default: d
      timeout: 0
  - set: { count: count + 1 }
"#;

    #[test]
    fn choices_expiring_back_to_back_are_each_reported() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(TIMED_CHOICE_THEN_EVAL).args(r#"{"count": 0}"#);
        let id = run(&mut player, data, vec![Input::Tick(FRAME)]);
        events(&session);
        // Without a default, the first item is selected.
        player.dispatch(Input::Tick(Duration::from_secs(1)));
        assert_eq!(events_except_view(&session), [timed_out("a")]);
        // The next choice, with a time limit of 0 seconds, times out at once. The arg changes of
        // the line before it come first.
        player.dispatch(Input::Advance);
        assert_eq!(
            events_except_view(&session),
            [
                PlayerEvent::ArgsChanged(vec![ArgChange {
                    key: "count".into(),
                    old: ArgValue::from(0),
                    new: ArgValue::from(1),
                }]),
                timed_out("d"),
            ]
        );
        player.dispatch(Input::Advance);
        assert_eq!(
            events_except_view(&session),
            [
                PlayerEvent::ArgsChanged(vec![ArgChange {
                    key: "count".into(),
                    old: ArgValue::from(1),
                    new: ArgValue::from(2),
                }]),
                finished(id, 0),
            ]
        );
    }

    #[test]
    fn confirm_without_list_is_ignored() {
        let (mut player, session) = Player::new();
        // Confirm before the list is shown is ignored (and does not panic).
        let inputs = vec![Input::Confirm, Input::Tick(FRAME), Input::Confirm];
        let id = run(&mut player, RawDialogueData::new(CONFIRM), inputs);
        assert!(player.selectable_list().is_none());
        assert_eq!(events_except_view(&session), [started(id)]);
    }

    /// The number of characters of the message shown now.
    fn visible_chars(player: &Player) -> usize {
        match view(player) {
            View::Message(message) => message.visible_chars(),
            other => panic!("expected a message, got {other:?}"),
        }
    }

    #[test]
    fn typing_progresses_only_by_ticks() {
        let (mut player, _session) = Player::new();
        run(&mut player, RawDialogueData::new(LONG_MESSAGE), vec![]);

        player.dispatch(Input::Tick(Duration::ZERO));
        assert_eq!(visible_chars(&player), 0);
        // Real time does not type any characters: only Tick does.
        std::thread::sleep(Duration::from_millis(500));
        player.dispatch(Input::Tick(Duration::ZERO));
        assert_eq!(visible_chars(&player), 0);

        player.dispatch(Input::Tick(Duration::from_secs(1)));
        let typed = visible_chars(&player);
        assert!(typed > 0, "typing must progress by the ticked time");
        // The same time gives the same number of characters (it is deterministic).
        let (mut other, _session) = Player::new();
        run(&mut other, RawDialogueData::new(LONG_MESSAGE), vec![]);
        other.dispatch(Input::Tick(Duration::from_millis(400)));
        other.dispatch(Input::Tick(Duration::from_millis(600)));
        assert_eq!(visible_chars(&other), typed);
    }

    #[test]
    fn session_reports_arg_changes_then_ended() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let id = run(&mut player, data, confirm_inputs());
        // Two assignments during one dispatch are combined into one change. The events of one
        // dispatch come in the order ArgsChanged, ViewChanged, Ended.
        assert_eq!(
            events(&session),
            [
                started(id),
                // Tick: first shown
                PlayerEvent::ViewChanged,
                // Skip: the whole message is shown
                PlayerEvent::ViewChanged,
                // Confirm: assigns and finishes
                PlayerEvent::ArgsChanged(vec![ArgChange {
                    key: "hp".into(),
                    old: ArgValue::from(10),
                    new: ArgValue::from(6),
                }]),
                PlayerEvent::ViewChanged,
                finished(id, 0),
            ]
        );
        assert_eq!(player.args(), Some(args(&[("hp", 6.into())])));
    }

    #[test]
    fn compound_args_are_reported_and_restarted_as_json() {
        const BAG: &str = r#"
params:
  bag: mut list<string>
nodes:
  main:
  - confirm: Take it?
  - set: { bag: '[...bag, "potion"]' }
"#;
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(BAG).args(r#"{"bag": ["ether"]}"#);
        run(&mut player, data, confirm_inputs());
        let changes: Vec<String> = events(&session)
            .into_iter()
            .filter_map(|event| match event {
                PlayerEvent::ArgsChanged(changes) => Some(changes),
                _ => None,
            })
            .flatten()
            .map(|change| format!("{}: {} -> {}", change.key, change.old, change.new))
            .collect();
        assert_eq!(changes, [r#"bag: ["ether"] -> ["ether","potion"]"#]);
        assert_eq!(
            player.args(),
            Some(args(&[(
                "bag",
                vec![ArgValue::from("ether"), ArgValue::from("potion")].into()
            )]))
        );
    }

    #[test]
    fn set_args_applies_to_later_lines_without_args_changed() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP_CHECK).args(r#"{"hp": 10, "name": "a"}"#);
        let id = player.play(data).unwrap();
        // `name` can be changed too, though it is not `mut`.
        player.set_args(r#"{"hp": 99, "name": "b"}"#).unwrap();
        assert_eq!(
            player.args(),
            Some(args(&[("hp", 99.into()), ("name", "b".into())]))
        );

        for input in confirm_inputs() {
            player.dispatch(input);
        }
        // The `if:` of a later line uses the new value, and no ArgsChanged is sent.
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn invalid_set_args_is_rejected() {
        let (mut player, _session) = Player::new();
        assert!(matches!(
            player.set_args(r#"{"hp": 1}"#),
            Err(Error::NotPlaying)
        ));

        let data = RawDialogueData::new(HP_CHECK).args(r#"{"hp": 10, "name": "a"}"#);
        player.play(data).unwrap();
        for args in [r#"{"hp": 1, "name": 2}"#, r#"{"mp": 1}"#, "{"] {
            assert!(
                matches!(player.set_args(args), Err(Error::Args(_))),
                "{args}"
            );
        }
        // Nothing is changed on an error.
        assert_eq!(
            player.args(),
            Some(args(&[("hp", 10.into()), ("name", "a".into())]))
        );
    }

    #[test]
    fn view_changed_is_reported_on_view_and_selection_changes() {
        let (mut player, session) = Player::new();
        let id = player.play(RawDialogueData::new(CHOICE)).unwrap();
        // Nothing is shown until the first Tick.
        assert_eq!(events(&session), [started(id)]);

        let mut step = |input| {
            player.dispatch(input);
            events(&session)
        };
        assert_eq!(step(Input::Tick(FRAME)), [PlayerEvent::ViewChanged]);
        // Nothing is sent when the view does not change.
        assert!(step(Input::Tick(FRAME)).is_empty());
        // Moving the cursor is sent as a change of the view too.
        assert_eq!(
            step(Input::MoveCursor(Direction::Next)),
            [PlayerEvent::ViewChanged]
        );
        // Nothing is sent when the cursor is already at the end and does not move.
        assert!(step(Input::MoveCursor(Direction::Next)).is_empty());
        assert_eq!(
            step(Input::MoveCursor(Direction::Previous)),
            [PlayerEvent::ViewChanged]
        );
    }

    #[test]
    fn changes_of_several_args_are_sent_as_one_event() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "params:\n  hp: mut integer\n  mp: mut integer\nnodes:\n  main:\n  - set: { mp: 1, hp: 2 }\n  - confirm: OK?\n",
        )
        .args(r#"{"hp": 10, "mp": 20}"#);
        let id = player.play(data).unwrap();
        // Changes within one step are combined into one event, in the order the args first changed.
        assert_eq!(
            events(&session),
            [
                started(id),
                PlayerEvent::ArgsChanged(vec![
                    ArgChange {
                        key: "mp".into(),
                        old: ArgValue::from(20),
                        new: ArgValue::from(1),
                    },
                    ArgChange {
                        key: "hp".into(),
                        old: ArgValue::from(10),
                        new: ArgValue::from(2),
                    },
                ]),
            ]
        );
    }

    #[test]
    fn one_session_spans_every_played_dialogue() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "params:\n  hp: mut integer\nnodes:\n  main:\n  - set: { hp: 1 }\n  - confirm: OK?\n",
        )
        .args(r#"{"hp": 10}"#);
        let first = player.play(data).unwrap();
        // Replace it with a dialogue that finishes as soon as it is loaded.
        let second = player.play(RawDialogueData::new(EXIT_3)).unwrap();
        let third = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        assert!(first < second && second < third);

        // Each play goes from Started to Ended, and an Ended comes right before the next Started.
        let events = events(&session);
        assert!(matches!(
            events.as_slice(),
            [
                PlayerEvent::Started { id: a },
                PlayerEvent::ArgsChanged(changes),
                PlayerEvent::Ended { id: b, reason: EndReason::Replaced },
                PlayerEvent::Started { id: c },
                PlayerEvent::Ended { id: d, reason: EndReason::Finished { exit_code: 3 } },
                PlayerEvent::Started { id: e },
            ] if *a == first && *b == first && changes[0].new == ArgValue::from(1)
                && *c == second && *d == second && *e == third
        ));
        assert!(!session.is_finished());
    }

    #[test]
    fn replace_and_stop_end_dialogues_with_reason() {
        let (mut player, session) = Player::new();

        let first = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        let second = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        player.stop();
        assert_eq!(
            events(&session),
            [
                started(first),
                ended(first, EndReason::Replaced),
                started(second),
                ended(second, EndReason::Stopped),
            ]
        );
        assert!(!player.has_dialogue());

        // Stopping does nothing when nothing is playing.
        player.stop();
        assert!(events(&session).is_empty());
    }

    #[test]
    fn drop_ends_dialogue_and_session() {
        let (mut player, session) = Player::new();
        let id = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        drop(player);
        assert_eq!(
            events(&session),
            [started(id), ended(id, EndReason::Dropped)]
        );
        // Dropping the player finishes the session too.
        assert!(session.is_finished());
    }

    #[test]
    fn drop_without_dialogue_ends_session() {
        let (player, session) = Player::new();
        drop(player);
        assert!(events(&session).is_empty());
        assert!(session.is_finished());
    }

    #[test]
    fn ended_dialogue_gets_no_more_events() {
        let (mut player, session) = Player::new();
        let first = player.play(RawDialogueData::new(EXIT_3)).unwrap();
        // For a dialogue that has ended, no ViewChanged is sent even if a Tick changes the view,
        // and replacing or dropping it does not send Ended again.
        player.dispatch(Input::Tick(FRAME));
        assert_eq!(view(&player), &View::Terminated(3));
        let second = player.play(RawDialogueData::new(EXIT_3)).unwrap();
        drop(player);
        assert_eq!(
            events(&session),
            [
                started(first),
                finished(first, 3),
                started(second),
                finished(second, 3),
            ]
        );
    }

    #[test]
    fn a_wait_goes_on_with_a_tick() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "params:\n  n: mut integer\nnodes:\n  main:\n  - wait: 1\n  - set: { n: 2 }\n  - exit: 3\n",
        )
        .args(r#"{"n": 1}"#);
        let id = run(&mut player, data, vec![Input::Tick(FRAME), Input::Advance]);
        assert_eq!(events_except_view(&session), [started(id)]);
        assert!(view(&player).is_wait());

        player.dispatch(Input::Tick(Duration::from_secs(1)));
        let events = events_except_view(&session);
        assert!(
            matches!(events[0], PlayerEvent::ArgsChanged(_)),
            "{events:?}"
        );
        assert_eq!(events[1..], [finished(id, 3)]);
    }

    #[test]
    fn a_dialogue_that_fails_after_a_wait_ends_as_failed() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "nodes:\n  main:\n  - wait: 1\n  - id: a\n    compute: nowhere()\n",
        );
        run(&mut player, data, vec![Input::Tick(Duration::from_secs(1))]);
        let events = events_except_view(&session);
        assert!(
            matches!(
                &events[..],
                [
                    PlayerEvent::Started { .. },
                    PlayerEvent::Ended {
                        reason: EndReason::Failed(RunError::Js(_)),
                        ..
                    }
                ]
            ),
            "{events:?}"
        );
        player.dispatch(Input::Tick(FRAME));
        assert!(events_except_view(&session).is_empty());
    }

    #[test]
    fn a_dialogue_that_fails_on_an_input_ends_as_failed() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "nodes:\n  main:\n  - confirm: OK?\n  - id: x\n    compute: nowhere()\n",
        );
        let id = run(
            &mut player,
            data,
            vec![Input::Tick(Duration::from_secs(10)), Input::Confirm],
        );
        let events = events_except_view(&session);
        let [
            first,
            PlayerEvent::Ended {
                id: ended,
                reason: EndReason::Failed(error),
            },
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        assert_eq!((first, *ended), (&started(id), id));
        assert!(
            matches!(error, RunError::Js(message) if message.contains("nowhere")),
            "{error:?}"
        );

        // Nothing more happens to it.
        player.dispatch(Input::Confirm);
        player.dispatch(Input::Tick(FRAME));
        assert!(events_except_view(&session).is_empty());
    }

    #[test]
    fn failed_play_keeps_current_dialogue() {
        let (mut player, session) = Player::new();
        let id = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        assert!(matches!(
            player.play(RawDialogueData::new("nodes: [")),
            Err(Error::Parse(_))
        ));
        // When loading fails, the current dialogue goes on and nothing is sent.
        assert!(player.has_dialogue());
        assert_eq!(events(&session), [started(id)]);
    }

    /// Plays [`HP`] with `hp: 10` and confirms, which makes the dialogue set `hp` to 6 and
    /// finish. Returns the player, its session (emptied) and the dialogue's id.
    fn finished_hp() -> (Player, Session, PlayId) {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let id = run(&mut player, data, confirm_inputs());
        assert_eq!(player.args(), Some(args(&[("hp", 6.into())])));
        events(&session);
        (player, session, id)
    }

    #[test]
    fn restart_with_original_args() {
        let (mut player, session, first) = finished_hp();
        let second = player.restart(RestartArgs::Original).unwrap();
        assert!(first < second);
        // A dialogue that has ended can be restarted too. No Ended is sent, since it had already
        // ended.
        assert_eq!(events(&session), [started(second)]);
        assert_eq!(player.args(), Some(args(&[("hp", 10.into())])));
        // It starts over from the first line.
        player.dispatch(Input::Tick(FRAME));
        assert!(matches!(view(&player), View::Confirm(_)));
    }

    #[test]
    fn restart_with_current_args() {
        let (mut player, _session, _) = finished_hp();
        // Values the dialogue has changed are kept.
        player.restart(RestartArgs::Current).unwrap();
        assert_eq!(player.args(), Some(args(&[("hp", 6.into())])));
        // Values changed with set_args are kept too.
        player.set_args(r#"{"hp": 20}"#).unwrap();
        player.restart(RestartArgs::Current).unwrap();
        assert_eq!(player.args(), Some(args(&[("hp", 20.into())])));
    }

    #[test]
    fn restart_with_new_args() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let first = player.play(data).unwrap();
        let second = player
            .restart(RestartArgs::New(r#"{"hp": 50}"#.into()))
            .unwrap();
        // A dialogue that has not ended ends with Restarted, and starts with a new id.
        assert_eq!(
            events(&session),
            [
                started(first),
                ended(first, EndReason::Restarted),
                started(second),
            ]
        );
        assert_eq!(player.args(), Some(args(&[("hp", 50.into())])));

        // Even after restarting with other args, Original means the args given to play.
        player.restart(RestartArgs::Original).unwrap();
        assert_eq!(player.args(), Some(args(&[("hp", 10.into())])));
    }

    #[test]
    fn restart_without_args_dialogue() {
        let (mut player, session) = Player::new();
        let first = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        // A dialogue without args can be restarted with Current too.
        let second = player.restart(RestartArgs::Current).unwrap();
        assert_eq!(
            events(&session),
            [
                started(first),
                ended(first, EndReason::Restarted),
                started(second),
            ]
        );
    }

    #[test]
    fn failed_restart_keeps_current_dialogue() {
        let (mut player, session) = Player::new();
        assert!(matches!(
            player.restart(RestartArgs::Original),
            Err(Error::NotPlaying)
        ));

        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let id = player.play(data).unwrap();
        for args in [r#"{"hp": "x"}"#, r#"{}"#, "{"] {
            assert!(
                player.restart(RestartArgs::New(args.into())).is_err(),
                "{args}"
            );
        }
        // When it fails, the current dialogue goes on and nothing is sent.
        assert_eq!(events(&session), [started(id)]);
        assert_eq!(player.args(), Some(args(&[("hp", 10.into())])));

        // A stopped dialogue cannot be restarted.
        player.stop();
        assert!(matches!(
            player.restart(RestartArgs::Original),
            Err(Error::NotPlaying)
        ));
    }

    const BATTLE: &str = r#"
params:
  gold: mut integer
events:
  fade: {}
  battle:
    params: { enemy: string }
    result: string
nodes:
  main:
  - set: { gold: 1 }
  - id: faded
    emit: fade
  - set: { gold: 2 }
  - id: fight
    await: battle
    args: { enemy: '"slime"' }
  - message: ${lines.fight.result} ${lines.faded.completed}
"#;

    fn battle() -> RawDialogueData {
        RawDialogueData::new(BATTLE).args(r#"{"gold": 0}"#)
    }

    fn sent(events: &[PlayerEvent]) -> Vec<SentEvent> {
        events
            .iter()
            .filter_map(|event| match event {
                PlayerEvent::Event(event) => Some(event.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn events_are_sent_in_order_and_completed() {
        let (mut player, session) = Player::new();
        let id = player.play(battle()).unwrap();
        let received = events(&session);
        let [fade, fight] = <[_; 2]>::try_from(sent(&received)).unwrap();
        let change = |old: i64, new: i64| {
            PlayerEvent::ArgsChanged(vec![ArgChange {
                key: "gold".into(),
                old: old.into(),
                new: new.into(),
            }])
        };
        assert_eq!(
            received,
            [
                started(id),
                change(0, 1),
                PlayerEvent::Event(fade.clone()),
                change(1, 2),
                PlayerEvent::Event(fight.clone()),
            ]
        );
        assert!(!fade.awaited && fight.awaited);
        assert_eq!(fight.result, Some(ParamType::String));
        assert_eq!(fight.arg("enemy"), Some(&ArgValue::from("slime")));

        // The user has nothing to do while it waits.
        player.dispatch(Input::Tick(FRAME));
        assert!(view(&player).is_await());
        assert!(player.selectable_list().is_none());
        events(&session);
        player.dispatch(Input::Advance);
        player.dispatch(Input::Skip);
        assert!(events(&session).is_empty());

        assert!(player.complete_event(fade.id, None).unwrap());
        assert!(view(&player).is_await());

        // A result that does not fit is told to the host, and the dialogue waits on.
        let error = player.complete_event(fight.id, None).unwrap_err();
        assert!(matches!(error, Error::EventResult(_)), "{error}");
        assert!(view(&player).is_await());

        // The view shows the next line at once.
        assert!(player.complete_event(fight.id, Some("win".into())).unwrap());
        assert_eq!(events(&session), [PlayerEvent::ViewChanged]);
        player.dispatch(Input::Skip);
        assert_eq!(view(&player).message(), Some("win true"));
        assert!(!player.complete_event(fight.id, Some("win".into())).unwrap());
    }

    /// A late completion must not end the wait of another dialogue.
    #[test]
    fn completing_an_event_of_another_dialogue_changes_nothing() {
        let (mut player, session) = Player::new();
        player.play(battle()).unwrap();
        let old = sent(&events(&session)).pop().unwrap();
        player.restart(RestartArgs::Original).unwrap();
        let new = sent(&events(&session)).pop().unwrap();
        assert_ne!(old.id, new.id);

        assert!(!player.complete_event(old.id, Some("win".into())).unwrap());
        assert!(player.complete_event(new.id, Some("win".into())).unwrap());
        player.stop();
        assert!(!player.complete_event(new.id, Some("win".into())).unwrap());
    }

    /// An emitted event completed while an expired choice is shown does not report the choice
    /// again.
    #[test]
    fn completing_an_emitted_event_leaves_the_line_shown() {
        let (mut player, session) = Player::new();
        player
            .play(RawDialogueData::new(
                "events:\n  fade: {}\nnodes:\n  main:\n  - emit: fade\n  - choice: [a]\n    options:\n      timeout: 1\n",
            ))
            .unwrap();
        let fade = sent(&events(&session)).pop().unwrap();
        player.dispatch(Input::Tick(Duration::from_secs(2)));
        assert_eq!(events_except_view(&session), [timed_out("0")]);
        assert!(player.complete_event(fade.id, None).unwrap());
        assert!(events(&session).is_empty());
    }

    /// What was sent before a line that fails has happened.
    #[test]
    fn events_before_a_failure_are_sent() {
        let (mut player, session) = Player::new();
        let id = player
            .play(RawDialogueData::new(
                "events:\n  wait: {}\n  fade: {}\nnodes:\n  main:\n  - await: wait\n  - emit: fade\n  - id: x\n    compute: nothing.here\n",
            ))
            .unwrap();
        let wait = sent(&events(&session)).pop().unwrap();
        assert!(player.complete_event(wait.id, None).unwrap());
        let received = events(&session);
        assert_eq!(sent(&received)[0].name, "fade");
        assert!(matches!(
            received.last(),
            Some(PlayerEvent::Ended { id: ended, reason: EndReason::Failed(_) }) if *ended == id
        ));
    }

    #[test]
    fn an_input_is_answered_with_a_text() {
        let (mut player, session) = Player::new();
        player
            .play(RawDialogueData::new(
                "nodes:\n  main:\n  - input: Name?\n    options:\n      max_length: 5\n  - message: 'Hi ${prev.value}'\n",
            ))
            .unwrap();
        player.dispatch(Input::Tick(Duration::ZERO));
        // Ignored while the question is typing.
        player.dispatch(Input::Submit("Ann".into()));
        player.dispatch(Input::Skip);
        assert!(player.selectable_list().is_none());
        events(&session);

        for input in [Input::Confirm, Input::Advance, Input::Commit] {
            player.dispatch(input);
        }
        assert!(events(&session).is_empty());

        player.dispatch(Input::Submit("Annabel".into()));
        assert_eq!(events(&session), [PlayerEvent::ViewChanged]);
        let input = view(&player).as_input().unwrap();
        assert_eq!(input.refusal(), Some(InputRefusal::TooLong));

        player.dispatch(Input::Submit("Ann".into()));
        player.dispatch(Input::Skip);
        assert_eq!(view(&player).message(), Some("Hi Ann"));
    }
}

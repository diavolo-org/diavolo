//! A plugin that builds diavolo's dialogue engine into Bevy.
//!
//! Dialogues are controlled with [`DialogueCommand`] messages. What happens in them comes back as
//! messages, such as [`DialogueStarted`], and in the [`DialogueView`] resource.
//!
//! The [`Player`] that plays the dialogues has a JS context and is therefore `!Send`: the plugin
//! keeps it as a non-send resource and only uses it on the main thread. The systems of the app only
//! use messages and resources, so they can run in parallel.
//!
//! A dialogue's time advances by the elapsed time of [`Time`] (`Time<Virtual>` in `Update`). It
//! therefore needs [`TimePlugin`](bevy::time::TimePlugin) (part of `MinimalPlugins` and
//! `DefaultPlugins`), and stopping or slowing down the virtual time stops or slows down the
//! dialogue too. Pause the game with `Time<Virtual>::pause`. While it is paused, inputs to the
//! dialogue ([`DialogueCommand::Input`]) are discarded as well, and [`DialogueView::paused`] is
//! `true`.
//!
//! With the feature `asset` (on by default), dialogue files are loaded as [`DialogueAsset`]s and
//! played with [`DialogueCommand::PlayAsset`]. This needs `AssetPlugin`.
//!
//! With the feature `input` (on by default), adding `DiavoloInputPlugin` lets the keyboard and
//! gamepads control the dialogue (`DialogueBindings` changes the bindings).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use bevy_diavolo::prelude::*;
//!
//! fn start(mut commands: MessageWriter<DialogueCommand>) {
//!     commands.write(DialogueCommand::Play(RawDialogueData::new(
//!         "nodes:\n  main:\n  - message: Hello",
//!     )));
//! }
//!
//! App::new()
//!     .add_plugins((MinimalPlugins, DiavoloPlugin::default()))
//!     .add_systems(Startup, start)
//!     .run();
//! ```

/// Compiles the README's example as a doctest.
#[cfg(all(doctest, feature = "asset", feature = "input"))]
#[doc = include_str!("../README.md")]
struct Readme;

#[cfg(feature = "asset")]
mod asset;
#[cfg(feature = "input")]
mod input;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use diavolo_player::{Player, PlayerEvent, Session};
use std::collections::VecDeque;

#[cfg(feature = "asset")]
pub use asset::{AssetDialogueData, DialogueAsset, DialogueLoader, DialogueLoaderError};
#[cfg(feature = "input")]
pub use input::{Binding, DialogueBindings, DiavoloInputPlugin, FastForwardMode};

pub use diavolo_player::{
    ArgChange, ArgValue, ChoiceView, Direction, EmphasisName, EndReason, EventId, EventName,
    FaceCategory, FaceTag, Input, InputRefusal, InputView, ItemKey, Keyboard, ListType, MarkedText,
    ParamType, PlayId, RawDialogueData, RestartArgs, SavedDialogue, SelectableList, SelectionView,
    SentEvent, SpanKind, TextSpan, TotalRange, View, serde_json,
};

pub mod prelude {
    pub use crate::{
        ArgChange, ArgValue, ChoiceTimeout, DialogueArgsChanged, DialogueChoiceTimedOut,
        DialogueCommand, DialogueEnded, DialogueError, DialogueEvent, DialogueSaved,
        DialogueStarted, DialogueView, DialogueViewChanged, DiavoloPlugin, DiavoloSettings,
        DiavoloSystems, Direction, EndReason, EventId, Input, ItemKey, ListType, PlayId,
        RawDialogueData, RestartArgs, SavedDialogue, SelectableList, View,
    };
    #[cfg(feature = "asset")]
    pub use crate::{AssetDialogueData, DialogueAsset};
    #[cfg(feature = "input")]
    pub use crate::{DialogueBindings, DiavoloInputPlugin};
}

/// The plugin that adds diavolo to a Bevy app.
#[derive(Debug, Clone, Default)]
pub struct DiavoloPlugin {
    /// The plugin's initial settings, inserted as the `DiavoloSettings` resource.
    pub settings: DiavoloSettings,
}

impl Plugin for DiavoloPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.settings.clone())
            .init_resource::<DialogueView>()
            .insert_non_send(DiavoloPlayer::new())
            .add_message::<DialogueCommand>()
            .add_message::<DialogueStarted>()
            .add_message::<DialogueChoiceTimedOut>()
            .add_message::<DialogueArgsChanged>()
            .add_message::<DialogueEvent>()
            .add_message::<DialogueViewChanged>()
            .add_message::<DialogueSaved>()
            .add_message::<DialogueEnded>()
            .add_message::<DialogueError>()
            .configure_sets(Update, DiavoloSystems::Update)
            .add_systems(Update, update.in_set(DiavoloSystems::Update));
        #[cfg(feature = "asset")]
        register_asset(app);
    }

    fn finish(&self, app: &mut App) {
        // When `AssetPlugin` was added after this plugin, register here, where every plugin has
        // been built. Only `App::run` (or `App::finish`) calls `finish`, though, so adding
        // `AssetPlugin` first is the safe way.
        #[cfg(feature = "asset")]
        register_asset(app);
        #[cfg(not(feature = "asset"))]
        let _ = app;
    }
}

/// Registers [`DialogueAsset`] and its loader, if there is an `AssetPlugin` and they are not
/// registered yet.
#[cfg(feature = "asset")]
fn register_asset(app: &mut App) {
    let world = app.world();
    if world.contains_resource::<AssetServer>()
        && !world.contains_resource::<Assets<DialogueAsset>>()
    {
        app.init_asset::<DialogueAsset>()
            .init_asset_loader::<DialogueLoader>();
    }
}

/// Settings of the whole plugin.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct DiavoloSettings {
    /// While `false`, the plugin's systems do nothing. The dialogue's time stops, and the
    /// [`DialogueCommand`]s sent meanwhile are discarded unprocessed, as are those that were
    /// waiting for an asset to load.
    pub enabled: bool,
    /// What happens when a choice times out. By default the dialogue goes on at once with the
    /// default item ([`ChoiceTimeout::AutoAdvance`]). A change while running applies from the next
    /// frame.
    pub choice_timeout: ChoiceTimeout,
}

/// What happens when a choice times out. Either way [`DialogueChoiceTimedOut`] is sent, and the
/// default item (or the first one, without a default) becomes the dialogue's `prev.selected`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ChoiceTimeout {
    /// The plugin sends [`Input::Advance`] and goes on within the frame of the timeout. The expired
    /// choice never appears in [`DialogueView`].
    #[default]
    AutoAdvance,
    /// Stops with the choice still shown and its default item selected, and waits for
    /// [`Input::Advance`]. There is no list of items meanwhile, so no other item can be selected.
    WaitForInput,
}

impl Default for DiavoloSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            choice_timeout: ChoiceTimeout::default(),
        }
    }
}

/// The sets of the systems the plugin adds.
///
/// Put systems that send [`DialogueCommand`]s in `.before(DiavoloSystems::Update)`, and systems
/// that read the output messages or draw the [`DialogueView`] in `.after(DiavoloSystems::Update)`,
/// to have everything take effect within the same frame.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiavoloSystems {
    /// Turns button presses into [`DialogueCommand`]s (`DiavoloInputPlugin`). Runs before `Update`.
    Input,
    /// Processes the commands, advances the dialogue and sends the outputs.
    Update,
}

/// A command to the dialogue. Commands are processed in the order they were sent.
#[derive(Message, Debug, Clone)]
pub enum DialogueCommand {
    /// Plays a dialogue. The one being played ends with [`EndReason::Replaced`].
    Play(RawDialogueData),
    /// Plays the dialogue of an asset. Otherwise the same as [`DialogueCommand::Play`].
    ///
    /// Waits for the asset if it is not loaded yet. To keep the order, commands sent later wait too
    /// (the time of the dialogue being played goes on). If loading fails, or the asset does not
    /// exist, [`DialogueError`] is sent and the next command is processed.
    #[cfg(feature = "asset")]
    PlayAsset(AssetDialogueData),
    /// Gives the dialogue being played as data to save, with [`DialogueSaved`]. It goes on
    /// unchanged. If none is being played, [`DialogueError`] is sent.
    ///
    /// It is processed also while the virtual time is paused, such as in a menu of the game.
    Save,
    /// Goes on with a dialogue from where it was saved. The one being played ends with
    /// [`EndReason::Replaced`]. If it cannot go on, such as when it has changed too much since,
    /// [`DialogueError`] is sent, and the one being played goes on.
    ///
    /// The args are those saved; to give it others, send [`DialogueCommand::SetArgs`] after it. The
    /// events that were not completed yet are sent again as [`DialogueEvent`]s.
    Resume {
        /// The same as [`DialogueCommand::Play`] would be given. Its args are only for the params
        /// that the dialogue has got since it was saved, and for [`DialogueCommand::Restart`].
        data: RawDialogueData,
        saved: SavedDialogue,
    },
    /// Goes on with the dialogue of an asset from where it was saved. Otherwise the same as
    /// [`DialogueCommand::Resume`]. Waits for the asset as [`DialogueCommand::PlayAsset`] does.
    #[cfg(feature = "asset")]
    ResumeAsset {
        data: AssetDialogueData,
        saved: SavedDialogue,
    },
    /// Starts the dialogue being played over from the beginning.
    Restart(RestartArgs),
    /// Discards the dialogue being played.
    Stop,
    /// Passes args the game has changed to the dialogue (a JSON object string with some of the
    /// args).
    ///
    /// Changes made by this are not sent as [`DialogueArgsChanged`].
    SetArgs(String),
    /// Tells the dialogue that an event ([`DialogueEvent`]) is done. The dialogue goes on if it
    /// waits for the event (an `await` line).
    ///
    /// Nothing happens if the event is not one to complete any more, such as when the dialogue has
    /// ended. If the result does not fit the event, [`DialogueError`] is sent, and the event stays
    /// to be completed.
    ///
    /// It comes from the game rather than the user, so it is processed also while the virtual time
    /// is paused.
    CompleteEvent {
        id: EventId,
        /// The event's result, of the type it declares; `None` for an event that declares none.
        result: Option<serde_json::Value>,
    },
    /// An input of the user. The plugin sends [`Input::Tick`] every frame, so there is usually no
    /// need to.
    ///
    /// Discarded if it is processed while the virtual time ([`Time<Virtual>`]) is paused.
    Input(Input),
}

impl From<Input> for DialogueCommand {
    fn from(input: Input) -> Self {
        Self::Input(input)
    }
}

/// A dialogue started playing, or goes on from where it was saved. The first message of each
/// dialogue.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogueStarted {
    pub id: PlayId,
}

/// A choice timed out, and its default item (or the first one, without a default) was selected. The
/// dialogue sees it as `prev.selected`. Use it for a "time's up" effect or sound.
///
/// Sent once for each choice that times out, whatever [`ChoiceTimeout`] is set to. With
/// `AutoAdvance` the dialogue has already gone on and the expired choice does not appear in
/// [`DialogueView`], so this message is where to get the selected item's text.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct DialogueChoiceTimedOut {
    pub id: PlayId,
    /// The key of the selected item.
    pub key: ItemKey,
    /// The text of the selected item, as the choice showed it.
    pub text: String,
}

/// The dialogue sent an event, with an `emit` or an `await` line, for the game to do something.
///
/// Complete each with [`DialogueCommand::CompleteEvent`] once it is done, awaited or not: the
/// dialogue may look at whether an emitted one is completed.
///
/// Args changed before the event are sent as [`DialogueArgsChanged`] first. But a system reads
/// each kind of message apart, so it sees all changes of a frame before or after its events.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct DialogueEvent {
    /// The dialogue that sent it.
    pub id: PlayId,
    /// The event, with its own id, by which it is completed.
    pub event: SentEvent,
}

/// The dialogue changed `mut` args. The changes made by one command or in one frame come together,
/// unless the dialogue sent a [`DialogueEvent`] between them.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct DialogueArgsChanged {
    pub id: PlayId,
    pub changes: Vec<ArgChange>,
}

/// The dialogue as it was when [`DialogueCommand::Save`] was processed, for the game to put in its
/// own save file, written with `serde`. [`DialogueCommand::Resume`] goes on from it.
///
/// Which dialogue it was is not in it, so save that too.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct DialogueSaved {
    pub id: PlayId,
    pub saved: SavedDialogue,
}

/// What [`DialogueView`] shows has changed. Use it as the cue to redraw.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogueViewChanged {
    pub id: PlayId,
}

/// A dialogue ended. The last message of each dialogue, sent exactly once for each.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct DialogueEnded {
    pub id: PlayId,
    pub reason: EndReason,
}

/// A [`DialogueCommand`] failed. The failed command changed nothing.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct DialogueError {
    pub message: String,
}

/// The state of the current dialogue, for drawing it.
///
/// Updated by the plugin's system. When it changes, [`DialogueViewChanged`] is sent too.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct DialogueView {
    /// The id of the dialogue being played. It becomes `None` when the dialogue ends, but
    /// [`DialogueView::view`] keeps what was last shown (such as the exit code) until
    /// [`DialogueCommand::Stop`].
    pub id: Option<PlayId>,
    /// What is shown. `None` or [`View::None`] until the update of the first frame.
    pub view: Option<View>,
    /// The choices that stay under [`DialogueView::view`], the lowest first, such as the menus over
    /// which what is shown was opened. Each has the item it was opened by selected.
    pub layers: Vec<ChoiceView>,
    /// Whether [`Input::Cancel`] goes back to the last of [`DialogueView::layers`] now, such as to
    /// show a "back" button.
    pub can_cancel: bool,
    /// The list of the choice or confirm being shown, and the cursor's position.
    pub selectable_list: Option<SelectableList>,
    /// Whether the virtual time ([`Time<Virtual>`]) is paused. Meanwhile the dialogue's time stops
    /// too, and [`DialogueCommand::Input`]s are discarded unprocessed.
    pub paused: bool,
}

impl DialogueView {
    /// Whether a dialogue is being played (has not ended).
    pub fn is_playing(&self) -> bool {
        self.id.is_some()
    }

    /// The input that an "accept" action (an accept key, or a click on the message box) should send
    /// for what is shown now.
    ///
    /// While a message is typing, showing all of it ([`Input::Skip`]); with a choice or confirm,
    /// deciding on the item at the cursor ([`Input::Confirm`]); otherwise going on
    /// ([`Input::Advance`]). `None` when there is no dialogue, it has ended, it waits for the
    /// game to complete an event or for time to pass, or it asks for a text ([`DialogueView::takes_text`]), which only
    /// the game's text field has. In a selection it selects or unselects the item at the cursor ([`Input::Confirm`]); committing the selection
    /// is a separate [`Input::Commit`].
    pub fn accept_input(&self) -> Option<Input> {
        if self.selectable_list.is_some() {
            return Some(Input::Confirm);
        }
        let view = self.view.as_ref()?;
        if matches!(
            view,
            View::None | View::Terminated(_) | View::Await { .. } | View::Wait
        ) {
            return None;
        }
        if self.takes_text() {
            return None;
        }
        // Choices, confirms, inputs and selections also type their message, until their items can be
        // selected or the text submitted.
        Some(if view.is_typing() {
            Input::Skip
        } else {
            Input::Advance
        })
    }

    /// Whether the dialogue asks for a text now ([`View::Input`]), to be sent with
    /// [`Input::Submit`]: the game shows a text field, which has the keyboard meanwhile.
    pub fn takes_text(&self) -> bool {
        self.view.as_ref().is_some_and(View::has_available_input)
    }

    /// Whether the items of a selection can be changed now. Only then do [`Input::Increase`],
    /// [`Input::Decrease`] and [`Input::Commit`] mean anything.
    pub fn is_selecting(&self) -> bool {
        matches!(
            self.selectable_list.as_ref().map(|list| &list.r#type),
            Some(ListType::Selection(_))
        )
    }
}

/// The [`Player`] and the [`Session`] that receives its output. A non-send resource, since `Player`
/// is `!Send`.
struct DiavoloPlayer {
    player: Player,
    session: Session,
    /// The id of the dialogue that has not ended.
    current: Option<PlayId>,
    /// Commands not processed yet. They pile up while an asset is loading.
    queue: VecDeque<DialogueCommand>,
}

impl DiavoloPlayer {
    fn new() -> Self {
        let (player, session) = Player::new();
        Self {
            player,
            session,
            current: None,
            queue: VecDeque::new(),
        }
    }

    /// The text of the item `key` in the choice shown now. The key itself if it is not found.
    fn choice_text(&self, key: &ItemKey) -> String {
        let text = match self.player.view() {
            Some(View::Choice(choice)) => choice.item(key).map(|item| item.text().to_owned()),
            _ => None,
        };
        // The player stops at an expired choice, so normally it is always found.
        text.unwrap_or_else(|| key.to_string())
    }

    /// Whether it has stopped at an expired choice and waits for [`Input::Advance`].
    fn waits_on_expired_choice(&self) -> bool {
        matches!(self.player.view(), Some(View::Choice(choice)) if choice.is_expired())
    }

    /// Processes `command`. If it has to wait for an asset to load, returns `None` and puts
    /// `command` back at the front of the queue.
    fn handle(
        &mut self,
        command: DialogueCommand,
        outputs: &mut Outputs,
        #[cfg(feature = "asset")] assets: &asset::DialogueAssets,
    ) -> Option<Result<(), String>> {
        let result = match command {
            DialogueCommand::Play(data) => self.player.play(data).map(drop),
            #[cfg(feature = "asset")]
            DialogueCommand::PlayAsset(data) => match assets.resolve(&data) {
                asset::Resolved::Ready(raw) => self.player.play(raw).map(drop),
                asset::Resolved::Pending => {
                    self.queue.push_front(DialogueCommand::PlayAsset(data));
                    return None;
                }
                asset::Resolved::Failed(message) => return Some(Err(message)),
            },
            DialogueCommand::Save => self.player.save().map(|saved| {
                if let Some(id) = self.current {
                    outputs.saved.write(DialogueSaved { id, saved });
                }
            }),
            DialogueCommand::Resume { data, saved } => self.player.resume(data, &saved).map(drop),
            #[cfg(feature = "asset")]
            DialogueCommand::ResumeAsset { data, saved } => match assets.resolve(&data) {
                asset::Resolved::Ready(raw) => self.player.resume(raw, &saved).map(drop),
                asset::Resolved::Pending => {
                    let command = DialogueCommand::ResumeAsset { data, saved };
                    self.queue.push_front(command);
                    return None;
                }
                asset::Resolved::Failed(message) => return Some(Err(message)),
            },
            DialogueCommand::Restart(args) => self.player.restart(args).map(drop),
            DialogueCommand::Stop => {
                self.player.stop();
                Ok(())
            }
            DialogueCommand::SetArgs(args) => self.player.set_args(&args),
            DialogueCommand::CompleteEvent { id, result } => {
                self.player.complete_event(id, result).map(drop)
            }
            DialogueCommand::Input(input) => {
                self.player.dispatch(input);
                Ok(())
            }
        };
        Some(result.map_err(|error| error.to_string()))
    }
}

/// The messages the plugin sends.
#[derive(SystemParam)]
struct Outputs<'w> {
    started: MessageWriter<'w, DialogueStarted>,
    timed_out: MessageWriter<'w, DialogueChoiceTimedOut>,
    args_changed: MessageWriter<'w, DialogueArgsChanged>,
    events: MessageWriter<'w, DialogueEvent>,
    view_changed: MessageWriter<'w, DialogueViewChanged>,
    saved: MessageWriter<'w, DialogueSaved>,
    ended: MessageWriter<'w, DialogueEnded>,
    errors: MessageWriter<'w, DialogueError>,
}

impl Outputs<'_> {
    /// Sends the events waiting in `session` as Bevy messages. Returns whether there were any.
    fn forward(&mut self, state: &mut DiavoloPlayer) -> bool {
        let mut received = false;
        while let Some(event) = state.session.try_recv() {
            received = true;
            match event {
                PlayerEvent::Started { id } => {
                    state.current = Some(id);
                    self.started.write(DialogueStarted { id });
                }
                PlayerEvent::ChoiceTimedOut { key } => {
                    // The player has stopped at the expired choice, so the view still has the
                    // item's text.
                    if let Some(id) = state.current {
                        let text = state.choice_text(&key);
                        self.timed_out
                            .write(DialogueChoiceTimedOut { id, key, text });
                    }
                }
                PlayerEvent::ArgsChanged(changes) => {
                    if let Some(id) = state.current {
                        self.args_changed.write(DialogueArgsChanged { id, changes });
                    }
                }
                PlayerEvent::Event(event) => {
                    if let Some(id) = state.current {
                        self.events.write(DialogueEvent { id, event });
                    }
                }
                PlayerEvent::ViewChanged => {
                    if let Some(id) = state.current {
                        self.view_changed.write(DialogueViewChanged { id });
                    }
                }
                PlayerEvent::Ended { id, reason } => {
                    if state.current == Some(id) {
                        state.current = None;
                    }
                    self.ended.write(DialogueEnded { id, reason });
                }
            }
        }
        received
    }

    /// Does [`Outputs::forward`], then advances past an expired choice if `auto_advance`. The
    /// dialogue may run into another timeout there (such as a choice with a time limit of 0
    /// seconds), so this repeats until it settles. Returns whether there were any events.
    fn settle(&mut self, state: &mut DiavoloPlayer, auto_advance: bool) -> bool {
        let mut received = self.forward(state);
        while auto_advance && state.waits_on_expired_choice() {
            state.player.dispatch(Input::Advance);
            // Do not loop forever when it could not advance (nothing changed).
            if !self.forward(state) {
                break;
            }
            received = true;
        }
        received
    }
}

fn update(
    settings: Res<DiavoloSettings>,
    // `Time` in `Update` is the virtual time. Taken directly, to also know whether it is paused.
    time: Res<Time<Virtual>>,
    mut commands: MessageReader<DialogueCommand>,
    mut state: NonSendMut<DiavoloPlayer>,
    mut view: ResMut<DialogueView>,
    mut outputs: Outputs,
    #[cfg(feature = "asset")] assets: asset::DialogueAssets,
) {
    let state = &mut *state;
    if !settings.enabled {
        commands.clear();
        state.queue.clear();
        return;
    }
    state.queue.extend(commands.read().cloned());
    // While the game pauses the virtual time, the dialogue's time and inputs stop too.
    let paused = time.is_paused();
    // Nor are expired choices advanced automatically while paused.
    let auto_advance = settings.choice_timeout == ChoiceTimeout::AutoAdvance && !paused;

    // Forward the events after each command, to keep their order (such as Ended, then Started)
    // across commands.
    let mut received = false;
    while let Some(command) = state.queue.pop_front() {
        if paused && matches!(command, DialogueCommand::Input(_)) {
            continue;
        }
        #[cfg(feature = "asset")]
        let result = state.handle(command, &mut outputs, &assets);
        #[cfg(not(feature = "asset"))]
        let result = state.handle(command, &mut outputs);
        let Some(result) = result else {
            break;
        };
        if let Err(message) = result {
            outputs.errors.write(DialogueError { message });
        }
        received |= outputs.settle(state, auto_advance);
    }

    if !paused {
        state.player.dispatch(Input::Tick(time.delta()));
        received |= outputs.settle(state, auto_advance);
    }

    if received || view.paused != paused {
        // Do not write when nothing changed, so as not to trigger change detection on
        // `DialogueView`.
        let next = DialogueView {
            id: state.current,
            view: state.player.view().cloned(),
            layers: state.player.layers().to_vec(),
            can_cancel: state.player.can_cancel(),
            selectable_list: state.player.selectable_list().cloned(),
            paused,
        };
        view.set_if_neq(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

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
"#;

    const FRAME: Duration = Duration::from_millis(16);

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiavoloPlugin::default()))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        // The delta of the first frame is 0, so run it beforehand.
        app.update();
        app
    }

    fn send(app: &mut App, command: impl Into<DialogueCommand>) {
        app.world_mut().write_message(command.into());
    }

    fn drain<M: Message + Clone>(app: &mut App) -> Vec<M> {
        app.world_mut()
            .resource_mut::<Messages<M>>()
            .drain()
            .collect()
    }

    fn view(app: &App) -> &DialogueView {
        app.world().resource::<DialogueView>()
    }

    #[test]
    fn plugin_registers_settings() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            DiavoloPlugin {
                settings: DiavoloSettings {
                    enabled: false,
                    ..default()
                },
            },
        ));
        app.update();

        let settings = app.world().resource::<DiavoloSettings>();
        assert_eq!(
            *settings,
            DiavoloSettings {
                enabled: false,
                ..default()
            }
        );
    }

    #[test]
    fn choice_dialogue_plays_to_the_end() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();

        let [DialogueStarted { id }] = drain::<DialogueStarted>(&mut app)[..] else {
            panic!("exactly one dialogue must start");
        };
        // The Tick of the same frame shows the choice.
        assert_eq!(
            drain::<DialogueViewChanged>(&mut app),
            [DialogueViewChanged { id }]
        );
        assert_eq!(view(&app).id, Some(id));
        let list = view(&app).selectable_list.as_ref().expect("choice list");
        assert_eq!(list.texts(), ["A", "B"]);
        assert_eq!(list.selected(), Some(0));

        send(&mut app, Input::Select(1));
        app.update();

        let reason = EndReason::Finished { exit_code: 1 };
        assert_eq!(
            drain::<DialogueEnded>(&mut app),
            [DialogueEnded { id, reason }]
        );
        assert!(!view(&app).is_playing());
        assert_eq!(view(&app).view, Some(View::Terminated(1)));
    }

    #[test]
    fn args_changes_are_forwarded_with_the_dialogue_id() {
        let mut app = app();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        send(&mut app, DialogueCommand::Play(data));
        app.update();
        let id = view(&app).id.expect("dialogue must be playing");

        send(&mut app, Input::Skip);
        app.update();
        send(&mut app, Input::Confirm);
        app.update();

        let changed = drain::<DialogueArgsChanged>(&mut app);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].id, id);
        assert_eq!(changed[0].changes.len(), 1);
    }

    #[test]
    fn replacing_keeps_event_order() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();

        let started = drain::<DialogueStarted>(&mut app);
        let ended = drain::<DialogueEnded>(&mut app);
        assert_eq!(started.len(), 2);
        assert_eq!(
            ended,
            [DialogueEnded {
                id: started[0].id,
                reason: EndReason::Replaced
            }]
        );
        assert_eq!(view(&app).id, Some(started[1].id));
    }

    #[test]
    fn stop_clears_the_view() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();
        send(&mut app, DialogueCommand::Stop);
        app.update();

        assert_eq!(*view(&app), DialogueView::default());
        let [DialogueEnded { ref reason, .. }] = drain::<DialogueEnded>(&mut app)[..] else {
            panic!("the dialogue must end once");
        };
        assert_eq!(*reason, EndReason::Stopped);
    }

    #[test]
    fn invalid_dialogue_reports_an_error() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new("nodes: [")),
        );
        app.update();

        assert_eq!(drain::<DialogueError>(&mut app).len(), 1);
        assert!(drain::<DialogueStarted>(&mut app).is_empty());
        assert_eq!(*view(&app), DialogueView::default());
    }

    #[test]
    fn pausing_virtual_time_pauses_the_dialogue() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        app.update();
        assert!(view(&app).paused);

        // Inputs while paused are discarded.
        send(&mut app, Input::Select(1));
        app.update();
        assert!(drain::<DialogueEnded>(&mut app).is_empty());
        assert!(view(&app).selectable_list.is_some());

        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        app.update();
        assert!(!view(&app).paused);
        send(&mut app, Input::Select(1));
        app.update();
        let ended: Vec<_> = drain::<DialogueEnded>(&mut app)
            .into_iter()
            .map(|e| e.reason)
            .collect();
        assert_eq!(ended, [EndReason::Finished { exit_code: 1 }]);
    }

    const SHORT_TIMED_CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
    options:
      timeout: 0.1
"#;

    #[test]
    fn pausing_virtual_time_stops_choice_timeouts() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(SHORT_TIMED_CHOICE)),
        );
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        // Time does not advance while paused, so the choice does not time out.
        for _ in 0..20 {
            app.update();
        }
        assert!(drain::<DialogueChoiceTimedOut>(&mut app).is_empty());
        assert!(view(&app).is_playing());
    }

    #[test]
    fn disabled_plugin_discards_commands() {
        let mut app = app();
        app.insert_resource(DiavoloSettings {
            enabled: false,
            ..default()
        });
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();
        app.insert_resource(DiavoloSettings {
            enabled: true,
            ..default()
        });
        app.update();

        assert!(drain::<DialogueStarted>(&mut app).is_empty());
        assert!(!view(&app).is_playing());
    }

    const TIMED_CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
    options:
      default: b
      timeout: 0.05
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

    #[test]
    fn choice_timeout_is_forwarded_with_text_and_advanced() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(TIMED_CHOICE)),
        );
        let mut timed_out = Vec::new();
        let mut ended = Vec::new();
        for _ in 0..10 {
            app.update();
            // With AutoAdvance, the expired choice never appears in the view.
            assert!(!matches!(&view(&app).view, Some(View::Choice(c)) if c.is_expired()));
            timed_out.extend(drain::<DialogueChoiceTimedOut>(&mut app));
            ended.extend(drain::<DialogueEnded>(&mut app));
        }
        let [DialogueEnded { id, ref reason }] = ended[..] else {
            panic!("the dialogue must end exactly once");
        };
        assert_eq!(*reason, EndReason::Finished { exit_code: 1 });
        assert_eq!(
            timed_out,
            [DialogueChoiceTimedOut {
                id,
                key: "b".parse().unwrap(),
                text: "B".to_owned(),
            }]
        );
    }

    #[test]
    fn choice_timeout_can_wait_and_be_changed_while_waiting() {
        let mut app = app();
        app.world_mut()
            .resource_mut::<DiavoloSettings>()
            .choice_timeout = ChoiceTimeout::WaitForInput;
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(TIMED_CHOICE)),
        );
        for _ in 0..10 {
            app.update();
        }
        // Still expired, waiting for the user to go on.
        assert!(drain::<DialogueEnded>(&mut app).is_empty());
        assert!(matches!(&view(&app).view, Some(View::Choice(c)) if c.is_expired()));
        assert!(view(&app).selectable_list.is_none());

        // Back on AutoAdvance (the default), the next frame goes on with the default item (b).
        app.world_mut()
            .resource_mut::<DiavoloSettings>()
            .choice_timeout = ChoiceTimeout::AutoAdvance;
        app.update();
        let ended: Vec<_> = drain::<DialogueEnded>(&mut app)
            .into_iter()
            .map(|e| e.reason)
            .collect();
        assert_eq!(ended, [EndReason::Finished { exit_code: 1 }]);
    }

    #[test]
    fn waiting_choice_advances_on_advance_input() {
        let mut app = app();
        app.world_mut()
            .resource_mut::<DiavoloSettings>()
            .choice_timeout = ChoiceTimeout::WaitForInput;
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(TIMED_CHOICE)),
        );
        for _ in 0..10 {
            app.update();
        }
        assert!(matches!(view(&app).accept_input(), Some(Input::Advance)));
        send(&mut app, Input::Advance);
        app.update();
        let ended: Vec<_> = drain::<DialogueEnded>(&mut app)
            .into_iter()
            .map(|e| e.reason)
            .collect();
        assert_eq!(ended, [EndReason::Finished { exit_code: 1 }]);
    }

    const BACK_TO_BACK_TIMEOUTS: &str = r#"
nodes:
  main:
  - choice:
      a: First A
    options:
      timeout: 0.05
  - choice:
      c: Second C
      d: Second D
    options:
      default: d
      timeout: 0
  - if: prev.selected === 'd'
    exit: 3
"#;

    #[test]
    fn back_to_back_timeouts_are_advanced_in_one_frame() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(BACK_TO_BACK_TIMEOUTS)),
        );
        let mut frames = 0;
        let (timed_out, ended) = loop {
            app.update();
            frames += 1;
            let timed_out = drain::<DialogueChoiceTimedOut>(&mut app);
            if !timed_out.is_empty() {
                break (timed_out, drain::<DialogueEnded>(&mut app));
            }
            assert!(frames < 10, "the first choice must time out");
        };
        let texts: Vec<_> = timed_out.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["First A", "Second D"]);
        let reasons: Vec<_> = ended.iter().map(|e| e.reason.clone()).collect();
        assert_eq!(reasons, [EndReason::Finished { exit_code: 3 }]);
    }

    const BATTLE: &str = r#"
events:
  battle:
    params: { enemy: string }
    result: string
nodes:
  main:
  - await: battle
    args: { enemy: '"slime"' }
  - exit: 'prev.result === "win" ? 1 : 2'
"#;

    #[test]
    fn a_wait_has_nothing_to_accept_and_stops_while_paused() {
        let mut app = app();
        let data = RawDialogueData::new("nodes:\n  main:\n  - wait: 0.05\n  - message: Hi\n");
        send(&mut app, DialogueCommand::Play(data));
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        for _ in 0..10 {
            app.update();
        }
        assert!(view(&app).view.as_ref().unwrap().is_wait());
        assert!(view(&app).accept_input().is_none());

        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        for _ in 0..4 {
            app.update();
        }
        assert!(view(&app).view.as_ref().unwrap().is_message());
    }

    #[test]
    fn a_dialogue_is_saved_and_resumed_while_paused() {
        let mut app = app();
        send(&mut app, DialogueCommand::Save);
        app.update();
        assert_eq!(drain::<DialogueError>(&mut app).len(), 1);

        let data = RawDialogueData::new(BATTLE);
        send(&mut app, DialogueCommand::Play(data.clone()));
        app.update();
        let first = view(&app).id.unwrap();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        send(&mut app, DialogueCommand::Save);
        app.update();
        let [DialogueSaved { id, saved }] = &drain::<DialogueSaved>(&mut app)[..] else {
            panic!("it must be saved once");
        };
        assert_eq!(*id, first);
        assert!(view(&app).is_playing());

        // It is read back from the game's file, once the game has started again.
        let saved = serde_json::from_str(&serde_json::to_string(saved).unwrap()).unwrap();
        let mut app = self::app();
        send(&mut app, DialogueCommand::Resume { data, saved });
        app.update();
        let [DialogueStarted { id }] = drain::<DialogueStarted>(&mut app)[..] else {
            panic!("it must go on once");
        };
        assert!(view(&app).view.as_ref().unwrap().is_await());
        let [DialogueEvent { event, .. }] = &drain::<DialogueEvent>(&mut app)[..] else {
            panic!("the event must be sent again");
        };
        let result = Some("win".into());
        send(
            &mut app,
            DialogueCommand::CompleteEvent {
                id: event.id,
                result,
            },
        );
        app.update();
        let reason = EndReason::Finished { exit_code: 1 };
        assert_eq!(
            drain::<DialogueEnded>(&mut app),
            [DialogueEnded { id, reason }]
        );
    }

    #[test]
    fn a_save_that_does_not_fit_keeps_the_dialogue() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(BATTLE)),
        );
        send(&mut app, DialogueCommand::Save);
        app.update();
        let DialogueSaved { id, saved } = drain(&mut app).pop().expect("it must be saved");
        drain::<DialogueStarted>(&mut app);
        let data = RawDialogueData::new(CHOICE);
        send(&mut app, DialogueCommand::Resume { data, saved });
        app.update();
        assert_eq!(drain::<DialogueError>(&mut app).len(), 1);
        assert!(drain::<DialogueStarted>(&mut app).is_empty());
        assert_eq!(view(&app).id, Some(id));
    }

    #[test]
    fn event_is_sent_and_completed_while_paused() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(BATTLE)),
        );
        app.update();

        let [DialogueStarted { id }] = drain::<DialogueStarted>(&mut app)[..] else {
            panic!("exactly one dialogue must start");
        };
        let sent = drain::<DialogueEvent>(&mut app);
        let [DialogueEvent { id: of, event }] = &sent[..] else {
            panic!("{sent:?}");
        };
        assert_eq!(*of, id);
        assert_eq!(event.name, "battle");
        assert_eq!(event.arg("enemy"), Some(&ArgValue::from("slime")));
        assert!(view(&app).view.as_ref().unwrap().is_await());
        assert!(view(&app).accept_input().is_none());

        // A result that does not fit is an error, and the dialogue waits on.
        let complete = |result: Option<serde_json::Value>| DialogueCommand::CompleteEvent {
            id: event.id,
            result,
        };
        send(&mut app, complete(Some(1.into())));
        app.update();
        assert_eq!(drain::<DialogueError>(&mut app).len(), 1);
        assert!(view(&app).is_playing());

        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        send(&mut app, complete(Some("win".into())));
        app.update();
        let reason = EndReason::Finished { exit_code: 1 };
        assert_eq!(
            drain::<DialogueEnded>(&mut app),
            [DialogueEnded { id, reason }]
        );

        // Completing it late is no error.
        send(&mut app, complete(Some("win".into())));
        app.update();
        assert!(drain::<DialogueError>(&mut app).is_empty());
    }
}

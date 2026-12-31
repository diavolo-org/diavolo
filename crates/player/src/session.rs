use diavolo::dialogue::{EventName, ItemKey, ParamType};
use diavolo::{ArgChange, ArgValue};

use std::cell::Cell;
use std::sync::mpsc::{self, TryRecvError};

/// Identifies one played dialogue: each [`Player::play`](crate::Player::play),
/// [`Player::restart`](crate::Player::restart) and [`Player::resume`](crate::Player::resume)
/// returns a new one, which [`PlayerEvent::Started`] and [`PlayerEvent::Ended`] carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlayId(pub(crate) u64);

/// Identifies one event sent by a dialogue's `emit` or `await` line, for
/// [`Player::complete_event`](crate::Player::complete_event). No other event of the same player
/// has it, of another played dialogue included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventId {
    pub(crate) play: PlayId,
    pub(crate) event: diavolo::EventId,
}

/// An event a dialogue's `emit` or `await` line sent to the host, which completes it with
/// [`Player::complete_event`](crate::Player::complete_event) once it has done what was asked.
#[derive(Debug, Clone, PartialEq)]
pub struct SentEvent {
    pub id: EventId,
    pub name: EventName,
    /// The value each param of the event got, in the order it declares them.
    pub args: Vec<(String, ArgValue)>,
    /// Whether the dialogue waits until the event is completed (sent by an `await` line).
    pub awaited: bool,
    /// The type of the result the event is completed with, `None` for one without a result.
    pub result: Option<ParamType>,
}

impl SentEvent {
    pub(crate) fn new(play: PlayId, event: diavolo::SentEvent) -> Self {
        let diavolo::SentEvent {
            id,
            name,
            args,
            awaited,
            result,
        } = event;
        Self {
            id: EventId { play, event: id },
            name,
            args,
            awaited,
            result,
        }
    }

    /// The value of the param named `name`.
    pub fn arg(&self, name: &str) -> Option<&ArgValue> {
        self.args
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }
}

/// An event of the [`Player`](crate::Player), delivered through its [`Session`].
///
/// The events of each played dialogue come as `Started`, then any `ArgsChanged`, `Event`,
/// `ChoiceTimedOut` and `ViewChanged`, then `Ended`. Only one dialogue plays at a time, so these
/// runs never interleave: when a dialogue is replaced, its `Ended` comes right before the
/// next `Started`. The events between them therefore belong to the dialogue of the last
/// `Started`.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// A dialogue started playing, or goes on from where it was saved. This is the first event of
    /// every played dialogue.
    Started { id: PlayId },
    /// A choice's timeout expired, picking `key`: its default, or its first item without a
    /// default. The dialogue sees it as `prev.selected`.
    ///
    /// Sent once per expired choice. The player does not move on by itself: the expired
    /// choice stays the current [`Player::view`] (offering no list, so nothing else can be
    /// picked) until [`Input::Advance`], so the host can read the picked item's text from it,
    /// then advance right away or wait for the user. Comes after the `ArgsChanged` of the
    /// lines before the choice.
    ///
    /// [`Player::view`]: crate::Player::view
    /// [`Input::Advance`]: crate::Input::Advance
    ChoiceTimedOut { key: ItemKey },
    /// The dialogue changed `mut` args.
    ///
    /// One event carries every change made while the player loaded the dialogue or handled
    /// one input, so the receiver sees them as a single transition; only an [`Event`] splits
    /// them, into those made before and after it. It is never empty, holds at most one change
    /// per key, and lists the keys in the order they were first changed.
    ///
    /// [`Event`]: PlayerEvent::Event
    ArgsChanged(Vec<ArgChange>),
    /// The dialogue sent an event, with an `emit` or an `await` line.
    ///
    /// Complete each with [`Player::complete_event`] once what it asks is done, awaited or not:
    /// the dialogue may look at whether an emitted one is completed. Comes after the
    /// `ArgsChanged` of the lines before it. [`Player::resume`] sends those again that were not
    /// completed when the dialogue was saved.
    ///
    /// [`Player::resume`]: crate::Player::resume
    /// [`Player::complete_event`]: crate::Player::complete_event
    Event(SentEvent),
    /// What the host renders changed: [`Player::view`] or the selection of
    /// [`Player::selectable_list`]. Read them again to redraw.
    ///
    /// Sent at most once per input, after `ArgsChanged` and `Event`. A newly played dialogue has no view
    /// until its first [`Input::Tick`], which reports it. While a message is being typed,
    /// every tick that reveals more characters reports a change.
    ///
    /// [`Player::view`]: crate::Player::view
    /// [`Player::selectable_list`]: crate::Player::selectable_list
    /// [`Input::Tick`]: crate::Input::Tick
    ViewChanged,
    /// The dialogue ended, for the given reason. This is the last event of every played
    /// dialogue, and each gets exactly one.
    Ended { id: PlayId, reason: EndReason },
}

/// Why a played dialogue ended, as reported by [`PlayerEvent::Ended`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndReason {
    /// The dialogue finished, by `exit:` or by reaching its end.
    Finished { exit_code: u8 },
    /// The dialogue failed to run on from an input, e.g. its JavaScript threw. It cannot go
    /// on; its last view stays as it was.
    Failed(diavolo::RunError),
    /// [`Player::stop`](crate::Player::stop) was called.
    Stopped,
    /// Another dialogue was started with [`Player::play`](crate::Player::play) or gone on with by
    /// [`Player::resume`](crate::Player::resume).
    Replaced,
    /// The dialogue was restarted with [`Player::restart`](crate::Player::restart). The
    /// restarted one follows as a new dialogue, with a new id.
    Restarted,
    /// The [`Player`](crate::Player) was dropped.
    Dropped,
}

/// The event stream of a [`Player`](crate::Player), covering every dialogue it plays.
///
/// There is exactly one per player, given by [`Player::new`](crate::Player::new), so keep it
/// for as long as the player lives. Events are only sent while a player method runs, so
/// calling [`Session::try_recv`] until it returns `None` after those calls (e.g. once a frame)
/// receives every event; there is nothing to wait for. The stream ends
/// ([`Session::is_finished`]) once the player has been dropped and every event has been
/// received.
///
/// `Session` is `Send`, so it can be moved to another thread, but not `Sync`.
pub struct Session {
    rx: mpsc::Receiver<PlayerEvent>,
    /// An event taken from `rx` by [`Session::is_finished`], to be returned next.
    peeked: Cell<Option<PlayerEvent>>,
}

pub(crate) type EventSender = mpsc::Sender<PlayerEvent>;

impl Session {
    pub(crate) fn new() -> (EventSender, Self) {
        // Unbounded so that a slow consumer never blocks the player. Events are few.
        let (tx, rx) = mpsc::channel();
        let session = Self {
            rx,
            peeked: Cell::new(None),
        };
        (tx, session)
    }

    /// Returns the next event if one is available, without waiting.
    pub fn try_recv(&self) -> Option<PlayerEvent> {
        self.peeked.take().or_else(|| self.rx.try_recv().ok())
    }

    /// Whether the player has been dropped and every event has been received.
    pub fn is_finished(&self) -> bool {
        if let Some(event) = self.peeked.take() {
            self.peeked.set(Some(event));
            return false;
        }
        match self.rx.try_recv() {
            Ok(event) => {
                self.peeked.set(Some(event));
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => true,
        }
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

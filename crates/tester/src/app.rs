mod marked;
mod tui;
mod widget_impl;

use super::log_collector::{LOG_COLLECTOR, LogCollector};

use color_eyre::eyre::Result;
use crossterm::event::KeyCode;
use diavolo_player::{
    Direction, EndReason, Input, ParamType, Player, PlayerEvent, RestartArgs, SentEvent, Session,
    View, serde_json,
};
use ratatui::Frame;
use ratatui::widgets::ListState;
use std::time::{Duration, Instant};

pub struct App {
    player: Player,
    session: Session,
    log_collector: LogCollector,
    prev_log_count: usize,
    log_auto_scroll: bool,
    log_scroll_offset: usize,
    /// ratatui-side list state, synced from the player's selection on every render
    /// so that the scroll offset is kept between frames.
    list_state: ListState,
    /// When the last frame was rendered, to tick the player by the time between frames.
    last_render: Option<Instant>,
    /// While paused, the player gets no ticks (its time stops) and no inputs.
    paused: bool,
    /// The event the dialogue waits for, which the user completes for the game.
    awaited: Option<AwaitedEvent>,
    /// The answer typed so far, while the dialogue asks for a text.
    answer: Option<String>,
    should_quit: bool,
}

/// An event the dialogue waits for, and the result typed so far.
struct AwaitedEvent {
    event: SentEvent,
    result: String,
}

impl AwaitedEvent {
    /// The result typed, as the event is completed with it: the text itself for a `string`,
    /// and JSON for any other type.
    fn result(&self) -> Result<Option<serde_json::Value>, serde_json::Error> {
        match &self.event.result {
            None => Ok(None),
            Some(ParamType::String) => Ok(Some(self.result.clone().into())),
            Some(_) => serde_json::from_str(&self.result).map(Some),
        }
    }
}

/// `event` as in a call: `start_battle(enemy: slime)`.
fn display_event(event: &SentEvent) -> String {
    let args: Vec<String> = event
        .args
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    format!("{}({})", event.name, args.join(", "))
}

impl App {
    /// Creates an app driving the given player, whose dialogue has been started with
    /// [`Player::play`]. `session` is the player's session from [`Player::new`].
    pub fn new(player: Player, session: Session) -> Self {
        Self {
            player,
            session,

            log_collector: LOG_COLLECTOR.clone(),
            prev_log_count: 0,
            log_scroll_offset: 0,
            log_auto_scroll: true,

            list_state: ListState::default(),
            last_render: None,
            paused: false,
            awaited: None,
            answer: None,

            should_quit: false,
        }
    }

    fn handle_session_events(&mut self) {
        while let Some(event) = self.session.try_recv() {
            match event {
                PlayerEvent::Started { id } => {
                    tracing::info!("Dialogue {id:?} started");
                    self.answer = None;
                }
                PlayerEvent::ChoiceTimedOut { key } => {
                    tracing::info!("Choice timed out, selected '{key}'")
                }
                PlayerEvent::ArgsChanged(changes) => {
                    for change in changes {
                        tracing::info!(
                            "Arg '{}' changed: {} -> {}",
                            change.key,
                            change.old,
                            change.new
                        );
                    }
                }
                PlayerEvent::Event(event) => {
                    let line = if event.awaited { "await" } else { "emit" };
                    tracing::info!("Event ({line}): {}", display_event(&event));
                    if event.awaited {
                        self.awaited = Some(AwaitedEvent {
                            event,
                            result: String::new(),
                        });
                    }
                }
                // The TUI redraws every frame anyway (the log panel changes on its own), and
                // logging this would flood the log while a message is being typed.
                PlayerEvent::ViewChanged => {}
                PlayerEvent::Ended {
                    id,
                    reason: EndReason::Finished { exit_code },
                } => tracing::info!("Dialogue {id:?} finished with exit code {exit_code}"),
                PlayerEvent::Ended { id, reason } => {
                    tracing::info!("Dialogue {id:?} ended: {reason:?}");
                    self.awaited = None;
                }
            }
        }
    }

    /// Starts an answer when the dialogue asks for a text, and drops it once it does not.
    fn update_answer(&mut self) {
        let input = self
            .player
            .view()
            .and_then(View::as_input)
            .filter(|input| input.is_available());
        match input {
            None => self.answer = None,
            Some(input) if self.answer.is_none() => {
                self.answer = Some(input.initial().to_owned());
            }
            Some(_) => {}
        }
    }

    /// Submits the answer typed. One that is refused can be corrected.
    fn submit_answer(&mut self) {
        let Some(answer) = self.answer.take() else {
            return;
        };
        self.player.dispatch(Input::Submit(answer.clone()));
        // Without a refusal it was taken, and an input shown now is another question.
        let refusal = self
            .player
            .view()
            .and_then(View::as_input)
            .and_then(|input| input.refusal());
        if refusal.is_some() {
            self.answer = Some(answer);
        }
    }

    /// Puts the suggestion after (or before) the one that is the answer now in its place.
    fn pick_suggestion(&mut self, direction: Direction) {
        let input = self.player.view().and_then(View::as_input);
        let (Some(input), Some(answer)) = (input, &mut self.answer) else {
            return;
        };
        let suggestions = input.suggestions();
        let current = suggestions.iter().position(|s| s == answer);
        let next = match (direction, current) {
            (Direction::Next, None) => 0,
            (Direction::Next, Some(index)) => index + 1,
            (Direction::Previous, None) => suggestions.len().wrapping_sub(1),
            (Direction::Previous, Some(index)) => index.wrapping_sub(1),
        };
        if let Some(suggestion) = suggestions.get(next) {
            answer.clone_from(suggestion);
        }
    }

    /// Handles a key while an answer is typed: every character goes into it. Returns whether the
    /// key was taken.
    fn type_answer(&mut self, code: KeyCode) -> bool {
        let Some(answer) = &mut self.answer else {
            return false;
        };
        match code {
            KeyCode::Char(c) => answer.push(c),
            KeyCode::Backspace => {
                answer.pop();
            }
            KeyCode::Enter => self.submit_answer(),
            KeyCode::Up => self.pick_suggestion(Direction::Previous),
            KeyCode::Down => self.pick_suggestion(Direction::Next),
            _ => return false,
        }
        true
    }

    fn update_log_scroll(&mut self) {
        let log_count = self.log_collector.len();
        if log_count > 0 {
            self.log_scroll_offset = log_count - 1;
        }
    }

    fn ui(&mut self, f: &mut Frame) {
        f.render_widget(self, f.area());
    }

    /// Completes the awaited event with the result typed. What is wrong with it is logged, and
    /// it can be corrected.
    fn complete_awaited(&mut self) {
        let Some(awaited) = &self.awaited else {
            return;
        };
        let completed = awaited
            .result()
            .map_err(|e| format!("the result is not valid JSON: {e}"))
            .and_then(|result| {
                self.player
                    .complete_event(awaited.event.id, result)
                    .map_err(|e| e.to_string())
            });
        match completed {
            // The next event awaited, if any, comes from the session.
            Ok(_) => self.awaited = None,
            Err(error) => tracing::warn!("{error}"),
        }
    }

    /// Handles a key while the result of an awaited event is typed: every character goes into
    /// it. Returns whether the key was taken.
    fn type_result(&mut self, code: KeyCode) -> bool {
        let Some(awaited) = self.awaited.as_mut().filter(|a| a.event.result.is_some()) else {
            return false;
        };
        match code {
            KeyCode::Char(c) => awaited.result.push(c),
            KeyCode::Backspace => {
                awaited.result.pop();
            }
            KeyCode::Enter => self.complete_awaited(),
            _ => return false,
        }
        true
    }

    fn handle_event(&mut self, event: tui::Event) -> Option<AppEvent> {
        let has_selectable = self.player.selectable_list().is_some();
        let input = match event {
            tui::Event::Render => {
                let now = Instant::now();
                let delta = self.last_render.map_or(Duration::ZERO, |last| now - last);
                self.last_render = Some(now);
                if self.paused {
                    return None;
                }
                Input::Tick(delta)
            }
            tui::Event::Key(key_event)
                if !self.paused
                    && (self.type_result(key_event.code) || self.type_answer(key_event.code)) =>
            {
                return None;
            }
            tui::Event::Key(key_event) => match key_event.code {
                KeyCode::Char('q') | KeyCode::Esc => return Some(AppEvent::Quit),
                KeyCode::Char('r') => return Some(AppEvent::Restart),
                KeyCode::Char('f') => Input::ToggleFastForward,
                KeyCode::Char('p') => {
                    self.paused = !self.paused;
                    return None;
                }
                _ if self.paused => return None,
                KeyCode::Enter if self.awaited.is_some() => {
                    self.complete_awaited();
                    return None;
                }
                KeyCode::Tab => Input::Skip,
                KeyCode::Backspace => Input::Cancel,
                KeyCode::Enter if has_selectable => Input::Confirm,
                KeyCode::Enter => Input::Advance,
                KeyCode::Up if has_selectable => Input::MoveCursor(Direction::Previous),
                KeyCode::Down if has_selectable => Input::MoveCursor(Direction::Next),
                _ => return None,
            },
            _ => return None,
        };
        Some(AppEvent::Player(input))
    }

    pub async fn run(&mut self) -> Result<()> {
        let mut tui = tui::Tui::new()?.tick_rate(4.0).frame_rate(60.0);

        tui.enter()?;

        loop {
            tui.draw(|f| {
                // Deref allows calling `tui.terminal.draw`
                self.ui(f);
            })?;

            if let Some(evt) = tui.next().await {
                match self.handle_event(evt) {
                    Some(AppEvent::Quit) => self.should_quit = true,
                    Some(AppEvent::Restart) => {
                        if let Err(e) = self.player.restart(RestartArgs::Original) {
                            tracing::warn!("Failed to restart the dialogue: {e}");
                        }
                    }
                    Some(AppEvent::Player(input)) => self.player.dispatch(input),
                    None => {}
                }
            };

            self.handle_session_events();
            self.update_answer();

            if self.should_quit {
                break;
            }
        }

        tui.exit()?; // stops event handler, exits raw mode, exits alternate screen

        Ok(())
    }
}

enum AppEvent {
    Quit,
    /// Restarts the dialogue with its original args.
    Restart,
    Player(Input),
}

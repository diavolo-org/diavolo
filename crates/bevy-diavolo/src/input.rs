//! Default bindings for keyboard, mouse and gamepad (feature `input`).

use crate::{DialogueCommand, DialogueView, DiavoloSystems, Direction, Input, PlayId};
use bevy::prelude::*;

/// The plugin that turns the buttons of [`DialogueBindings`] into [`DialogueCommand`]s.
///
/// Add it together with [`DiavoloPlugin`](crate::DiavoloPlugin). It reads the input collected by
/// `InputPlugin` (part of `DefaultPlugins`). Gamepads also need a backend, such as Bevy's
/// `bevy_gilrs`.
///
/// Input that depends on the layout of the UI, such as clicking or hovering over a choice's items,
/// is not handled: send [`Input::Select`] / [`Input::Hover`] from the UI. Nor is text: while the
/// dialogue asks for one ([`DialogueView::takes_text`]), the buttons are left to the UI's text field,
/// and the UI sends [`Input::Submit`].
#[derive(Debug, Clone, Default)]
pub struct DiavoloInputPlugin {
    /// The initial bindings, inserted as the [`DialogueBindings`] resource.
    pub bindings: DialogueBindings,
}

impl Plugin for DiavoloInputPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.bindings.clone())
            .configure_sets(Update, DiavoloSystems::Input.before(DiavoloSystems::Update))
            .add_systems(Update, read_input.in_set(DiavoloSystems::Input));
    }
}

/// Which buttons control the dialogue. May be changed while running.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct DialogueBindings {
    /// While `false`, no input is read (such as while a menu is open).
    pub enabled: bool,
    /// Accept. Depending on what is shown: all of the message while it is typing ([`Input::Skip`]),
    /// deciding on the item at the cursor in a choice or confirm ([`Input::Confirm`]), selecting or
    /// unselecting the item at the cursor in a selection, and otherwise going on
    /// ([`Input::Advance`]).
    pub accept: Binding,
    /// Moves the cursor to the previous item.
    pub previous: Binding,
    /// Moves the cursor to the next item.
    pub next: Binding,
    /// In a selection, adds 1 to the quantity of the item at the cursor. While a selection is
    /// shown, buttons bound here are not read as [`DialogueBindings::next`].
    pub increase: Binding,
    /// In a selection, takes 1 from the quantity of the item at the cursor. While a selection is
    /// shown, buttons bound here are not read as [`DialogueBindings::previous`].
    pub decrease: Binding,
    /// Commits a selection ([`Input::Commit`]).
    pub commit: Binding,
    /// Goes back to the choice that what is shown was opened from ([`Input::Cancel`]). Nothing is
    /// sent when there is none ([`DialogueView::can_cancel`]), so that the game can use the same
    /// button for its own menu then.
    pub cancel: Binding,
    /// Fast-forward. [`DialogueBindings::fast_forward_mode`] says whether it is held or toggled.
    pub fast_forward: Binding,
    pub fast_forward_mode: FastForwardMode,
}

impl Default for DialogueBindings {
    /// Common bindings for keyboard and gamepad. The mouse is not bound, since that would overlap
    /// with clicks on the UI.
    fn default() -> Self {
        Self {
            enabled: true,
            accept: Binding::default()
                .keys([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space])
                .gamepad_buttons([GamepadButton::South]),
            previous: Binding::default()
                .keys([KeyCode::ArrowUp, KeyCode::ArrowLeft])
                .gamepad_buttons([GamepadButton::DPadUp, GamepadButton::DPadLeft]),
            next: Binding::default()
                .keys([KeyCode::ArrowDown, KeyCode::ArrowRight])
                .gamepad_buttons([GamepadButton::DPadDown, GamepadButton::DPadRight]),
            increase: Binding::default()
                .keys([KeyCode::ArrowRight])
                .gamepad_buttons([GamepadButton::DPadRight]),
            decrease: Binding::default()
                .keys([KeyCode::ArrowLeft])
                .gamepad_buttons([GamepadButton::DPadLeft]),
            commit: Binding::default()
                .keys([KeyCode::Tab])
                .gamepad_buttons([GamepadButton::Start]),
            cancel: Binding::default()
                .keys([KeyCode::Escape])
                .gamepad_buttons([GamepadButton::East]),
            fast_forward: Binding::default()
                .keys([KeyCode::ControlLeft, KeyCode::ControlRight])
                .gamepad_buttons([GamepadButton::RightTrigger]),
            fast_forward_mode: FastForwardMode::Hold,
        }
    }
}

impl DialogueBindings {
    /// Nothing bound.
    pub fn empty() -> Self {
        Self {
            enabled: true,
            accept: Binding::default(),
            previous: Binding::default(),
            next: Binding::default(),
            increase: Binding::default(),
            decrease: Binding::default(),
            commit: Binding::default(),
            cancel: Binding::default(),
            fast_forward: Binding::default(),
            fast_forward_mode: FastForwardMode::Hold,
        }
    }
}

/// How the fast-forward button works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FastForwardMode {
    /// Fast-forwards only while it is held.
    #[default]
    Hold,
    /// Each press turns fast-forward on or off.
    Toggle,
}

/// The buttons bound to one action. Pressing any one of them triggers it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binding {
    pub keys: Vec<KeyCode>,
    pub mouse_buttons: Vec<MouseButton>,
    /// Buttons of any gamepad.
    pub gamepad_buttons: Vec<GamepadButton>,
}

impl Binding {
    pub fn keys(mut self, keys: impl IntoIterator<Item = KeyCode>) -> Self {
        self.keys.extend(keys);
        self
    }

    pub fn mouse_buttons(mut self, buttons: impl IntoIterator<Item = MouseButton>) -> Self {
        self.mouse_buttons.extend(buttons);
        self
    }

    pub fn gamepad_buttons(mut self, buttons: impl IntoIterator<Item = GamepadButton>) -> Self {
        self.gamepad_buttons.extend(buttons);
        self
    }

    /// `self` without the buttons that are also in `other`.
    fn without(&self, other: &Binding) -> Binding {
        Binding {
            keys: (self.keys.iter())
                .filter(|key| !other.keys.contains(key))
                .copied()
                .collect(),
            mouse_buttons: (self.mouse_buttons.iter())
                .filter(|button| !other.mouse_buttons.contains(button))
                .copied()
                .collect(),
            gamepad_buttons: (self.gamepad_buttons.iter())
                .filter(|button| !other.gamepad_buttons.contains(button))
                .copied()
                .collect(),
        }
    }
}

/// The state of the buttons this frame. Without an input resource (such as when there is no
/// `InputPlugin`), buttons of that kind count as not pressed.
struct Buttons<'a> {
    keys: Option<&'a ButtonInput<KeyCode>>,
    mouse: Option<&'a ButtonInput<MouseButton>>,
    gamepads: Vec<&'a Gamepad>,
}

impl Buttons<'_> {
    fn just_pressed(&self, binding: &Binding) -> bool {
        self.keys
            .is_some_and(|k| k.any_just_pressed(binding.keys.iter().copied()))
            || self
                .mouse
                .is_some_and(|m| m.any_just_pressed(binding.mouse_buttons.iter().copied()))
            || self.gamepads.iter().any(|gamepad| {
                (binding.gamepad_buttons.iter()).any(|&button| gamepad.just_pressed(button))
            })
    }

    fn pressed(&self, binding: &Binding) -> bool {
        self.keys
            .is_some_and(|k| k.any_pressed(binding.keys.iter().copied()))
            || self
                .mouse
                .is_some_and(|m| m.any_pressed(binding.mouse_buttons.iter().copied()))
            || self.gamepads.iter().any(|gamepad| {
                (binding.gamepad_buttons.iter()).any(|&button| gamepad.pressed(button))
            })
    }
}

/// With [`FastForwardMode::Hold`], the dialogue in which fast-forward was started. It stops when
/// the button is released during that dialogue. If another dialogue is playing by then, nothing is
/// done, since a new dialogue does not start in fast-forward.
#[derive(Default)]
struct HeldFastForward(Option<PlayId>);

fn read_input(
    bindings: Res<DialogueBindings>,
    view: Res<DialogueView>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    gamepads: Query<&Gamepad>,
    mut held: Local<HeldFastForward>,
    mut commands: MessageWriter<DialogueCommand>,
) {
    let Some(id) = view.id.filter(|_| bindings.enabled && !view.paused) else {
        return;
    };
    let buttons = Buttons {
        keys: keys.as_deref(),
        mouse: mouse.as_deref(),
        gamepads: gamepads.iter().collect(),
    };

    // The keys pressed are for the text field, but a fast-forward held from before still ends.
    let takes_text = view.takes_text();
    match bindings.fast_forward_mode {
        FastForwardMode::Toggle => {
            held.0 = None;
            if !takes_text && buttons.just_pressed(&bindings.fast_forward) {
                commands.write(Input::ToggleFastForward.into());
            }
        }
        FastForwardMode::Hold => {
            let pressed = buttons.pressed(&bindings.fast_forward);
            match held.0 {
                None if pressed && !takes_text => {
                    held.0 = Some(id);
                    commands.write(Input::ToggleFastForward.into());
                }
                Some(started) if !pressed || started != id => {
                    held.0 = None;
                    if started == id {
                        commands.write(Input::ToggleFastForward.into());
                    }
                }
                _ => {}
            }
        }
    }

    if takes_text {
        return;
    }

    // Nothing else pressed in the same frame is meant for the choice gone back to.
    if view.can_cancel && buttons.just_pressed(&bindings.cancel) {
        commands.write(Input::Cancel.into());
        return;
    }

    // In a selection, the buttons bound to increase and decrease (left and right by default) change
    // the quantity and do not move the cursor.
    let selecting = view.is_selecting();
    let (previous, next) = if selecting {
        let adjust = |binding: &Binding| {
            binding
                .without(&bindings.increase)
                .without(&bindings.decrease)
        };
        (adjust(&bindings.previous), adjust(&bindings.next))
    } else {
        (bindings.previous.clone(), bindings.next.clone())
    };
    if buttons.just_pressed(&previous) {
        commands.write(Input::MoveCursor(Direction::Previous).into());
    }
    if buttons.just_pressed(&next) {
        commands.write(Input::MoveCursor(Direction::Next).into());
    }
    if selecting {
        if buttons.just_pressed(&bindings.decrease) {
            commands.write(Input::Decrease.into());
        }
        if buttons.just_pressed(&bindings.increase) {
            commands.write(Input::Increase.into());
        }
        if buttons.just_pressed(&bindings.commit) {
            commands.write(Input::Commit.into());
        }
    }
    if buttons.just_pressed(&bindings.accept)
        && let Some(input) = view.accept_input()
    {
        commands.write(input.into());
    }
}

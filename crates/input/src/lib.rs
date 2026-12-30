#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "miniquad"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod action;
mod device;
#[cfg(feature = "miniquad")]
mod host;
mod replay;
mod touch;

pub use action::{ActionState, Binding, Context};
pub use device::{
    Axis, Button, DeadZone, GamepadButton, GamepadState, InvalidDeadZone, Key, MouseButton,
};
pub use replay::{InputFrame, Recording, ReplayError};
pub use touch::{Gesture, GestureConfig, GestureKind, Touch, TouchPhase};

use action::Actions;
use device::Devices;
use glam::Vec2;
use touch::TouchState;

/// Backend-independent events in arrival order. Gamepad IDs are local slots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Button {
        button: Button,
        down: bool,
    },
    Character(char),
    MouseMoved(Vec2),
    /// Relative device units, independent of absolute mouse coordinates.
    RawMotion(Vec2),
    Wheel(Vec2),
    /// Some for a complete sample, None for a disconnect.
    Gamepad {
        id: u8,
        state: Option<GamepadState>,
    },
    Axis {
        id: u8,
        axis: Axis,
        value: f32,
    },
    Touch {
        id: u64,
        phase: TouchPhase,
        position: Vec2,
    },
    Focus(bool),
}

impl Event {
    pub fn press(button: impl Into<Button>) -> Self {
        Self::Button {
            button: button.into(),
            down: true,
        }
    }

    pub fn release(button: impl Into<Button>) -> Self {
        Self::Button {
            button: button.into(),
            down: false,
        }
    }

    pub(crate) fn valid(self) -> bool {
        match self {
            Self::Axis { value, .. } => value.is_finite(),
            Self::MouseMoved(v)
            | Self::RawMotion(v)
            | Self::Wheel(v)
            | Self::Touch { position: v, .. } => v.is_finite(),
            _ => true,
        }
    }
}

/// Queue events in callbacks, then call [Self::advance] once per simulation tick.
/// Cloning captures the whole simulation state, including pending events.
#[derive(Clone, Debug)]
pub struct Input {
    pending: Vec<Event>,
    frame: InputFrame,
    tick: u64,
    time: f64,
    focused: bool,
    devices: Devices,
    touch: TouchState,
    actions: Actions,
    #[cfg(all(feature = "miniquad", windows))]
    next_probe: [u64; 4],
}

impl Default for Input {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            frame: InputFrame::default(),
            tick: 0,
            time: 0.0,
            focused: true,
            devices: Devices::default(),
            touch: TouchState::default(),
            actions: Actions::default(),
            #[cfg(all(feature = "miniquad", windows))]
            next_probe: [0; 4],
        }
    }
}

impl Input {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue for the next tick. Return false and discard non-finite samples.
    pub fn push(&mut self, event: Event) -> bool {
        if !event.valid() {
            return false;
        }
        self.pending.push(event);
        true
    }

    /// Drain the pending queue in order. Negative and non-finite time steps
    /// are treated as zero. An empty tick still advances gesture timers.
    pub fn advance(&mut self, dt: f32) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.tick = self.tick.saturating_add(1);
        self.time += f64::from(dt);
        self.frame.dt = dt;
        self.frame.events.clear();
        std::mem::swap(&mut self.frame.events, &mut self.pending);
        self.devices.begin_tick();
        self.touch.begin_tick(dt);
        self.actions.begin_tick(&self.devices, self.tick, self.time);
        for idx in 0..self.frame.events.len() {
            let event = self.frame.events[idx];
            self.apply(event);
        }
        let start = self.touch.gestures.len();
        self.touch.end_tick();
        self.dispatch_gestures(start);
    }

    fn dispatch_gestures(&mut self, start: usize) {
        for gesture in &self.touch.gestures[start..] {
            self.actions.sample(&self.devices, Some(gesture.kind()));
            self.actions.sample(&self.devices, None);
        }
    }

    fn apply(&mut self, event: Event) {
        if !self.focused && !matches!(event, Event::Focus(_) | Event::Gamepad { state: None, .. }) {
            return;
        }
        match event {
            Event::Button { button, down } => self.devices.button(button, down),
            Event::Gamepad { id, state } => self.devices.sample(id, state),
            Event::Axis { id, axis, value } => {
                self.devices
                    .pads
                    .entry(id)
                    .or_default()
                    .set_axis(axis, value);
            }
            Event::Focus(focus) => {
                self.focused = focus;
                if !focus {
                    self.devices.blur();
                    self.touch.cancel_all();
                    self.actions.clear_buffer();
                }
            }
            Event::Touch {
                id,
                phase,
                position,
            } => {
                let start = self.touch.gestures.len();
                self.touch.event(id, phase, position, self.time);
                return self.dispatch_gestures(start);
            }
            Event::Character(c) => return self.devices.text.push(c),
            Event::MouseMoved(pos) => return self.devices.move_mouse(pos),
            Event::RawMotion(delta) => {
                self.devices.raw_delta += delta;
                return;
            }
            Event::Wheel(delta) => {
                self.devices.wheel += delta;
                return;
            }
        }
        self.actions.sample(&self.devices, None);
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn focused(&self) -> bool {
        self.focused
    }
    pub fn frame(&self) -> &InputFrame {
        &self.frame
    }

    /// Replace any live events with one recorded tick, including its time step.
    pub fn replay(&mut self, frame: &InputFrame) {
        self.pending.clone_from(&frame.events);
        self.advance(frame.dt);
    }

    pub fn down(&self, button: impl Into<Button>) -> bool {
        self.devices.held.contains(&button.into())
    }

    pub fn pressed(&self, button: impl Into<Button>) -> bool {
        self.devices.pressed.contains(&button.into())
    }

    pub fn released(&self, button: impl Into<Button>) -> bool {
        self.devices.released.contains(&button.into())
    }

    /// In arrival order, including multiple distinct presses of the same button.
    pub fn pressed_buttons(&self) -> &[Button] {
        &self.devices.pressed
    }
    pub fn released_buttons(&self) -> &[Button] {
        &self.devices.released
    }
    pub fn held_buttons(&self) -> impl Iterator<Item = Button> + '_ {
        self.devices.held.iter().copied()
    }

    pub fn text(&self) -> &str {
        &self.devices.text
    }
    /// Zero until the first absolute pointer sample. That sample creates no motion.
    pub fn mouse_position(&self) -> Vec2 {
        self.devices.position.unwrap_or_default()
    }
    pub fn mouse_delta(&self) -> Vec2 {
        self.devices.delta
    }
    pub fn raw_mouse_delta(&self) -> Vec2 {
        self.devices.raw_delta
    }
    pub fn wheel(&self) -> Vec2 {
        self.devices.wheel
    }

    pub fn gamepad(&self, id: u8) -> Option<&GamepadState> {
        self.devices.pads.get(&id)
    }
    pub fn gamepads(&self) -> impl Iterator<Item = (u8, &GamepadState)> {
        self.devices.pads.iter().map(|(&id, pad)| (id, pad))
    }
    pub fn axis(&self, id: u8, axis: Axis) -> f32 {
        self.gamepad(id).map_or(0.0, |state| state.axis(axis))
    }

    pub fn touches(&self) -> impl ExactSizeIterator<Item = &Touch> {
        self.touch.active.values()
    }
    pub fn touch(&self, id: u64) -> Option<&Touch> {
        self.touch.active.get(&id)
    }
    pub fn gestures(&self) -> &[Gesture] {
        &self.touch.gestures
    }
    pub fn gesture_config(&self) -> &GestureConfig {
        &self.touch.config
    }
    /// Apply valid thresholds, returning false and keeping the previous
    /// settings if any threshold is negative or non-finite.
    pub fn set_gesture_config(&mut self, config: GestureConfig) -> bool {
        if !config.is_valid() {
            return false;
        }
        self.touch.config = config;
        true
    }

    pub fn context(&self) -> &Context {
        self.actions.context()
    }

    /// Edit the top context. All binding changes take effect on the next tick.
    pub fn context_mut(&mut self) -> &mut Context {
        self.actions.context_mut()
    }
    pub fn push_context(&mut self, context: Context) {
        self.actions.push(context);
    }
    /// The base context cannot be popped.
    pub fn pop_context(&mut self) -> Option<Context> {
        self.actions.pop()
    }

    pub fn bind(&mut self, action: impl Into<String>, binding: impl Into<Binding>) -> &mut Self {
        self.context_mut().bind(action, binding);
        self
    }
    pub fn rebind(&mut self, action: impl Into<String>, binding: impl Into<Binding>) -> &mut Self {
        self.context_mut().rebind(action, binding);
        self
    }
    pub fn action(&self, name: &str) -> ActionState {
        self.actions.get(name)
    }

    /// Consume one buffered press at most window seconds old without changing
    /// edge flags. A zero window accepts only this tick. Keeps the last 32 per action.
    pub fn consume(&mut self, action: &str, window: f32) -> bool {
        self.actions.consume(action, window)
    }
    pub fn clear_buffer(&mut self) {
        self.actions.clear_buffer();
    }
}

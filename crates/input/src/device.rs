use glam::Vec2;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
};

// Discriminants are part of the replay format. Append, don't reorder.
macro_rules! controls {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
        }
    };
}

macro_rules! keys {
    ($($key:ident),+ $(,)?) => {
        controls!(Key { $($key),+ });

        #[cfg(feature = "miniquad")]
        impl From<miniquad::KeyCode> for Key {
            fn from(key: miniquad::KeyCode) -> Self {
                match key {
                    $(miniquad::KeyCode::$key => Self::$key),+
                }
            }
        }
    };
}

keys! {
    Space, Apostrophe, Comma, Minus, Period, Slash,
    Key0, Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8, Key9, Semicolon, Equal,
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    LeftBracket, Backslash, RightBracket, GraveAccent, World1, World2,
    Escape, Enter, Tab, Backspace, Insert, Delete, Right, Left, Down, Up,
    PageUp, PageDown, Home, End, CapsLock, ScrollLock, NumLock, PrintScreen, Pause,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16,
    F17, F18, F19, F20, F21, F22, F23, F24, F25,
    Kp0, Kp1, Kp2, Kp3, Kp4, Kp5, Kp6, Kp7, Kp8, Kp9, KpDecimal,
    KpDivide, KpMultiply, KpSubtract, KpAdd, KpEnter, KpEqual,
    LeftShift, LeftControl, LeftAlt, LeftSuper, RightShift, RightControl,
    RightAlt, RightSuper, Menu, Back, Unknown,
}

controls!(MouseButton {
    Left,
    Middle,
    Right,
    Back,
    Forward,
    Unknown
});
// Standard browser gamepad order, also used by gamepads.js.
controls!(GamepadButton {
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    Select,
    Start,
    LeftStick,
    RightStick,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    Guide,
});
controls!(Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Button {
    Key(Key),
    Mouse(MouseButton),
    Gamepad(u8, GamepadButton),
}

impl From<Key> for Button {
    fn from(key: Key) -> Self {
        Self::Key(key)
    }
}

impl From<MouseButton> for Button {
    fn from(button: MouseButton) -> Self {
        Self::Mouse(button)
    }
}

impl From<(u8, GamepadButton)> for Button {
    fn from((id, button): (u8, GamepadButton)) -> Self {
        Self::Gamepad(id, button)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidDeadZone;

impl fmt::Display for InvalidDeadZone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected 0 <= inner < outer <= 1")
    }
}

impl Error for InvalidDeadZone {}

/// Reject drift through the inner radius, then rescale to full strength at the outer radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeadZone {
    inner: f32,
    outer: f32,
}

impl Default for DeadZone {
    fn default() -> Self {
        Self {
            inner: 0.15,
            outer: 1.0,
        }
    }
}

impl DeadZone {
    pub const NONE: Self = Self {
        inner: 0.0,
        outer: 1.0,
    };

    pub fn new(inner: f32, outer: f32) -> Result<Self, InvalidDeadZone> {
        if 0.0 <= inner && inner < outer && outer <= 1.0 {
            Ok(Self { inner, outer })
        } else {
            Err(InvalidDeadZone)
        }
    }

    pub fn apply(self, value: f32) -> f32 {
        if !value.is_finite() {
            return 0.0;
        }
        let amount = ((value.abs() - self.inner) / (self.outer - self.inner)).clamp(0.0, 1.0);
        amount.copysign(value)
    }

    /// Preserve stick direction and cap diagonal lengths at one.
    pub fn radial(self, value: Vec2) -> Vec2 {
        let len = value.length();
        if len.is_finite() && len > self.inner {
            (value / len) * self.apply(len)
        } else {
            Vec2::ZERO
        }
    }
}

impl Axis {
    pub(crate) fn normalize(self, value: f32) -> f32 {
        match self {
            Self::LeftTrigger | Self::RightTrigger => value.clamp(0.0, 1.0),
            _ => value.clamp(-1.0, 1.0),
        }
    }
}

/// Atomic controller sample. Stick +Y is down, just like screen coordinates.
/// Analog triggers and digital trigger buttons are independent.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct GamepadState {
    pub(crate) buttons: u32,
    pub(crate) axes: [f32; Axis::ALL.len()],
}

impl GamepadState {
    pub fn down(&self, button: GamepadButton) -> bool {
        self.buttons & (1 << button as u8) != 0
    }

    pub fn set_button(&mut self, button: GamepadButton, down: bool) {
        let mask = 1 << button as u8;
        if down {
            self.buttons |= mask;
        } else {
            self.buttons &= !mask;
        }
    }

    pub fn axis(&self, axis: Axis) -> f32 {
        self.axes[axis as usize]
    }

    /// Clamp to the axis range. Non-finite samples are ignored.
    pub fn set_axis(&mut self, axis: Axis, value: f32) {
        if value.is_finite() {
            self.axes[axis as usize] = axis.normalize(value);
        }
    }

    pub fn left_stick(&self, zone: DeadZone) -> Vec2 {
        zone.radial(Vec2::new(self.axis(Axis::LeftX), self.axis(Axis::LeftY)))
    }

    pub fn right_stick(&self, zone: DeadZone) -> Vec2 {
        zone.radial(Vec2::new(self.axis(Axis::RightX), self.axis(Axis::RightY)))
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Devices {
    pub held: BTreeSet<Button>,
    pub pressed: Vec<Button>,
    pub released: Vec<Button>,
    pub pads: BTreeMap<u8, GamepadState>,
    pub position: Option<Vec2>,
    pub delta: Vec2,
    pub raw_delta: Vec2,
    pub wheel: Vec2,
    pub text: String,
}

impl Devices {
    pub fn begin_tick(&mut self) {
        self.pressed.clear();
        self.released.clear();
        self.delta = Vec2::ZERO;
        self.raw_delta = Vec2::ZERO;
        self.wheel = Vec2::ZERO;
        self.text.clear();
    }

    pub fn move_mouse(&mut self, pos: Vec2) {
        if let Some(last) = self.position.replace(pos) {
            self.delta += pos - last;
        }
    }

    pub fn button(&mut self, button: Button, down: bool) {
        if let Button::Gamepad(id, b) = button {
            self.pads.entry(id).or_default().set_button(b, down);
        }
        self.edge(button, down);
    }

    fn edge(&mut self, button: Button, down: bool) {
        if down {
            if self.held.insert(button) {
                self.pressed.push(button);
            }
        } else if self.held.remove(&button) {
            self.released.push(button);
        }
    }

    pub fn sample(&mut self, id: u8, sample: Option<GamepadState>) {
        let old = match sample {
            Some(state) => self.pads.insert(id, state),
            None => self.pads.remove(&id),
        }
        .unwrap_or_default();
        let new = sample.unwrap_or_default();
        if old.buttons != new.buttons {
            for &button in GamepadButton::ALL {
                if old.down(button) != new.down(button) {
                    self.edge(Button::Gamepad(id, button), new.down(button));
                }
            }
        }
    }

    pub fn blur(&mut self) {
        self.released.extend(self.held.iter().copied());
        self.held.clear();
        self.pads
            .values_mut()
            .for_each(|s| *s = GamepadState::default());
        self.position = None;
        self.raw_delta = Vec2::ZERO;
        self.delta = Vec2::ZERO;
        self.wheel = Vec2::ZERO;
    }
}

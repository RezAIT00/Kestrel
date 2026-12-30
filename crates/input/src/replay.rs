use crate::{
    Axis, Button, Event, GamepadButton, GamepadState, Input, Key, MouseButton, TouchPhase,
};
use glam::Vec2;
use std::{error::Error, fmt};

/// Exactly one completed tick. Time passes before its events are applied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputFrame {
    pub(crate) dt: f32,
    pub(crate) events: Vec<Event>,
}

impl InputFrame {
    pub fn dt(&self) -> f32 {
        self.dt
    }
    pub fn events(&self) -> &[Event] {
        &self.events
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayError {
    BadHeader,
    Truncated,
    InvalidData,
    TrailingData,
    TooLarge,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadHeader => "unsupported input recording format or version",
            Self::Truncated => "recording ended before all frames or events were read",
            Self::InvalidData => "invalid input event or frame time",
            Self::TrailingData => "unexpected data after last frame",
            Self::TooLarge => "too many frames or events for this format",
        })
    }
}

impl Error for ReplayError {}

/// A portable event log. The host supplies the same starting state, bindings,
/// configuration changes and game decisions (e.g. consuming buffered actions).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    frames: Vec<InputFrame>,
}

const HEADER: &[u8; 5] = b"KINP\x01";

impl Recording {
    pub fn capture(&mut self, input: &Input) {
        self.frames.push(input.frame().clone());
    }

    pub fn frames(&self) -> &[InputFrame] {
        &self.frames
    }

    /// Little-endian frame and event counts, tagged events, exact f32 bits.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ReplayError> {
        fn count(out: &mut Vec<u8>, n: usize) -> Result<(), ReplayError> {
            let n = u32::try_from(n).map_err(|_| ReplayError::TooLarge)?;
            out.extend(n.to_le_bytes());
            Ok(())
        }
        let mut out = HEADER.to_vec();
        count(&mut out, self.frames.len())?;
        for frame in &self.frames {
            out.extend(frame.dt.to_le_bytes());
            count(&mut out, frame.events.len())?;
            for &event in &frame.events {
                write_event(&mut out, event);
            }
        }
        Ok(out)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, ReplayError> {
        let mut input = Reader(data.strip_prefix(HEADER).ok_or(ReplayError::BadHeader)?);
        let mut frames = Vec::new();
        // Never reserve from untrusted counts. Every successful read consumes bytes.
        for _ in 0..input.u32()? {
            let dt = input.float()?;
            if dt < 0.0 {
                return Err(ReplayError::InvalidData);
            }
            let mut events = Vec::new();
            for _ in 0..input.u32()? {
                events.push(input.event()?);
            }
            frames.push(InputFrame { dt, events });
        }
        if !input.0.is_empty() {
            return Err(ReplayError::TrailingData);
        }
        Ok(Self { frames })
    }
}

fn write_event(out: &mut Vec<u8>, event: Event) {
    let vec2 = |out: &mut Vec<u8>, v: Vec2| {
        out.extend(v.x.to_le_bytes());
        out.extend(v.y.to_le_bytes());
    };
    match event {
        Event::Button { button, down } => {
            match button {
                Button::Key(key) => out.extend([0, key as u8]),
                Button::Mouse(button) => out.extend([1, button as u8]),
                Button::Gamepad(id, button) => out.extend([2, id, button as u8]),
            }
            out.push(u8::from(down));
        }
        Event::Character(c) => {
            out.push(3);
            out.extend((c as u32).to_le_bytes());
        }
        Event::MouseMoved(v) => {
            out.push(4);
            vec2(out, v);
        }
        Event::RawMotion(v) => {
            out.push(5);
            vec2(out, v);
        }
        Event::Wheel(v) => {
            out.push(6);
            vec2(out, v);
        }
        Event::Gamepad { id, state: None } => out.extend([7, id]),
        Event::Gamepad {
            id,
            state: Some(pad),
        } => {
            out.extend([8, id]);
            out.extend(pad.buttons.to_le_bytes());
            for value in pad.axes {
                out.extend(value.to_le_bytes());
            }
        }
        Event::Axis { id, axis, value } => {
            out.extend([9, id, axis as u8]);
            out.extend(value.to_le_bytes());
        }
        Event::Touch {
            id,
            phase,
            position,
        } => {
            out.extend([10, phase as u8]);
            out.extend(id.to_le_bytes());
            vec2(out, position);
        }
        Event::Focus(focused) => out.extend([11, u8::from(focused)]),
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], ReplayError> {
        let (chunk, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(ReplayError::Truncated)?;
        self.0 = rest;
        Ok(*chunk)
    }

    fn byte(&mut self) -> Result<u8, ReplayError> {
        Ok(self.bytes::<1>()?[0])
    }
    fn u32(&mut self) -> Result<u32, ReplayError> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
    fn variant<T: Copy>(&mut self, variants: &[T]) -> Result<T, ReplayError> {
        variants
            .get(self.byte()? as usize)
            .copied()
            .ok_or(ReplayError::InvalidData)
    }

    fn float(&mut self) -> Result<f32, ReplayError> {
        let v = f32::from_le_bytes(self.bytes()?);
        if v.is_finite() {
            Ok(v)
        } else {
            Err(ReplayError::InvalidData)
        }
    }

    fn vec2(&mut self) -> Result<Vec2, ReplayError> {
        Ok(Vec2::new(self.float()?, self.float()?))
    }

    fn event(&mut self) -> Result<Event, ReplayError> {
        Ok(match self.byte()? {
            tag @ 0..=2 => {
                let button = match tag {
                    0 => Button::Key(self.variant(Key::ALL)?),
                    1 => Button::Mouse(self.variant(MouseButton::ALL)?),
                    _ => Button::Gamepad(self.byte()?, self.variant(GamepadButton::ALL)?),
                };
                Event::Button {
                    button,
                    down: self.variant(&[false, true])?,
                }
            }
            3 => Event::Character(char::from_u32(self.u32()?).ok_or(ReplayError::InvalidData)?),
            4 => Event::MouseMoved(self.vec2()?),
            5 => Event::RawMotion(self.vec2()?),
            6 => Event::Wheel(self.vec2()?),
            7 => Event::Gamepad {
                id: self.byte()?,
                state: None,
            },
            8 => {
                let id = self.byte()?;
                let mut pad = GamepadState {
                    buttons: self.u32()?,
                    ..GamepadState::default()
                };
                if pad.buttons >> GamepadButton::ALL.len() != 0 {
                    return Err(ReplayError::InvalidData);
                }
                for &axis in Axis::ALL {
                    let v = self.float()?;
                    if v != axis.normalize(v) {
                        return Err(ReplayError::InvalidData);
                    }
                    pad.set_axis(axis, v);
                }
                Event::Gamepad {
                    id,
                    state: Some(pad),
                }
            }
            9 => Event::Axis {
                id: self.byte()?,
                axis: self.variant(Axis::ALL)?,
                value: self.float()?,
            },
            10 => {
                use TouchPhase::*;
                let phase = self.variant(&[Started, Moved, Ended, Cancelled])?;
                Event::Touch {
                    id: u64::from_le_bytes(self.bytes()?),
                    phase,
                    position: self.vec2()?,
                }
            }
            11 => Event::Focus(self.variant(&[false, true])?),
            _ => return Err(ReplayError::InvalidData),
        })
    }
}

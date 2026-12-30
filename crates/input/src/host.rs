use crate::{Event, Input, Key, MouseButton, TouchPhase};
use glam::Vec2;
use miniquad as mq;

impl From<mq::MouseButton> for MouseButton {
    fn from(button: mq::MouseButton) -> Self {
        match button {
            mq::MouseButton::Left => Self::Left,
            mq::MouseButton::Middle => Self::Middle,
            mq::MouseButton::Right => Self::Right,
            mq::MouseButton::Unknown => Self::Unknown,
        }
    }
}

impl From<mq::TouchPhase> for TouchPhase {
    fn from(phase: mq::TouchPhase) -> Self {
        match phase {
            mq::TouchPhase::Started => Self::Started,
            mq::TouchPhase::Moved => Self::Moved,
            mq::TouchPhase::Ended => Self::Ended,
            mq::TouchPhase::Cancelled => Self::Cancelled,
        }
    }
}

impl Input {
    pub fn key_down_event(&mut self, key: mq::KeyCode, _mods: mq::KeyMods, repeat: bool) {
        // Track left/right modifiers via physical keys, independent of text entry.
        if !repeat && key != mq::KeyCode::Unknown {
            self.push(Event::press(Key::from(key)));
        }
    }

    pub fn key_up_event(&mut self, key: mq::KeyCode, _mods: mq::KeyMods) {
        if key != mq::KeyCode::Unknown {
            self.push(Event::release(Key::from(key)));
        }
    }

    pub fn char_event(&mut self, character: char, _mods: mq::KeyMods, _repeat: bool) {
        self.push(Event::Character(character));
    }

    pub fn mouse_motion_event(&mut self, x: f32, y: f32) {
        self.push(Event::MouseMoved(Vec2::new(x, y)));
    }

    pub fn raw_mouse_motion(&mut self, dx: f32, dy: f32) {
        self.push(Event::RawMotion(Vec2::new(dx, dy)));
    }

    pub fn mouse_button_down_event(&mut self, button: mq::MouseButton, x: f32, y: f32) {
        self.mouse_motion_event(x, y);
        self.push(Event::press(MouseButton::from(button)));
    }

    pub fn mouse_button_up_event(&mut self, button: mq::MouseButton, x: f32, y: f32) {
        self.mouse_motion_event(x, y);
        self.push(Event::release(MouseButton::from(button)));
    }

    pub fn mouse_wheel_event(&mut self, x: f32, y: f32) {
        self.push(Event::Wheel(Vec2::new(x, y)));
    }

    pub fn touch_event(&mut self, phase: mq::TouchPhase, id: u64, x: f32, y: f32) {
        self.push(Event::Touch {
            id,
            phase: phase.into(),
            position: Vec2::new(x, y),
        });
    }

    pub fn window_minimized_event(&mut self) {
        self.push(Event::Focus(false));
    }
    pub fn window_restored_event(&mut self) {
        self.push(Event::Focus(true));
    }

    /// Sample supported controllers into the pending queue. Call once before
    /// advance, never during replay. Safe to call on unsupported targets.
    pub fn poll_gamepads(&mut self) {
        #[cfg(any(windows, target_arch = "wasm32"))]
        {
            let mut focused = self.focused;
            let mut reset = false;
            for event in &self.pending {
                if let Event::Focus(has_focus) = *event {
                    focused = has_focus;
                    reset |= !focused;
                }
            }
            if !focused {
                return;
            }
            platform::poll(self, reset);
        }
    }

    #[cfg(any(windows, target_arch = "wasm32"))]
    fn queue_pad(&mut self, id: u8, sample: Option<crate::GamepadState>, reset: bool) {
        if self.gamepad(id) != sample.as_ref() || (reset && sample.is_some()) {
            self.push(Event::Gamepad { id, state: sample });
        }
    }
}

#[cfg(windows)]
mod platform {
    use crate::{Axis, GamepadButton, GamepadState, Input};
    use winapi::um::xinput::*;

    pub(super) fn poll(input: &mut Input, reset: bool) {
        for id in 0..4u8 {
            // A disconnected XInput slot may stall. Probe those at most once
            // per 30 ticks, staggered after the initial full scan.
            if !reset && input.tick < input.next_probe[id as usize] {
                continue;
            }
            let state = sample(id);
            let delay = if state.is_some() {
                0
            } else if input.tick == 0 {
                30 + u64::from(id) * 7
            } else {
                30
            };
            input.next_probe[id as usize] = input.tick.saturating_add(delay);
            input.queue_pad(id, state, reset);
        }
    }

    #[allow(unsafe_code)]
    fn sample(id: u8) -> Option<GamepadState> {
        let mut state = std::mem::MaybeUninit::<XINPUT_STATE>::uninit();
        // SAFETY: XInput writes a full XINPUT_STATE on success. The buffer
        // is correctly aligned, lives for the call, and is only read then.
        unsafe {
            if XInputGetState(u32::from(id), state.as_mut_ptr()) != 0 {
                return None;
            }
            Some(convert(state.assume_init().Gamepad))
        }
    }

    fn axis(value: i16) -> f32 {
        f32::from(value) / if value < 0 { 32768.0 } else { 32767.0 }
    }

    fn convert(raw: XINPUT_GAMEPAD) -> GamepadState {
        use GamepadButton::*;
        let mut state = GamepadState::default();
        for (button, mask) in [
            (South, XINPUT_GAMEPAD_A),
            (East, XINPUT_GAMEPAD_B),
            (West, XINPUT_GAMEPAD_X),
            (North, XINPUT_GAMEPAD_Y),
            (LeftShoulder, XINPUT_GAMEPAD_LEFT_SHOULDER),
            (RightShoulder, XINPUT_GAMEPAD_RIGHT_SHOULDER),
            (LeftStick, XINPUT_GAMEPAD_LEFT_THUMB),
            (RightStick, XINPUT_GAMEPAD_RIGHT_THUMB),
            (DpadLeft, XINPUT_GAMEPAD_DPAD_LEFT),
            (DpadRight, XINPUT_GAMEPAD_DPAD_RIGHT),
            (DpadUp, XINPUT_GAMEPAD_DPAD_UP),
            (DpadDown, XINPUT_GAMEPAD_DPAD_DOWN),
            (Select, XINPUT_GAMEPAD_BACK),
            (Start, XINPUT_GAMEPAD_START),
        ] {
            state.set_button(button, raw.wButtons & mask != 0);
        }
        state.set_button(
            LeftTrigger,
            raw.bLeftTrigger > XINPUT_GAMEPAD_TRIGGER_THRESHOLD,
        );
        state.set_button(
            RightTrigger,
            raw.bRightTrigger > XINPUT_GAMEPAD_TRIGGER_THRESHOLD,
        );
        state.set_axis(Axis::LeftTrigger, f32::from(raw.bLeftTrigger) / 255.0);
        state.set_axis(Axis::RightTrigger, f32::from(raw.bRightTrigger) / 255.0);
        state.set_axis(Axis::LeftX, axis(raw.sThumbLX));
        state.set_axis(Axis::LeftY, -axis(raw.sThumbLY));
        state.set_axis(Axis::RightX, axis(raw.sThumbRX));
        state.set_axis(Axis::RightY, -axis(raw.sThumbRY));
        state
    }

    #[test]
    fn xinput_maps_buttons_and_signed_endpoints() {
        let pad = convert(XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_DPAD_RIGHT,
            bLeftTrigger: 30,
            bRightTrigger: 255,
            sThumbLX: i16::MIN,
            sThumbLY: i16::MAX,
            sThumbRX: i16::MAX,
            sThumbRY: i16::MIN,
        });
        assert!(pad.down(GamepadButton::South) && pad.down(GamepadButton::DpadRight));
        assert!(!pad.down(GamepadButton::LeftTrigger) && pad.down(GamepadButton::RightTrigger));
        assert_eq!(pad.axis(Axis::RightTrigger), 1.0);
        assert_eq!(pad.axis(Axis::LeftX), -1.0);
        assert_eq!(pad.axis(Axis::LeftY), -1.0);
        assert_eq!(pad.axis(Axis::RightX), 1.0);
        assert_eq!(pad.axis(Axis::RightY), 1.0);
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)]
mod platform {
    use crate::{Axis, GamepadButton, GamepadState, Input};

    // Only scalar arguments and return values cross the JS boundary.
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        safe fn kestrel_gamepads_poll() -> u32;
        safe fn kestrel_gamepad_buttons(id: u32) -> i32;
        safe fn kestrel_gamepad_axis(id: u32, axis: u32) -> f32;
    }

    // SAFETY: uniquely named export used by miniquad's plugin version check.
    #[unsafe(no_mangle)]
    pub extern "C" fn kestrel_gamepads_crate_version() -> u32 {
        1
    }

    pub(super) fn poll(input: &mut Input, reset: bool) {
        let count = kestrel_gamepads_poll().min(256);
        // Some browsers shrink the array on disconnect, others leave holes.
        let previous = input
            .gamepads()
            .map(|(id, _)| u32::from(id) + 1)
            .max()
            .unwrap_or(0);
        for index in 0..count.max(previous) {
            let bits = if index < count {
                kestrel_gamepad_buttons(index)
            } else {
                -1
            };
            let sample = (bits >= 0).then(|| {
                let mut state = GamepadState {
                    buttons: (bits as u32) & ((1 << GamepadButton::ALL.len()) - 1),
                    ..GamepadState::default()
                };
                for &axis in Axis::ALL {
                    state.set_axis(axis, kestrel_gamepad_axis(index, axis as u32));
                }
                state
            });
            input.queue_pad(index as u8, sample, reset);
        }
    }
}

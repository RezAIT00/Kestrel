use glam::{Vec2, vec2};
use kestrel_input::*;

fn configured() -> Input {
    let mut input = Input::new();
    input
        .bind("fire", Key::Space)
        .bind("hold", GestureKind::LongPress)
        .bind(
            "axis",
            Binding::Axis {
                id: 3,
                axis: Axis::LeftY,
                zone: DeadZone::default(),
            },
        );
    input
}

#[test]
fn binary_log_replays_each_tick_including_empty_ones_and_ignores_live_input() {
    let mut i = configured();
    let mut log = Recording::default();
    let mut pad = GamepadState::default();
    pad.set_button(GamepadButton::Guide, true);
    pad.set_axis(Axis::LeftY, 0.6);
    let mut expected = Vec::new();
    for (dt, events) in [
        (
            0.125,
            vec![
                Event::press(Key::Space),
                Event::release(Key::Space),
                Event::Character('🦀'),
                Event::MouseMoved(Vec2::ONE),
                Event::press(MouseButton::Back),
                Event::RawMotion(vec2(-0.5, 3.)),
                Event::Wheel(Vec2::Y),
                Event::Touch {
                    id: u64::MAX,
                    phase: TouchPhase::Started,
                    position: vec2(1., 2.),
                },
                Event::Gamepad {
                    id: 3,
                    state: Some(pad),
                },
                Event::press((4, GamepadButton::LeftStick)),
            ],
        ),
        (0.5, vec![]),
        (
            0.,
            vec![
                Event::Touch {
                    id: u64::MAX,
                    phase: TouchPhase::Ended,
                    position: vec2(1., 2.),
                },
                Event::Axis {
                    id: 3,
                    axis: Axis::LeftY,
                    value: -2.,
                },
                Event::MouseMoved(vec2(3., 3.)),
            ],
        ),
        (
            0.25,
            vec![Event::Gamepad { id: 3, state: None }, Event::Focus(false)],
        ),
        (1., vec![Event::Focus(true)]),
    ] {
        for event in events {
            i.push(event);
        }
        i.advance(dt);
        log.capture(&i);
        expected.push(i.clone());
    }
    let encoded = log.to_bytes().unwrap();
    let decoded = Recording::from_bytes(&encoded).unwrap();
    assert_eq!(decoded, log);
    assert_eq!(decoded.to_bytes().unwrap(), encoded);
    assert_eq!(decoded.frames().len(), 5);
    let mut replay = configured();
    for (frame, mut live) in decoded.frames().iter().zip(expected) {
        replay.push(Event::press(Key::Z));
        replay.replay(frame);
        assert_eq!(replay.frame(), live.frame());
        assert_eq!(replay.tick(), live.tick());
        assert_eq!(replay.focused(), live.focused());
        assert_eq!(replay.text(), live.text());
        assert_eq!(replay.wheel(), live.wheel());
        assert_eq!(replay.mouse_delta(), live.mouse_delta());
        assert_eq!(replay.raw_mouse_delta(), live.raw_mouse_delta());
        assert_eq!(replay.pressed_buttons(), live.pressed_buttons());
        assert_eq!(replay.released_buttons(), live.released_buttons());
        assert!(replay.held_buttons().eq(live.held_buttons()));
        assert!(replay.gamepads().eq(live.gamepads()));
        assert!(replay.touches().eq(live.touches()));
        assert_eq!(replay.gestures(), live.gestures());
        for name in ["fire", "axis", "hold"] {
            assert_eq!(replay.action(name), live.action(name));
            assert_eq!(replay.clone().consume(name, 1.), live.consume(name, 1.));
        }
    }
}

#[test]
fn invalid_log_data_is_rejected_without_panics_or_count_based_allocation() {
    let mut log = Recording::default();
    let mut i = Input::new();
    i.push(Event::press(Key::A));
    i.advance(0.25);
    log.capture(&i);
    let bytes = log.to_bytes().unwrap();
    for n in 0..bytes.len() {
        assert!(Recording::from_bytes(&bytes[..n]).is_err());
    }
    let mut bad = bytes.clone();
    bad[4] = 0xff;
    assert_eq!(Recording::from_bytes(&bad), Err(ReplayError::BadHeader));
    for idx in [5, 13] {
        let mut bad = bytes.clone();
        bad[idx..idx + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Recording::from_bytes(&bad), Err(ReplayError::Truncated));
    }
    for invalid_dt in [f32::NAN, -0.25, f32::INFINITY] {
        let mut bad = bytes.clone();
        bad[9..13].copy_from_slice(&invalid_dt.to_le_bytes());
        assert_eq!(Recording::from_bytes(&bad), Err(ReplayError::InvalidData));
    }
    for idx in [17, 18, 19] {
        let mut bad = bytes.clone();
        bad[idx] = 0xff;
        assert_eq!(Recording::from_bytes(&bad), Err(ReplayError::InvalidData));
    }
    let mut extra = bytes;
    extra.push(0);
    assert_eq!(
        Recording::from_bytes(&extra),
        Err(ReplayError::TrailingData)
    );
}

#[test]
fn all_control_codes_round_trip() {
    let mut i = Input::new();
    for &k in Key::ALL {
        i.push(Event::press(k));
    }
    for &b in MouseButton::ALL {
        i.push(Event::press(b));
    }
    for &b in GamepadButton::ALL {
        i.push(Event::press((u8::MAX, b)));
    }
    for &axis in Axis::ALL {
        i.push(Event::Axis {
            id: 255,
            axis,
            value: 0.5,
        });
    }
    i.advance(0.0);
    let mut log = Recording::default();
    log.capture(&i);
    assert_eq!(
        Recording::from_bytes(&log.to_bytes().unwrap()).unwrap(),
        log
    );
}

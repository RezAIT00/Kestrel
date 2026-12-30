use glam::{Vec2, vec2};
use kestrel_input::*;

fn tick(input: &mut Input, dt: f32, events: impl IntoIterator<Item = Event>) {
    for event in events {
        assert!(input.push(event));
    }
    input.advance(dt);
}

fn touch(id: u64, phase: TouchPhase, position: Vec2) -> Event {
    Event::Touch {
        id,
        phase,
        position,
    }
}

#[test]
fn queue_keeps_short_presses_and_deduplicates_repeat() {
    let mut i = Input::new();
    i.bind("fire", Key::F).bind("fire", MouseButton::Left);
    i.push(Event::press(Key::F));
    assert!(!i.down(Key::F));
    tick(
        &mut i,
        0.01,
        [
            Event::press(Key::F),
            Event::press(MouseButton::Left),
            Event::release(Key::F),
            Event::release(Key::F),
        ],
    );
    assert_eq!(
        i.pressed_buttons(),
        &[Key::F.into(), MouseButton::Left.into()]
    );
    assert_eq!(i.released_buttons(), &[Key::F.into()]);
    assert!(i.action("fire").pressed && !i.action("fire").released);
    assert!(i.consume("fire", 0.0));
    assert!(!i.consume("fire", 0.0));
    tick(
        &mut i,
        0.01,
        [
            Event::release(MouseButton::Left),
            Event::press(Key::F),
            Event::release(Key::F),
        ],
    );
    assert!(i.pressed(Key::F) && i.released(Key::F) && !i.down(Key::F));
    assert!(i.action("fire").pressed && i.action("fire").released);
    i.advance(0.01);
    assert_eq!(i.action("fire"), ActionState::default());
    assert!(i.pressed_buttons().is_empty() && i.released_buttons().is_empty());
}

#[test]
fn pointer_text_and_focus_reset() {
    let mut i = Input::new();
    i.bind("jump", Key::Space);
    tick(
        &mut i,
        0.01,
        [
            Event::MouseMoved(vec2(40., 60.)),
            Event::MouseMoved(vec2(55., 63.)),
            Event::MouseMoved(vec2(56., 61.)),
            Event::RawMotion(Vec2::X),
            Event::RawMotion(Vec2::Y),
            Event::Wheel(vec2(-1., 3.)),
            Event::Wheel(vec2(2., -1.)),
            Event::Character('é'),
            Event::Character('猫'),
            Event::press(Key::Space),
            Event::press(MouseButton::Right),
            Event::press((2, GamepadButton::North)),
            touch(1, TouchPhase::Started, Vec2::ONE),
        ],
    );
    assert_eq!(i.mouse_position(), vec2(56., 61.));
    assert_eq!(i.mouse_delta(), vec2(16., 1.));
    assert_eq!(i.raw_mouse_delta(), Vec2::ONE);
    assert_eq!(i.wheel(), vec2(1., 2.));
    assert_eq!(i.text(), "é猫");
    tick(
        &mut i,
        0.5,
        [
            Event::Focus(false),
            Event::press(Key::A),
            Event::RawMotion(Vec2::ONE),
        ],
    );
    assert!(!i.focused());
    assert!(i.released(Key::Space) && i.released(MouseButton::Right));
    assert!(i.released((2, GamepadButton::North)));
    assert!(i.action("jump").released && !i.consume("jump", 1.0));
    assert_eq!(i.text(), "");
    assert_eq!(i.raw_mouse_delta(), Vec2::ZERO);
    assert_eq!(i.wheel(), Vec2::ZERO);
    assert!(i.gestures().is_empty() && i.touches().len() == 0);
    assert_eq!(i.held_buttons().count(), 0);
    tick(
        &mut i,
        0.01,
        [Event::Focus(true), Event::MouseMoved(vec2(5., 2.))],
    );
    assert!(i.focused());
    assert_eq!(i.mouse_delta(), Vec2::ZERO);
}

#[test]
fn chords_require_real_overlap_and_rebinding_uses_held_keys() {
    let mut i = Input::new();
    i.bind("save", Binding::chord([Key::LeftControl, Key::S]));
    i.bind("empty", Binding::Chord(vec![]));
    tick(
        &mut i,
        0.,
        [
            Event::press(Key::LeftControl),
            Event::release(Key::LeftControl),
            Event::press(Key::S),
        ],
    );
    assert!(!i.action("save").pressed && !i.action("empty").down);
    tick(
        &mut i,
        0.,
        [
            Event::press(Key::LeftControl),
            Event::release(Key::LeftControl),
        ],
    );
    assert!(i.action("save").pressed && i.action("save").released);
    i.rebind("save", Key::S);
    i.advance(0.);
    assert!(i.action("save").pressed && i.action("save").down);
    assert!(i.consume("save", 1.) && !i.consume("save", 1.));
    i.context_mut().unbind("save");
    i.advance(0.);
    assert!(i.action("save").released);
    i.advance(0.);
    assert_eq!(i.action("save"), ActionState::default());
}

#[test]
fn stacked_contexts_override_and_block() {
    let mut i = Input::new();
    i.bind("use", Key::E).bind("jump", Key::Space);
    tick(
        &mut i,
        0.01,
        [Event::press(Key::E), Event::press(Key::Space)],
    );
    let mut menu = Context::new("menu");
    menu.bind("use", Key::Enter);
    i.push_context(menu);
    i.advance(0.01);
    assert!(i.action("use").released && !i.consume("use", 1.0));
    assert!(i.action("jump").down && i.consume("jump", 1.0));
    i.push_context(Context::new("pause").modal());
    tick(&mut i, 0.01, [Event::press(Key::Enter)]);
    assert!(i.action("jump").released && !i.action("use").down);
    assert_eq!(i.pop_context().unwrap().name, "pause");
    i.advance(0.01);
    assert!(i.action("jump").pressed && i.action("use").pressed);
    i.pop_context();
    tick(&mut i, 0.01, [Event::release(Key::E)]);
    assert!(i.action("use").released && !i.consume("use", 1.0));
    assert!(i.pop_context().is_none());
}

#[test]
fn replacing_a_context_at_the_same_depth_discards_its_buffer() {
    let mut input = Input::new();
    for name in ["inventory", "crafting"] {
        let mut context = Context::new(name);
        context.bind("ok", Key::Enter);
        input.pop_context();
        input.push_context(context);
        if name == "inventory" {
            tick(
                &mut input,
                0.1,
                [Event::press(Key::Enter), Event::release(Key::Enter)],
            );
            assert!(input.action("ok").pressed);
        } else {
            input.advance(0.1);
            assert!(!input.consume("ok", 0.5));
        }
    }
}

#[test]
fn gesture_thresholds_reject_invalid_values_and_apply_atomically() {
    let mut input = Input::new();
    let config = GestureConfig {
        long_press_seconds: 0.1,
        ..GestureConfig::default()
    };
    assert!(input.set_gesture_config(config));
    for slop in [-0.1, f32::INFINITY, f32::NAN] {
        assert!(!input.set_gesture_config(GestureConfig { slop, ..config }));
    }
    assert_eq!(input.gesture_config(), &config);
    tick(&mut input, 0., [touch(0, TouchPhase::Started, Vec2::ZERO)]);
    input.advance(0.1);
    assert!(matches!(input.gestures(), [Gesture::LongPress { .. }]));
}

#[test]
fn buffering_respects_frame_boundaries_time_and_capacity() {
    let mut i = Input::new();
    i.bind("jump", Key::J);
    let tap = [Event::press(Key::J), Event::release(Key::J)];
    tick(&mut i, 0., tap.into_iter().cycle().take(4));
    i.advance(0.);
    assert!(!i.consume("jump", 0.0));
    i.advance(0.125);
    assert!(!i.consume("jump", -0.01) && !i.consume("jump", f32::NAN));
    assert!(i.consume("jump", 0.125));
    i.advance(0.01);
    assert!(!i.consume("jump", 0.125));
    tick(&mut i, 0., tap.into_iter().cycle().take(100));
    assert_eq!((0..50).filter(|_| i.consume("jump", 1.0)).count(), 32);
    tick(&mut i, 0., tap);
    i.clear_buffer();
    assert!(!i.consume("jump", 1.0));
}

#[test]
fn scalar_and_radial_dead_zones_are_continuous_and_bounded() {
    for (inner, outer) in [
        (-0.1, 1.),
        (0.2, 0.2),
        (0.3, 0.1),
        (0., 1.1),
        (f32::NAN, 1.),
    ] {
        assert!(DeadZone::new(inner, outer).is_err());
    }
    let z = DeadZone::new(0.25, 0.75).unwrap();
    assert_eq!(z.apply(0.25), 0.);
    assert_eq!(z.apply(-0.5), -0.5);
    assert_eq!(z.apply(3.), 1.);
    assert_eq!(z.apply(f32::NAN), 0.);
    assert_eq!(z.radial(Vec2::splat(0.1)), Vec2::ZERO);
    assert_eq!(z.radial(Vec2::ZERO), Vec2::ZERO);
    assert!(z.radial(Vec2::ONE).abs_diff_eq(Vec2::ONE.normalize(), 1e-6));
    assert!(z.radial(vec2(0.3, 0.4)).abs_diff_eq(vec2(0.3, 0.4), 1e-6));
}

#[test]
fn axes_compete_by_magnitude_and_disconnect_releases_all_controls() {
    let mut i = Input::new();
    i.bind("move", Binding::digital_axis(Key::A, Key::D))
        .bind(
            "move",
            Binding::Axis {
                id: 1,
                axis: Axis::LeftX,
                zone: DeadZone::NONE,
            },
        )
        .bind(
            "left",
            Binding::AxisButton {
                id: 1,
                axis: Axis::LeftX,
                threshold: -0.5,
            },
        )
        .bind("fire", (1, GamepadButton::South));
    let mut pad = GamepadState::default();
    pad.set_axis(Axis::LeftX, -0.75);
    pad.set_button(GamepadButton::South, true);
    pad.set_axis(Axis::LeftTrigger, -1.);
    pad.set_axis(Axis::RightTrigger, 2.);
    assert_eq!(pad.axis(Axis::LeftTrigger), 0.);
    assert_eq!(pad.axis(Axis::RightTrigger), 1.);
    tick(
        &mut i,
        0.,
        [
            Event::Gamepad {
                id: 1,
                state: Some(pad),
            },
            Event::press(Key::D),
        ],
    );
    assert_eq!(i.action("move").value, 1.);
    assert!(i.action("left").down && i.action("fire").pressed);
    tick(&mut i, 0., [Event::press(Key::A)]);
    assert_eq!(i.action("move").value, -0.75);
    let south = GamepadButton::South;
    tick(
        &mut i,
        0.,
        [
            Event::press((2, south)),
            Event::Gamepad { id: 1, state: None },
        ],
    );
    assert!(i.gamepad(1).is_none() && i.down((2, south)) && i.released((1, south)));
    assert_eq!(i.gamepads().count(), 1);
    assert_eq!(i.axis(1, Axis::LeftX), 0.);
    assert!(i.action("move").released && i.action("left").released && i.action("fire").released);
}

#[test]
fn atomic_pad_samples_do_not_create_transient_chords() {
    let mut i = Input::new();
    let (a, b) = (GamepadButton::South, GamepadButton::North);
    i.bind("combo", Binding::chord([(0, a), (0, b)]));
    tick(&mut i, 0., [Event::press((0, b))]);
    let mut state = GamepadState::default();
    state.set_button(a, true);
    tick(
        &mut i,
        0.,
        [Event::Gamepad {
            id: 0,
            state: Some(state),
        }],
    );
    assert!(!i.action("combo").pressed);
    assert!(i.pressed((0, a)) && i.released((0, b)));
}

#[test]
fn gestures_use_simulation_time_and_cancel_safely() {
    use TouchPhase::*;
    let mut i = Input::new();
    i.bind("select", GestureKind::Tap)
        .bind("hold", GestureKind::LongPress);
    let p = Vec2::ONE;
    tick(&mut i, 0.0, [touch(1, Started, p), touch(1, Ended, p)]);
    assert!(matches!(i.gestures(), [Gesture::Tap { .. }]));
    assert!(i.action("select").pressed && i.action("select").released);
    tick(&mut i, 0.2, [touch(2, Started, p), touch(2, Ended, p)]);
    assert!(matches!(
        i.gestures(),
        [Gesture::Tap { .. }, Gesture::DoubleTap { .. }]
    ));
    tick(&mut i, 0.1, [touch(1, Started, p)]);
    i.advance(0.5);
    assert!(i.action("hold").pressed);
    assert_eq!(i.touch(1).unwrap().held_seconds, 0.5);
    i.advance(0.5);
    assert!(i.gestures().is_empty());
    tick(&mut i, 0.1, [touch(1, Ended, p), touch(4, Started, p)]);
    tick(&mut i, 0.5, [touch(4, Cancelled, p), touch(4, Ended, p)]);
    assert!(i.gestures().is_empty() && i.touches().len() == 0);
}

#[test]
fn pans_swipes_and_two_finger_transforms() {
    use TouchPhase::*;
    let mut i = Input::new();
    let p = Vec2::ZERO;
    let end = vec2(50., 0.);
    tick(&mut i, 0., [touch(1, Started, p), touch(1, Moved, end)]);
    assert_eq!(i.touch(1).unwrap().delta, end);
    assert!(matches!(i.gestures(), [Gesture::Pan { .. }]));
    tick(&mut i, 0.1, [touch(1, Ended, end)]);
    assert_eq!(
        i.gestures(),
        &[Gesture::Swipe {
            id: 1,
            displacement: end,
            seconds: 0.1
        }]
    );
    tick(
        &mut i,
        0.1,
        [
            touch(1, Started, p),
            touch(2, Started, Vec2::X),
            touch(2, Moved, Vec2::Y * 2.),
            touch(1, Ended, p),
            touch(2, Ended, Vec2::Y * 2.),
        ],
    );
    let [
        Gesture::Pinch {
            center,
            delta,
            scale,
            rotation,
        },
    ] = i.gestures()
    else {
        panic!("expected just a pinch")
    };
    assert_eq!(*center, Vec2::Y);
    assert_eq!(*delta, vec2(-0.5, 1.));
    assert_eq!(*scale, 2.);
    assert!((*rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    tick(
        &mut i,
        0.,
        [
            touch(1, Started, p),
            touch(2, Started, p),
            touch(2, Moved, Vec2::Y),
        ],
    );
    assert!(i.gestures().is_empty());
}

#[test]
fn non_finite_events_and_invalid_dt_are_sanitized() {
    let mut i = Input::new();
    assert!(!i.push(Event::MouseMoved(Vec2::NAN)));
    assert!(!i.push(Event::Axis {
        id: 0,
        axis: Axis::RightX,
        value: f32::INFINITY
    }));
    assert!(!i.push(touch(1, TouchPhase::Started, vec2(f32::NAN, 0.))));
    i.advance(f32::NAN);
    assert!(i.frame().events().is_empty());
    assert_eq!(i.frame().dt(), 0.);
    i.advance(-3.);
    assert_eq!(i.frame().dt(), 0.);
}

#[cfg(feature = "miniquad")]
#[test]
fn miniquad_callbacks_preserve_text_motion_and_physical_edges() {
    use miniquad as mq;
    let mut i = Input::new();
    let mods = mq::KeyMods::default();
    i.key_down_event(mq::KeyCode::W, mods, false);
    i.key_down_event(mq::KeyCode::W, mods, true);
    i.char_event('w', mods, false);
    i.char_event('w', mods, true);
    i.mouse_motion_event(5., 5.);
    i.mouse_button_down_event(mq::MouseButton::Left, 8., 9.);
    i.mouse_button_up_event(mq::MouseButton::Left, 10., 11.);
    i.mouse_wheel_event(2., -1.);
    i.raw_mouse_motion(4., 4.);
    i.touch_event(mq::TouchPhase::Started, 55, 7., 9.);
    i.advance(0.1);
    assert_eq!(
        i.pressed_buttons(),
        &[Button::Key(Key::W), Button::Mouse(MouseButton::Left)]
    );
    assert!(i.released(MouseButton::Left));
    assert_eq!(i.text(), "ww");
    assert_eq!(i.mouse_delta(), vec2(5., 6.));
    assert_eq!(i.raw_mouse_delta(), Vec2::splat(4.));
    assert_eq!(i.wheel(), vec2(2., -1.));
    assert_eq!(i.touch(55).unwrap().position, vec2(7., 9.));
    i.key_up_event(mq::KeyCode::W, mods);
    i.window_minimized_event();
    i.window_restored_event();
    i.advance(0.1);
    assert!(i.released(Key::W) && i.focused() && i.touches().len() == 0);
}

use glam::{Quat, Vec2, Vec3, Vec4};
use kestrel_animation::*;

fn names(step: Step<'_>) -> Vec<&str> {
    step.events().map(|e| e.name.as_str()).collect()
}

fn timeline() -> Timeline {
    Timeline::new(1.0)
        .unwrap()
        .with_markers(vec![
            Marker::new(1.0, "finish"),
            Marker::new(0.25, "a"),
            Marker::new(0.0, "start"),
            Marker::new(0.75, "b"),
            Marker::new(0.25, "c"),
        ])
        .unwrap()
}

#[test]
fn key_validation_and_boundary_sampling() {
    assert!(Track::<f32>::new(vec![]).is_err());
    for bad_time in [f32::NAN, -1.0, f32::INFINITY, 0.0, 0.25] {
        assert_eq!(
            Track::new(vec![Keyframe::new(0.25, 0.0), Keyframe::new(bad_time, 1.0)]),
            Err(AnimationError::InvalidKey(1))
        );
    }
    assert!(Track::new(vec![Keyframe::new(0.0, Vec2::NAN)]).is_err());
    assert!(
        Track::new(vec![Keyframe::new(
            0.0,
            Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)
        )])
        .is_err()
    );
    let track = Track::new(vec![
        Keyframe::new(1.0, 4.0).with_ease(Ease::Hold),
        Keyframe::new(2.0, 2.0).with_ease(Ease::QuadIn),
        Keyframe::new(4.0, 6.0),
    ])
    .unwrap();
    for (t, value) in [
        (-4.0, 4.0),
        (1.999, 4.0),
        (2.0, 2.0),
        (3.0, 3.0),
        (5.0, 6.0),
    ] {
        assert_eq!(track.sample(t), Ok(value));
    }
    assert_eq!(track.sample(f32::NAN), Err(AnimationError::InvalidTime));
}

#[test]
fn cursor_handles_local_steps_seeks_reversals_and_different_tracks() {
    let make = |n| {
        Track::new(
            (0..n)
                .map(|i| Keyframe::new(i as f32, Vec3::X * i as f32))
                .collect(),
        )
        .unwrap()
    };
    let mut cursor = TrackCursor::default();
    for n in [256, 1, 7, 1024, 2] {
        let track = make(n);
        let times = (0..n * 3).chain((0..n * 3).rev()).map(|i| i as f32 / 3.0);
        for t in times.chain([0.25, 10.5, 5.0, 200.25, 0.5, 100.75]) {
            let expected = Vec3::X * t.min(n as f32 - 1.0);
            assert!(
                track
                    .sample_cached(t, &mut cursor)
                    .unwrap()
                    .abs_diff_eq(expected, 0.0001)
            );
        }
    }
}

#[test]
fn unit_quaternions_take_short_arc_and_antipodes_hold() {
    let a = Quat::from_rotation_z(1.0);
    let b = Quat::from_rotation_z(2.0);
    for end in [-b, b, -a] {
        let keys = Track::new(vec![Keyframe::new(0.0, a), Keyframe::new(1.0, end)]).unwrap();
        let half = keys.sample(0.5).unwrap();
        assert!(half.is_normalized());
        let expected = if end == -a {
            a
        } else {
            Quat::from_rotation_z(1.5)
        };
        assert!(half.dot(expected).abs() > 0.99999);
    }
}

#[test]
fn ease_endpoints_and_tween_completion() {
    use Ease::*;
    for ease in [
        Hold,
        Linear,
        QuadIn,
        QuadOut,
        QuadInOut,
        CubicIn,
        CubicOut,
        CubicInOut,
        SmoothStep,
        SmootherStep,
        SineInOut,
    ] {
        assert_eq!(ease.apply(-1.0), 0.0);
        assert_eq!(ease.apply(2.0), 1.0);
        let mut prev = 0.0;
        for i in 0..=100 {
            let value = ease.apply(i as f32 * 0.01);
            assert!((0.0..=1.0).contains(&value) && value >= prev);
            prev = value;
        }
    }
    let mut tween = Tween::new(Vec4::ZERO, Vec4::ONE, 1.0, QuadIn).unwrap();
    assert_eq!(tween.advance(0.5), Ok(Vec4::splat(0.25)));
    assert_eq!(tween.advance(2.0), Ok(Vec4::ONE));
    assert!(tween.is_finished());
    assert_eq!(tween.advance(-0.5), Ok(Vec4::splat(0.25)));
    assert!(tween.advance(f32::NAN).is_err());
    assert_eq!(tween.value(), Vec4::splat(0.25));
    tween.reset();
    assert_eq!(tween.value(), Vec4::ZERO);
    assert_eq!(Tween::new(1.0, 2.0, 0.0, Hold).unwrap().value(), 2.0);
    assert!(Tween::new(1.0, 2.0, -1.0, Hold).is_err());
    assert!(Tween::new(1.0, f32::INFINITY, 1.0, Hold).is_err());
}

#[test]
fn once_events_include_arrival_and_exclude_departure() {
    let timeline = timeline();
    let mut p = timeline.play(Playback::Once);
    assert!(names(p.advance(-1.0).unwrap()).is_empty());
    let first = p.advance(0.25).unwrap();
    assert_eq!(names(p.advance(0.5).unwrap()), ["b"]);
    assert_eq!(names(first), ["a", "c"]);
    assert_eq!(names(p.advance(2.0).unwrap()), ["finish"]);
    assert!(p.is_finished());
    assert!(names(p.advance(1.0).unwrap()).is_empty());
    assert_eq!(names(p.advance(-2.0).unwrap()), ["b", "c", "a", "start"]);
    assert!(!p.is_finished());
}

#[test]
fn loops_emit_both_seam_markers_in_travel_order() {
    let timeline = timeline();
    let mut p = timeline.play(Playback::Loop);
    let step = p.advance(2.25).unwrap();
    assert_eq!(step.cycles(), 2);
    assert_eq!(step.previous_time(), 0.0);
    assert_eq!(step.time(), 0.25);
    assert_eq!(
        names(step),
        [
            "a", "c", "b", "finish", "start", "a", "c", "b", "finish", "start", "a", "c"
        ]
    );
    assert_eq!(names(p.advance(-0.25).unwrap()), ["start", "finish"]);
    let step = p.advance(-1.25).unwrap();
    assert_eq!(step.cycles(), -2);
    assert_eq!(names(step), ["b", "c", "a", "start", "finish", "b"]);
    p.seek(-0.25).unwrap();
    assert_eq!(p.time(), 0.75);
    assert_eq!(names(p.advance(0.25).unwrap()), ["finish", "start"]);
    assert!(names(p.advance(0.0).unwrap()).is_empty());
}

#[test]
fn ping_pong_does_not_duplicate_turnarounds() {
    let timeline = timeline();
    let mut p = timeline.play(Playback::PingPong);
    assert_eq!(names(p.advance(1.0).unwrap()), ["a", "c", "b", "finish"]);
    let step = p.advance(0.25).unwrap();
    assert_eq!(step.time(), 0.75);
    assert_eq!(names(step), ["b"]);
    assert_eq!(names(p.advance(0.75).unwrap()), ["c", "a", "start"]);
    let reverse = p.advance(-2.0).unwrap();
    assert_eq!(reverse.cycles(), -1);
    assert_eq!(
        names(reverse),
        ["a", "c", "b", "finish", "b", "c", "a", "start"]
    );
    assert_eq!(p.time(), 0.0);
}

#[test]
fn huge_traversals_are_lazy_and_invalid_steps_are_atomic() {
    let timeline = timeline();
    let mut p = timeline.play(Playback::Loop);
    let large = p.advance(1_000_000_000.0).unwrap();
    assert_eq!(large.events().take(11).count(), 11);
    p.seek(0.25).unwrap();
    assert_eq!(
        p.advance(f32::MAX).unwrap_err(),
        AnimationError::StepTooLarge
    );
    assert_eq!(
        p.advance(f32::NAN).unwrap_err(),
        AnimationError::InvalidTime
    );
    assert!(p.seek(f32::INFINITY).is_err());
    assert_eq!(p.time(), 0.25);
    let empty = Timeline::new(1.0).unwrap();
    assert_eq!(
        empty
            .play(Playback::PingPong)
            .advance(-1000.0)
            .unwrap()
            .events()
            .count(),
        0
    );
    for t in [-1.0, 0.0, f32::NAN, f32::INFINITY] {
        assert!(Timeline::new(t).is_err());
    }
    for t in [-1.0, 1.01, f32::NAN] {
        assert!(
            Timeline::new(1.0)
                .unwrap()
                .with_markers(vec![Marker::new(t, "bad")])
                .is_err()
        );
    }
}

#[test]
fn sprite_variable_durations_reverse_and_seek() {
    let clip = SpriteClip::new(vec![
        SpriteFrame::new(3, 0.25),
        SpriteFrame::new(42, 0.50),
        SpriteFrame::new(3, 0.25),
    ])
    .unwrap()
    .with_markers(vec![Marker::new(0.25, "on")])
    .unwrap();
    let mut p = clip.play(Playback::Once);
    assert_eq!(p.frame(), 3);
    assert_eq!(names(p.advance(0.25).unwrap()), ["on"]);
    assert_eq!(p.frame(), 42);
    p.advance(0.125).unwrap();
    assert_eq!(p.frame(), 42);
    p.advance(1.0).unwrap();
    assert!(p.is_finished());
    assert_eq!(p.frame(), 3);
    p.advance(-0.5).unwrap();
    assert_eq!(p.frame(), 42);
    p.seek(-2.0).unwrap();
    assert_eq!(p.frame(), 3);
    let uniform = SpriteClip::uniform(8..12, 4.0).unwrap();
    assert_eq!(uniform.sample(0.5), Ok(10));
    assert_eq!(uniform.sample(1.0), Ok(11));
    let mut looping = uniform.play(Playback::Loop);
    looping.advance(1.0).unwrap();
    assert_eq!(looping.frame(), 8);
    assert!(SpriteClip::new(vec![]).is_err());
    assert!(SpriteClip::uniform([0, 1], 0.0).is_err());
    assert!(SpriteClip::new(vec![SpriteFrame::new(1, f32::NAN)]).is_err());
    assert!(SpriteClip::new(vec![SpriteFrame::new(1, 1.0), SpriteFrame::new(2, 1e-20)]).is_err());
}

#[test]
fn marker_boundaries_agree_with_the_visible_sample_time() {
    let timeline = Timeline::new(0.3)
        .unwrap()
        .with_markers(vec![Marker::new(0.3, "end")])
        .unwrap();
    for mode in [Playback::Once, Playback::Loop, Playback::PingPong] {
        let mut p = timeline.play(mode);
        p.advance(0.1).unwrap();
        let end = p.advance(0.2).unwrap();
        assert_eq!(names(end), ["end"]);
        assert_eq!(p.is_finished(), mode == Playback::Once);
        assert_eq!(end.time(), if mode == Playback::Loop { 0.0 } else { 0.3 });
        assert!(names(p.advance(0.01).unwrap()).is_empty());
    }
    let mut tween = Tween::new(0.0, 1.0, 0.3, Ease::Hold).unwrap();
    tween.advance(0.1).unwrap();
    assert_eq!(tween.advance(0.2), Ok(1.0));
    assert!(tween.is_finished());
    let uniform = SpriteClip::uniform(0..10, 10.0).unwrap();
    assert_eq!(uniform.sample(0.9), Ok(9));
}

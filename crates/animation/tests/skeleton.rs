use std::f32::consts::FRAC_PI_2;

use glam::{Mat4, Quat, Vec3};
use kestrel_animation::*;

fn joint(name: &str, parent: Option<usize>, offset: Vec3) -> Joint {
    Joint::new(name, parent, Transform::from_translation(offset))
}

fn rig() -> Skeleton {
    Skeleton::new(vec![
        joint("root", None, Vec3::ZERO),
        joint("middle", Some(0), Vec3::X),
        joint("tip", Some(1), Vec3::X),
    ])
    .unwrap()
}

fn close(actual: Vec3, expected: Vec3) {
    assert!(
        actual.abs_diff_eq(expected, 0.0001),
        "got {actual:?}, expected {expected:?}"
    );
}

fn linear<T: Interpolate>(a: T, b: T) -> Track<T> {
    Track::new(vec![Keyframe::new(0.0, a), Keyframe::new(1.0, b)]).unwrap()
}

fn walk(start: f32, end: f32) -> Clip {
    Clip::new(
        1.0,
        vec![JointTrack {
            translation: Some(linear(Vec3::X * start, Vec3::X * end)),
            ..JointTrack::new(0)
        }],
    )
    .unwrap()
}

#[test]
fn unordered_hierarchy_with_multiple_roots_and_shear() {
    let mut branch = joint("child", Some(2), Vec3::X);
    branch.rest.rotation = Quat::from_rotation_z(0.7);
    let mut base = joint("root", None, Vec3::Y);
    base.rest.scale = Vec3::new(2.0, 3.0, 1.0);
    let rig = Skeleton::new(vec![
        branch,
        joint("other", None, -Vec3::Y),
        base,
        joint("tip", Some(0), Vec3::Y),
    ])
    .unwrap();
    assert_eq!(rig.joint_index("root"), Some(2));
    let mut matrices = vec![Mat4::ZERO; rig.len()];
    let mut pose = rig.rest_pose();
    rig.skinning_matrices(&pose, &mut matrices).unwrap();
    assert!(
        matrices
            .iter()
            .all(|m| m.abs_diff_eq(Mat4::IDENTITY, 0.0001))
    );
    pose[2].translation += Vec3::Z;
    rig.global_matrices(&pose, &mut matrices).unwrap();
    assert_eq!(
        matrices[3],
        pose[2].matrix() * pose[0].matrix() * pose[3].matrix()
    );
    rig.skinning_matrices(&pose, &mut matrices).unwrap();
    assert!(matrices[3].abs_diff_eq(Mat4::from_translation(Vec3::Z), 0.0001));
    assert_eq!(matrices[1], Mat4::IDENTITY);
}

#[test]
fn supplied_inverse_binds_and_buffer_checks() {
    let joints = vec![joint("root", None, Vec3::X)];
    let custom =
        Skeleton::with_inverse_bind(joints.clone(), vec![Mat4::from_translation(Vec3::Y)]).unwrap();
    let mut output = [Mat4::IDENTITY];
    custom
        .skinning_matrices(&custom.rest_pose(), &mut output)
        .unwrap();
    close(output[0].transform_point3(Vec3::ZERO), Vec3::X + Vec3::Y);
    assert!(Skeleton::with_inverse_bind(joints.clone(), vec![Mat4::ZERO]).is_err());
    assert!(Skeleton::with_inverse_bind(joints, vec![]).is_err());
    assert!(custom.global_matrices(&[], &mut output).is_err());
    assert!(
        custom
            .skinning_matrices(&custom.rest_pose(), &mut [])
            .is_err()
    );
    let mut invalid = custom.rest_pose();
    invalid[0].rotation = Quat::NAN;
    assert_eq!(
        custom.global_matrices(&invalid, &mut output),
        Err(AnimationError::InvalidValue)
    );
}

#[test]
fn rejects_invalid_hierarchies_and_handles_deep_chains_without_recursion() {
    assert!(Skeleton::new(vec![]).is_err());
    for parent in [0, 2] {
        assert!(Skeleton::new(vec![joint("", Some(parent), Vec3::ZERO)]).is_err());
    }
    assert!(matches!(
        Skeleton::new(vec![
            joint("", Some(1), Vec3::ZERO),
            joint("", Some(0), Vec3::ZERO)
        ]),
        Err(AnimationError::CyclicHierarchy(_))
    ));
    let mut singular = joint("bad", None, Vec3::X);
    singular.rest.scale.x = 0.0;
    assert!(matches!(
        Skeleton::new(vec![singular]),
        Err(AnimationError::InvalidBind(0))
    ));
    let n = 10_000;
    let tree = Skeleton::new(
        (0..n)
            .map(|i| joint("", (i + 1 < n).then_some(i + 1), Vec3::X))
            .collect(),
    )
    .unwrap();
    close(
        tree.inverse_bind()[0].transform_point3(Vec3::ZERO),
        -Vec3::X * n as f32,
    );
}

#[test]
fn sparse_channels_restore_unanimated_joints_and_bind_components() {
    let skeleton = rig();
    let clip = Clip::new(
        1.0,
        vec![
            JointTrack {
                rotation: Some(linear(Quat::IDENTITY, Quat::from_rotation_z(FRAC_PI_2))),
                ..JointTrack::new(1)
            },
            JointTrack {
                scale: Some(linear(Vec3::ONE, Vec3::splat(2.0))),
                ..JointTrack::new(0)
            },
        ],
    )
    .unwrap();
    let mut pose = vec![Transform::from_translation(Vec3::splat(123.0)); 3];
    clip.sample_into(&skeleton, 2.0, &mut pose).unwrap();
    close(pose[1].translation, Vec3::X);
    assert_eq!(pose[2], skeleton.joints()[2].rest);
    let mut matrices = [Mat4::ZERO; 3];
    skeleton.global_matrices(&pose, &mut matrices).unwrap();
    close(
        matrices[2].transform_point3(Vec3::ZERO),
        Vec3::new(2.0, 2.0, 0.0),
    );
    let mut player = Animator::new(&skeleton, &clip, Playback::Loop).unwrap();
    let pointer = player.pose().as_ptr();
    for delta in [0.5, 0.75, -0.25, 2.125, -1.0] {
        player.pose_mut()[2].translation = Vec3::splat(100.0);
        player.advance(delta).unwrap();
        clip.sample_into(&skeleton, player.time(), &mut pose)
            .unwrap();
        assert_eq!(player.pose(), pose);
        assert_eq!(pointer, player.pose().as_ptr());
    }
}

#[test]
fn invalid_clips_fail_before_playback() {
    assert!(matches!(
        Clip::new(1.0, vec![JointTrack::new(0), JointTrack::new(0)]),
        Err(AnimationError::DuplicateTrack(0))
    ));
    let long = JointTrack {
        translation: Some(linear(Vec3::ZERO, Vec3::X)),
        ..JointTrack::new(1)
    };
    assert!(matches!(
        Clip::new(0.9, vec![long]),
        Err(AnimationError::TrackTooLong(1))
    ));
    let bad = Clip::new(1.0, vec![JointTrack::new(3)]).unwrap();
    let skeleton = rig();
    assert_eq!(
        bad.validate(&skeleton),
        Err(AnimationError::InvalidJoint(3))
    );
    let good = walk(0.0, 1.0);
    let mut player = Animator::new(&skeleton, &good, Playback::Once).unwrap();
    assert!(
        player
            .crossfade(&bad, Playback::Loop, 0.5, Ease::Linear)
            .is_err()
    );
    assert!(
        player
            .crossfade(&good, Playback::Once, f32::NAN, Ease::Linear)
            .is_err()
    );
    assert!(!player.is_fading());
    assert!(player.advance(f32::NAN).is_err());
    assert_eq!(player.time(), 0.0);
}

#[test]
fn crossfade_advances_both_clips_and_can_be_interrupted_without_jumps() {
    let skeleton = rig();
    let a = walk(0.0, 4.0)
        .with_markers(vec![Marker::new(0.75, "source")])
        .unwrap();
    let b = walk(10.0, 14.0)
        .with_markers(vec![Marker::new(0.5, "target")])
        .unwrap();
    let c = walk(20.0, 20.0);
    let mut player = Animator::new(&skeleton, &a, Playback::Once).unwrap();
    player.advance(0.25).unwrap();
    player
        .crossfade(&b, Playback::Once, 1.0, Ease::Linear)
        .unwrap();
    let step = player.advance(0.5).unwrap();
    assert_eq!(
        step.events().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["target"]
    );
    close(player.pose()[0].translation, Vec3::X * 7.5);
    player
        .crossfade(&c, Playback::Once, 1.0, Ease::QuadIn)
        .unwrap();
    player.advance(0.0).unwrap();
    close(player.pose()[0].translation, Vec3::X * 7.5);
    player.advance(0.5).unwrap();
    close(player.pose()[0].translation, Vec3::X * 10.625);
    assert!(player.is_fading());
    player.advance(0.5).unwrap();
    close(player.pose()[0].translation, Vec3::X * 20.0);
    assert!(player.is_finished());
    player
        .crossfade(&a, Playback::Once, 0.0, Ease::Hold)
        .unwrap();
    close(player.pose()[0].translation, Vec3::ZERO);
    player
        .crossfade(&b, Playback::Once, 2.0, Ease::Linear)
        .unwrap();
    player.seek(1.0).unwrap();
    assert!(!player.is_fading());
    close(player.pose()[0].translation, Vec3::X * 14.0);
}

#[test]
fn masks_override_and_additive_layers_relative_to_rest() {
    let mut joints = rig().joints().to_vec();
    joints[1].rest.rotation = Quat::from_rotation_y(0.5);
    let skeleton = Skeleton::new(joints).unwrap();
    let mut layer = skeleton.rest_pose();
    layer[0].translation = Vec3::Z;
    layer[1].translation += Vec3::Y;
    layer[1].rotation *= Quat::from_rotation_x(1.0);
    layer[1].scale = Vec3::splat(2.0);
    let mut pose = skeleton.rest_pose();
    pose[1].rotation = Quat::IDENTITY;
    skeleton
        .blend_layer(
            &mut pose,
            &layer,
            LayerMode::Additive,
            1.0,
            Some(&[0.0, 0.5, 1.0]),
        )
        .unwrap();
    close(pose[0].translation, Vec3::ZERO);
    close(pose[1].translation, Vec3::X + Vec3::Y * 0.5);
    close(pose[1].scale, Vec3::splat(1.5));
    assert!(pose[1].rotation.dot(Quat::from_rotation_x(0.5)).abs() > 0.99999);
    skeleton
        .blend_layer(&mut pose, &layer, LayerMode::Override, 1.0, None)
        .unwrap();
    assert_eq!(pose, layer);
    for mask in [&[1.0, 1.0, f32::NAN][..], &[0.0], &[1.01; 3]] {
        assert!(
            skeleton
                .blend_layer(
                    &mut pose,
                    &skeleton.rest_pose(),
                    LayerMode::Override,
                    1.0,
                    Some(mask)
                )
                .is_err()
        );
        assert_eq!(pose, layer);
    }
}

#[test]
fn translational_motion_is_seamless_in_both_directions_and_strippable() {
    let skeleton = rig();
    let clip = walk(5.0, 8.0);
    let mut player = Animator::new(&skeleton, &clip, Playback::Loop).unwrap();
    player.seek(0.75).unwrap();
    for dt in [0.5, 2.75, -3.0, -0.25, 0.0, 100_000.0] {
        let step = player.advance(dt).unwrap();
        let motion = clip.root_motion(&skeleton, 0, step).unwrap();
        close(motion.translation, Vec3::X * 3.0 * dt);
        clip.strip_root_motion(&skeleton, 0, player.pose_mut())
            .unwrap();
        close(player.pose()[0].translation, Vec3::X * 5.0);
    }
    let step = player.advance(0.25).unwrap();
    assert_eq!(
        clip.root_motion(&skeleton, 1, step),
        Err(AnimationError::NotRoot(1))
    );
    assert_eq!(
        clip.clone().root_motion(&skeleton, 0, step),
        Err(AnimationError::WrongTimeline)
    );
}

#[test]
fn turning_motion_composes_across_wraps_and_reverses() {
    let skeleton = rig();
    let clip = Clip::new(
        1.0,
        vec![JointTrack {
            translation: Some(linear(Vec3::ZERO, Vec3::X)),
            rotation: Some(linear(Quat::IDENTITY, Quat::from_rotation_z(FRAC_PI_2))),
            ..JointTrack::new(0)
        }],
    )
    .unwrap();
    let mut p = clip.timeline().play(Playback::Loop);
    let mut delta = |dt| {
        clip.root_motion(&skeleton, 0, p.advance(dt).unwrap())
            .unwrap()
    };
    let two_turns = delta(2.0);
    close(two_turns.translation, Vec3::X + Vec3::Y);
    close(two_turns.rotation * Vec3::X, -Vec3::X);
    let back = delta(-2.0);
    assert!(
        two_turns
            .compose(back)
            .matrix()
            .abs_diff_eq(Mat4::IDENTITY, 0.0001)
    );
    let split = delta(0.75).compose(delta(0.5)).compose(delta(0.75));
    assert!(split.matrix().abs_diff_eq(two_turns.matrix(), 0.0001));
    let mut ping = clip.timeline().play(Playback::PingPong);
    let round_trip = clip
        .root_motion(&skeleton, 0, ping.advance(10.0).unwrap())
        .unwrap();
    assert_eq!(round_trip, RootMotion::IDENTITY);
}

#[test]
fn stationary_offset_roots_do_not_drift_over_many_loops() {
    let clip = Clip::new(1.0, vec![]).unwrap();
    let step = clip
        .timeline()
        .play(Playback::Loop)
        .advance(100_000.0)
        .unwrap();
    for i in 0..25 {
        let mut root = joint("hip", None, Vec3::new(5.0, 2.3, -4.2));
        root.rest.rotation = Quat::from_rotation_y(i as f32 * 0.07) * Quat::from_rotation_z(0.23);
        let skeleton = Skeleton::new(vec![root]).unwrap();
        assert_eq!(
            clip.root_motion(&skeleton, 0, step).unwrap(),
            RootMotion::IDENTITY
        );
    }
}

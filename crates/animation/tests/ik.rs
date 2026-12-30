use glam::{Mat4, Quat, Vec3};
use kestrel_animation::*;

fn rig(l1: f32, l2: f32) -> Skeleton {
    Skeleton::new(vec![
        Joint::new("root", None, Transform::IDENTITY),
        Joint::new("upper", Some(0), Transform::IDENTITY),
        Joint::new("mid", Some(1), Transform::from_translation(Vec3::X * l1)),
        Joint::new("tip", Some(2), Transform::from_translation(Vec3::X * l2)),
    ])
    .unwrap()
}

fn near(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 0.00015), "got {a:?}, expected {b:?}");
}

#[test]
fn pole_selects_bend_and_weight_blends_local_rotations() {
    let skeleton = rig(1.0, 1.0);
    let target = Vec3::X + Vec3::Y;
    let mut pose = skeleton.rest_pose();
    let result = skeleton
        .solve_two_bone_ik(&mut pose, 3, target, Vec3::Y, 1.0)
        .unwrap();
    assert!(result.reachable);
    near(result.middle, Vec3::Y);
    near(result.tip, target);
    let opposite = skeleton
        .solve_two_bone_ik(&mut pose, 3, target, Vec3::X, 1.0)
        .unwrap();
    near(opposite.middle, Vec3::X);
    near(opposite.tip, target);
    let mut pose = skeleton.rest_pose();
    skeleton
        .solve_two_bone_ik(&mut pose, 3, target, Vec3::Y, 0.0)
        .unwrap();
    assert_eq!(pose, skeleton.rest_pose());
    let partial = skeleton
        .solve_two_bone_ik(&mut pose, 3, target, Vec3::Y, 0.5)
        .unwrap();
    near(partial.middle, target.normalize());
    assert_eq!(pose[3], skeleton.joints()[3].rest);
}

#[test]
fn folds_and_extends_without_stretching_even_with_collinear_poles() {
    for (l1, l2) in [(1.0, 1.0), (0.5, 2.0), (3.0, 1.0)] {
        let skeleton = rig(l1, l2);
        let mut pose = skeleton.rest_pose();
        for distance in [0.0, 0.25, 1.5, 2.0, 4.0, 10.0] {
            let target = -Vec3::X * distance;
            let result = skeleton
                .solve_two_bone_ik(&mut pose, 3, target, target, 1.0)
                .unwrap();
            let projected = distance.clamp((l1 - l2).abs(), l1 + l2);
            assert_eq!(result.reachable, distance == projected);
            let mut global = [Mat4::ZERO; 4];
            skeleton.global_matrices(&pose, &mut global).unwrap();
            near(global[3].transform_point3(Vec3::ZERO), result.tip);
            near(global[2].transform_point3(Vec3::ZERO), result.middle);
            assert!((result.middle.length() - l1).abs() < 0.0001);
            assert!((result.middle.distance(result.tip) - l2).abs() < 0.0001);
            assert!((result.tip.length() - projected).abs() < 0.0001);
            if distance > 0.0 {
                near(result.tip, -Vec3::X * projected);
            }
        }
    }
}

#[test]
fn transformed_parent_and_arbitrary_bone_axes_hit_model_space_goals() {
    let skeleton = rig(1.0, 1.0);
    let mut pose = skeleton.rest_pose();
    pose[0].translation = Vec3::new(1.0, -3.0, 4.0);
    pose[0].scale = Vec3::splat(2.0);
    pose[0].rotation = Quat::from_rotation_x(0.9) * Quat::from_rotation_z(-0.4);
    pose[1].translation = Vec3::Z;
    pose[1].rotation = Quat::from_rotation_y(1.7);
    pose[2].translation = Vec3::Y;
    pose[2].scale = Vec3::splat(0.75);
    pose[3].translation = Vec3::Z;
    let origin = pose[0].matrix().transform_point3(Vec3::Z);
    for i in 0..80 {
        let t = i as f32 * 0.15;
        let dir = Vec3::new(t.cos(), (1.7 * t).sin(), t.sin()).normalize();
        let target = origin + dir * (2.0 + 1.4 * t.cos());
        let result = skeleton
            .solve_two_bone_ik(&mut pose, 3, target, origin + Vec3::Y, 1.0)
            .unwrap();
        assert!(result.reachable);
        near(result.tip, target);
        let mut global = [Mat4::IDENTITY; 4];
        skeleton.global_matrices(&pose, &mut global).unwrap();
        near(global[3].transform_point3(Vec3::ZERO), target);
        near(global[2].transform_point3(Vec3::ZERO), result.middle);
    }
}

#[test]
fn malformed_chain_and_nonuniform_scale_leave_pose_unchanged() {
    let skeleton = rig(1.0, 1.0);
    let mut pose = skeleton.rest_pose();
    for (tip, target, weight) in [
        (1, Vec3::X, 1.0),
        (4, Vec3::X, 1.0),
        (3, Vec3::NAN, 1.0),
        (3, Vec3::X, 1.1),
    ] {
        assert!(
            skeleton
                .solve_two_bone_ik(&mut pose, tip, target, Vec3::Y, weight)
                .is_err()
        );
        assert_eq!(pose, skeleton.rest_pose());
    }
    pose[0].scale.y = 2.0;
    assert_eq!(
        skeleton.solve_two_bone_ik(&mut pose, 3, Vec3::X, Vec3::Y, 1.0),
        Err(AnimationError::UnsupportedScale(0))
    );
    let collapsed = rig(0.0, 1.0);
    assert_eq!(
        collapsed.solve_two_bone_ik(&mut collapsed.rest_pose(), 3, Vec3::X, Vec3::Y, 1.0),
        Err(AnimationError::DegenerateBone)
    );
}

#[test]
fn nearly_parallel_and_opposite_swings_preserve_small_offsets() {
    let skeleton = rig(1.0, 1.0);
    for x in [-2.0, 2.0] {
        let mut pose = skeleton.rest_pose();
        let target = Vec3::new(x, 0.0006, 0.0);
        let result = skeleton
            .solve_two_bone_ik(&mut pose, 3, target, Vec3::Z, 1.0)
            .unwrap();
        near(result.tip, target);
    }
}

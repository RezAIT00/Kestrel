use glam::{Quat, Vec3};
use kestrel_physics3d::{Body, BodyId, EventKind, Joint, JointKind, PhysicsError, Shape, World};

const DT: f32 = 1.0 / 60.0;

fn cube(position: Vec3) -> Body {
    Body::dynamic(Shape::cuboid(Vec3::splat(0.5)), position, 1.0)
}

fn ball(position: Vec3) -> Body {
    Body::dynamic(Shape::sphere(0.5), position, 1.0)
}

fn floor(w: &mut World) -> BodyId {
    w.add_body(Body::fixed(Shape::plane(Vec3::Y * 2.0), Vec3::ZERO))
        .unwrap()
}

fn ticks(w: &mut World, count: usize) {
    for _ in 0..count {
        w.step(DT).unwrap();
    }
}

#[test]
fn stack_supports_weight_without_excess_drift() {
    let mut w = World::new();
    floor(&mut w);
    let ids: Vec<_> = (0..6)
        .map(|i| {
            w.add_body(cube(Vec3::Y * (i as f32 + 0.5)).with_rotation(Quat::from_rotation_y(0.45)))
                .unwrap()
        })
        .collect();
    ticks(&mut w, 900);
    for (i, id) in ids.into_iter().enumerate() {
        let b = w.body(id).unwrap();
        let expected = Vec3::Y * (i as f32 + 0.5);
        assert!(b.position.distance(expected) < 0.06, "level {i} {b:?}");
        assert!(b.linear_velocity.length() < 0.035, "level {i} {b:?}");
        assert!(b.angular_velocity.length() < 0.04, "level {i} {b:?}");
        assert!((b.rotation * Vec3::Y).dot(Vec3::Y) > 0.998);
    }
    let impulse: f32 = w
        .contacts()
        .iter()
        .filter(|c| c.a == w.bodies().next().unwrap().0)
        .map(|c| c.normal_impulse)
        .sum();
    assert!((impulse - 6.0 * 9.81 * DT).abs() < 0.05, "{impulse}");
    assert!(w.events().is_empty());
}

#[test]
fn falling_boxes_and_horizontal_capsule_settle() {
    let mut w = World::new();
    floor(&mut w);
    let b = w
        .add_body(cube(Vec3::Y * 3.0).with_rotation(Quat::from_rotation_z(0.4)))
        .unwrap();
    let c = w
        .add_body(
            Body::dynamic(Shape::capsule(0.75, 0.3), Vec3::new(5.0, 4.0, 0.0), 2.0)
                .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
        )
        .unwrap();
    ticks(&mut w, 480);
    for (id, h) in [(b, 0.5), (c, 0.3)] {
        let body = w.body(id).unwrap();
        assert!((body.position.y - h).abs() < 0.01, "{body:?}");
        assert!(body.linear_velocity.length() < 0.01, "{body:?}");
        assert!(body.angular_velocity.length() < 0.01, "{body:?}");
        assert!(body.rotation.is_normalized());
    }
}

#[test]
fn off_center_impulses_match_principal_moments_and_contact_spins_box() {
    let mut b = Body::dynamic(Shape::cuboid(Vec3::new(1.0, 2.0, 3.0)), Vec3::ZERO, 3.0)
        .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
    b.apply_impulse_at_point(Vec3::Y * 13.0, Vec3::X).unwrap();
    assert!((b.angular_velocity - Vec3::Z).length() < 1e-5);
    assert!((b.linear_velocity.y - 13.0 / 3.0).abs() < 1e-5);
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    let box_id = w.add_body(cube(Vec3::ZERO)).unwrap();
    w.add_body(ball(Vec3::new(-1.0, 0.36, 0.0)).with_velocity(5.0 * Vec3::X))
        .unwrap();
    ticks(&mut w, 1);
    let target = w.body(box_id).unwrap();
    assert!(target.angular_velocity.z < -0.5, "{target:?}");
    assert!(target.linear_velocity.x > 1.0);
    let momentum: Vec3 = w.bodies().map(|(_, b)| b.mass * b.linear_velocity).sum();
    assert!(momentum.distance(5.0 * Vec3::X) < 1e-5);
}

#[test]
fn restitution_transfers_momentum_without_penetration_energy() {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    let a = w
        .add_body(
            ball(-Vec3::X)
                .with_velocity(3.0 * Vec3::X)
                .with_material(0.0, 1.0),
        )
        .unwrap();
    let b = w.add_body(ball(Vec3::ZERO)).unwrap();
    ticks(&mut w, 1);
    assert!(w.body(a).unwrap().linear_velocity.length() < 1e-5);
    assert!(w.body(b).unwrap().linear_velocity.distance(3.0 * Vec3::X) < 1e-5);
    w.body_mut(a).unwrap().position = Vec3::ZERO;
    w.body_mut(b).unwrap().position = Vec3::ZERO;
    w.body_mut(b).unwrap().linear_velocity = Vec3::ZERO;
    ticks(&mut w, 20);
    let (a, b) = (w.body(a).unwrap(), w.body(b).unwrap());
    assert!(a.position.distance(b.position) > 0.998);
    assert_eq!(a.linear_velocity, Vec3::ZERO);
    assert_eq!(b.linear_velocity, Vec3::ZERO);
}

#[test]
fn friction_transports_box_on_moving_platform() {
    let mut w = World::new();
    let platform = w
        .add_body(
            Body::kinematic(Shape::cuboid(Vec3::new(4.0, 0.5, 4.0)), -Vec3::Y * 0.5)
                .with_velocity(Vec3::X),
        )
        .unwrap();
    let passenger = w.add_body(cube(Vec3::Y * 0.5)).unwrap();
    let slider = w
        .add_body(cube(Vec3::Y * 0.5 + Vec3::Z * 2.0).with_material(0.0, 0.0))
        .unwrap();
    ticks(&mut w, 90);
    assert!((w.body(platform).unwrap().position.x - 1.5).abs() < 1e-4);
    let b = w.body(passenger).unwrap();
    assert!(
        b.position.x > 1.2 && (b.linear_velocity.x - 1.0).abs() < 0.01,
        "{b:?}"
    );
    assert!(w.body(slider).unwrap().position.x.abs() < 1e-5);
    for c in w.contacts() {
        assert!(c.friction_impulse.length() <= c.normal_impulse * 0.6 + 1e-5);
    }
}

#[test]
fn force_batch_fixed_accumulator_and_time_cap() {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    w.settings.fixed_dt = 0.125;
    w.settings.max_substeps = 2;
    let id = w.add_body(ball(Vec3::ZERO)).unwrap();
    w.body_mut(id)
        .unwrap()
        .add_force_at_point(Vec3::Y * 4.0, Vec3::X);
    assert_eq!(w.advance(0.0625).unwrap().steps, 0);
    assert_eq!(w.interpolation_alpha(), 0.5);
    let stats = w.advance(0.5).unwrap();
    assert_eq!(stats.steps, 2);
    assert_eq!(stats.dropped_seconds, 0.25);
    assert_eq!(w.interpolation_alpha(), 0.5);
    let b = w.body(id).unwrap();
    assert_eq!(b.linear_velocity, Vec3::Y);
    assert!((b.angular_velocity.z - 10.0).abs() < 1e-4);
    w.advance(0.0625).unwrap();
    assert_eq!(w.body(id).unwrap().linear_velocity, Vec3::Y);
    assert_eq!(w.interpolation_alpha(), 0.0);
}

#[test]
fn bilateral_masks_and_sensor_transitions_survive_multi_tick_batches() {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    w.settings.fixed_dt = 0.125;
    let a = w
        .add_body(
            Body::fixed(Shape::cuboid(Vec3::splat(0.5)), Vec3::ZERO)
                .sensor()
                .with_filter(2, 4),
        )
        .unwrap();
    let b = w
        .add_body(
            cube(-2.0 * Vec3::X)
                .with_filter(4, 2)
                .with_velocity(Vec3::X * 4.0),
        )
        .unwrap();
    w.add_body(
        Body::fixed(Shape::sphere(1.0), Vec3::ZERO)
            .sensor()
            .with_filter(4, 1),
    )
    .unwrap();
    let stats = w.advance(1.0).unwrap();
    assert_eq!(stats.contacts, 20);
    assert_eq!(w.events().len(), 2);
    for (event, kind) in w
        .events()
        .iter()
        .zip([EventKind::Started, EventKind::Stopped])
    {
        assert_eq!(
            (event.a, event.b, event.kind, event.is_sensor),
            (a, b, kind, true)
        );
    }
    assert!(w.contacts().is_empty());
    assert_eq!(w.body(b).unwrap().position, 2.0 * Vec3::X);
    assert_eq!(w.body(b).unwrap().linear_velocity, 4.0 * Vec3::X);
}

#[test]
fn distance_rope_and_ball_constraints_with_local_anchors() {
    for kind in [
        JointKind::Ball,
        JointKind::Distance(1.0),
        JointKind::Rope(1.0),
    ] {
        let mut w = World::new();
        let a = w
            .add_body(Body::fixed(Shape::sphere(0.1), Vec3::Y * 3.0))
            .unwrap();
        let b = w
            .add_body(cube(Vec3::Y * 2.0).with_velocity(Vec3::X * 1.7))
            .unwrap();
        let j = w
            .add_joint(Joint::new(a, b, kind).with_anchors(Vec3::ZERO, Vec3::Y * 0.5))
            .unwrap();
        ticks(&mut w, 360);
        let body = w.body(b).unwrap();
        let separation = (body.position + body.rotation * Vec3::Y * 0.5).distance(Vec3::Y * 3.0);
        match kind {
            JointKind::Ball => assert!(separation < 0.01, "{separation}"),
            JointKind::Distance(d) => assert!((separation - d).abs() < 0.01, "{separation}"),
            JointKind::Rope(d) => assert!(separation <= d + 0.01, "{separation}"),
        }
        assert!(w.remove_body(a).is_some());
        assert!(w.remove_joint(j).is_none());
        assert!(w.body(a).is_none());
        assert!(w.body(b).is_some());
        assert_ne!(w.add_body(ball(Vec3::ZERO)).unwrap(), a);
        assert_eq!(
            w.add_joint(Joint::new(a, b, kind)),
            Err(PhysicsError::MissingBody(a))
        );
    }
}

#[test]
fn slack_rope_and_connected_collision_policy() {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    let a = w.add_body(ball(Vec3::ZERO)).unwrap();
    let b = w
        .add_body(ball(Vec3::X * 0.5).with_velocity(Vec3::X))
        .unwrap();
    let joint = Joint::new(a, b, JointKind::Rope(2.0));
    let id = w.add_joint(joint).unwrap();
    ticks(&mut w, 1);
    assert!(w.contacts().is_empty());
    assert_eq!(w.body(b).unwrap().linear_velocity, Vec3::X);
    w.remove_joint(id);
    w.add_joint(Joint {
        collide_connected: true,
        ..joint
    })
    .unwrap();
    ticks(&mut w, 1);
    assert_eq!(w.contacts().len(), 1);
}

#[test]
fn malformed_input_and_failed_tick_leave_valid_bodies_unchanged() {
    let mut w = World::new();
    assert_eq!(
        w.add_body(Body::dynamic(Shape::plane(Vec3::Y), Vec3::ZERO, 1.0)),
        Err(PhysicsError::DynamicPlane)
    );
    assert_eq!(
        w.add_body(Body::dynamic(Shape::sphere(1.0), Vec3::ZERO, 0.0)),
        Err(PhysicsError::InvalidMass)
    );
    for shape in [
        Shape::sphere(f32::NAN),
        Shape::sphere(-1.0),
        Shape::capsule(-1.0, 1.0),
        Shape::cuboid(Vec3::X),
        Shape::plane(Vec3::ZERO),
    ] {
        assert_eq!(
            w.add_body(Body::fixed(shape, Vec3::ZERO)),
            Err(PhysicsError::InvalidShape)
        );
    }
    let a = w.add_body(ball(Vec3::Y)).unwrap();
    let b = w.add_body(ball(Vec3::ZERO)).unwrap();
    assert_eq!(
        w.add_joint(Joint::new(a, a, JointKind::Ball)),
        Err(PhysicsError::InvalidJoint)
    );
    assert_eq!(
        w.add_joint(Joint::new(a, b, JointKind::Distance(-1.0))),
        Err(PhysicsError::InvalidJoint)
    );
    assert_eq!(w.step(0.0), Err(PhysicsError::InvalidTime));
    assert_eq!(w.advance(-0.1), Err(PhysicsError::InvalidTime));
    w.body_mut(b).unwrap().rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
    assert_eq!(w.step(DT), Err(PhysicsError::InvalidPose));
    w.body_mut(b).unwrap().rotation = Quat::IDENTITY;
    w.body_mut(b).unwrap().linear_velocity = Vec3::splat(f32::MAX);
    assert_eq!(w.step(2.0), Err(PhysicsError::NumericalOverflow));
    assert_eq!(w.body(a).unwrap().position, Vec3::Y);
    assert_eq!(w.body(a).unwrap().linear_velocity, Vec3::ZERO);
}

#[test]
fn sweep_prunes_sparse_scene_and_finds_exact_overlap() {
    let mut w = World::new();
    for i in 0..1024 {
        w.add_body(ball(Vec3::Z * (i as f32 * 4.0))).unwrap();
    }
    w.add_body(ball(Vec3::Z * 4.1)).unwrap();
    let stats = w.step(DT).unwrap();
    assert_eq!(stats.candidate_pairs, 1);
    assert_eq!(stats.contacts, 1);
}

#[test]
fn ten_box_tower_stays_upright_on_finite_platform() {
    let mut w = World::new();
    w.add_body(Body::fixed(
        Shape::cuboid(Vec3::new(4.0, 0.5, 4.0)),
        -Vec3::Y * 0.5,
    ))
    .unwrap();
    for i in 0..10 {
        w.add_body(cube(Vec3::Y * (i as f32 + 0.5)).with_rotation(Quat::from_rotation_y(0.45)))
            .unwrap();
    }
    ticks(&mut w, 1200);
    for (i, (_, b)) in w.bodies().skip(1).enumerate() {
        assert!(
            b.position.distance(Vec3::Y * (i as f32 + 0.5)) < 0.15,
            "level {i} {b:?}"
        );
        assert!((b.rotation * Vec3::Y).dot(Vec3::Y) > 0.99);
    }
}

#[test]
fn fixed_ticks_match_across_frame_partitions() {
    fn simulate(frame_dt: f32, frames: usize, steps: u32) -> (Vec3, Vec3, Quat, Vec3) {
        let mut w = World::new();
        w.settings.max_substeps = 60;
        floor(&mut w);
        let b = w
            .add_body(
                cube(Vec3::Y * 2.0)
                    .with_rotation(Quat::from_rotation_z(0.2))
                    .with_velocity(Vec3::X),
            )
            .unwrap();
        for _ in 0..frames {
            assert_eq!(w.advance(frame_dt).unwrap().steps, steps);
        }
        assert!(w.interpolation_alpha() < 1e-5);
        let b = w.body(b).unwrap();
        (
            b.position,
            b.linear_velocity,
            b.rotation,
            b.angular_velocity,
        )
    }
    let reference = simulate(DT, 60, 1);
    assert_eq!(reference, simulate(1.0 / 30.0, 30, 2));
    assert_eq!(reference, simulate(1.0, 1, 60));
}

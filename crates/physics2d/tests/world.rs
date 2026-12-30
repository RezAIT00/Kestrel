use glam::Vec2;
use kestrel_physics2d::*;

#[test]
fn sensor_events_survive_multiple_steps_and_layers_are_mutual() {
    let mut w = World::new(Vec2::ZERO);
    w.settings.dt = 0.125;
    let mut gate = Body::fixed(Shape::rectangle(1., 1.), Vec2::ZERO);
    gate.layers = Layers::new(2, 1);
    gate.sensor = true;
    let gate = w.insert(gate).unwrap();
    let mut traveler = Body::dynamic(Shape::circle(0.25), Vec2::new(-2., 0.));
    traveler.layers = Layers::new(1, 2);
    traveler.velocity = Vec2::new(4., 0.);
    let id = w.insert(traveler).unwrap();
    w.advance(1.0).unwrap();
    assert!(w.contacts().is_empty());
    assert_eq!(w.body(id).unwrap().position, Vec2::new(2., 0.));
    assert_eq!(
        w.drain_events().collect::<Vec<_>>(),
        [
            Event {
                kind: EventKind::Started,
                a: gate,
                b: id,
                sensor: true
            },
            Event {
                kind: EventKind::Stopped,
                a: gate,
                b: id,
                sensor: true
            }
        ]
    );
    w.body_mut(id).unwrap().velocity = Vec2::ZERO;
    w.body_mut(id).unwrap().position = Vec2::ZERO;
    w.body_mut(id).unwrap().layers.mask = 1;
    w.step().unwrap();
    assert!(w.contacts().is_empty() && w.events().is_empty());
    w.body_mut(id).unwrap().layers.mask = 2;
    w.step().unwrap();
    assert!(w.contacts()[0].sensor);
    assert_eq!(w.contacts()[0].points()[0].normal_impulse, 0.);
    w.body_mut(gate).unwrap().sensor = false;
    w.step().unwrap();
    assert_eq!(w.events().len(), 3);
    assert_eq!(w.events()[1].kind, EventKind::Stopped);
    assert!(w.events()[1].sensor);
    assert!(!w.events()[2].sensor);
    w.remove(gate).unwrap();
    assert_eq!(w.events()[3].kind, EventKind::Stopped);
    assert!(w.contacts().is_empty());
    assert!(w.remove(gate).is_none());
    let replacement = w
        .insert(Body::fixed(Shape::circle(1.), Vec2::ZERO))
        .unwrap();
    assert_ne!(replacement, gate);
    assert!(w.body(gate).is_none());
}

#[test]
fn broadphase_matches_all_pairs_for_clustered_and_sparse_sensor_circles() {
    let mut w = World::new(Vec2::ZERO);
    let mut seed = 123_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    let mut circles = Vec::new();
    for i in 0..350 {
        let radius = next() + 0.02;
        let center = Vec2::new(next() * 6., next() * 100.);
        let mut b = Body::fixed(Shape::circle(radius), center);
        b.sensor = true;
        b.layers = Layers::new(1 << (i % 3), if i % 4 == 0 { 1 } else { 7 });
        circles.push((w.insert(b.clone()).unwrap(), center, radius, b.layers));
    }
    let mut expected = Vec::new();
    for (i, &(id, p, r, layers)) in circles.iter().enumerate() {
        for &(other, q, s, others) in &circles[i + 1..] {
            if layers.interacts(others) && p.distance_squared(q) <= (r + s).powi(2) {
                expected.push((id, other));
            }
        }
    }
    w.step().unwrap();
    assert!(!expected.is_empty());
    assert_eq!(
        w.contacts().iter().map(|c| (c.a, c.b)).collect::<Vec<_>>(),
        expected
    );
    w.drain_events().for_each(drop);
    for &(id, p, _, _) in &circles {
        w.body_mut(id).unwrap().position = Vec2::new(p.y, p.x);
    }
    w.step().unwrap();
    assert!(w.events().is_empty());
}

#[test]
fn distance_joint_pendulum_respects_length() {
    let mut w = World::default();
    let anchor = w
        .insert(Body::fixed(Shape::circle(0.2), Vec2::ZERO))
        .unwrap();
    let bob = w
        .insert(Body::dynamic(Shape::circle(0.3), Vec2::new(2., 0.)))
        .unwrap();
    let joint = w.add_joint(Joint::distance(anchor, bob, 2.)).unwrap();
    for _ in 0..480 {
        w.step().unwrap();
        assert!((w.body(bob).unwrap().position.length() - 2.).abs() < 0.001);
    }
    assert_eq!(w.joints().len(), 1);
    w.remove(anchor).unwrap();
    assert_eq!(w.joints().len(), 0);
    assert!(w.joint_mut(joint).is_none());
    assert_eq!(
        w.add_joint(Joint::distance(anchor, bob, 1.)),
        Err(Error::UnknownBody(anchor))
    );
    assert_eq!(
        w.add_joint(Joint::distance(bob, bob, 2.)),
        Err(Error::InvalidJoint)
    );
}

#[test]
fn revolute_anchor_tracks_world_point_under_load() {
    let mut w = World::default();
    let anchor = w
        .insert(Body::fixed(Shape::circle(0.2), Vec2::ZERO))
        .unwrap();
    let mut arm = Body::dynamic(Shape::rectangle(2.0, 0.25), Vec2::X);
    arm.angular_velocity = 1.;
    let arm = w.insert(arm).unwrap();
    w.add_joint(Joint::revolute(anchor, arm, Vec2::ZERO, Vec2::NEG_X))
        .unwrap();
    for _ in 0..360 {
        w.step().unwrap();
        let b = w.body(arm).unwrap();
        let pin = b.pose().transform_point(Vec2::NEG_X);
        assert!(pin.length() < 0.001, "pin drift {pin:?}");
        assert!(w.contacts().is_empty());
    }
}

#[test]
fn pin_motor_is_torque_limited_and_collision_can_be_reenabled() {
    let mut w = World::new(Vec2::ZERO);
    let mut anchor = Body::fixed(Shape::circle(0.2), Vec2::ZERO);
    anchor.sensor = true;
    let anchor = w.insert(anchor).unwrap();
    let rotor = w
        .insert(Body::dynamic(Shape::circle(1.0), Vec2::ZERO))
        .unwrap();
    let mut joint = Joint::revolute(anchor, rotor, Vec2::ZERO, Vec2::ZERO);
    joint.kind = JointKind::Revolute {
        motor: Some(Motor {
            speed: 3.,
            max_torque: 3.,
        }),
    };
    let joint = w.add_joint(joint).unwrap();
    w.step().unwrap();
    assert!((w.body(rotor).unwrap().angular_velocity - 0.1).abs() < 1e-6);
    assert!(w.contacts().is_empty());
    w.joint_mut(joint).unwrap().collide_connected = true;
    for _ in 0..40 {
        w.step().unwrap();
    }
    assert!((w.body(rotor).unwrap().angular_velocity - 3.0).abs() < 0.001);
    assert_eq!(w.contacts().len(), 1);
    assert!(w.remove_joint(joint).is_some());
    assert!(w.remove_joint(joint).is_none());
}

#[test]
fn coincident_distance_endpoints_separate_and_zero_length_is_a_pin() {
    let mut w = World::new(Vec2::ZERO);
    let a = w
        .insert(Body::dynamic(Shape::circle(1.), Vec2::ZERO))
        .unwrap();
    let b = w
        .insert(Body::dynamic(Shape::circle(1.), Vec2::ZERO))
        .unwrap();
    let j = w.add_joint(Joint::distance(a, b, 1.)).unwrap();
    for _ in 0..4 {
        w.step().unwrap();
    }
    assert!(
        (w.body(a)
            .unwrap()
            .position
            .distance(w.body(b).unwrap().position)
            - 1.0)
            .abs()
            < 1e-4
    );
    w.joint_mut(j).unwrap().kind = JointKind::Distance { length: 0.0 };
    for _ in 0..4 {
        w.step().unwrap();
    }
    assert!(w.body(a).unwrap().position.length() < 1e-4);
    w.joint_mut(j).unwrap().anchor_a = Vec2::NAN;
    assert_eq!(w.step(), Err(Error::InvalidJoint));
}

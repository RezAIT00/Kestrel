use glam::Vec3;
use kestrel_physics3d::{
    Body, BodyId, EventKind, Joint, JointKind, PhysicsError, QueryFilter, Shape, SleepSettings,
    World,
};

const DT: f32 = 1.0 / 60.0;
fn scene() -> (World, BodyId) {
    let mut w = World::new();
    w.set_sleeping(Some(SleepSettings::default())).unwrap();
    let floor = w
        .add_body(Body::fixed(Shape::plane(Vec3::Y), Vec3::ZERO))
        .unwrap();
    (w, floor)
}

fn cube(w: &mut World, x: f32, y: f32) -> BodyId {
    w.add_body(Body::dynamic(
        Shape::cuboid(Vec3::splat(0.5)),
        Vec3::new(x, y, 0.0),
        1.0,
    ))
    .unwrap()
}

fn step(w: &mut World, n: usize) {
    for _ in 0..n {
        w.step(DT).unwrap();
    }
}

#[test]
fn stacks_sleep_and_wake_as_independent_islands() {
    let (mut w, _) = scene();
    let a = cube(&mut w, 0.0, 0.5);
    let b = cube(&mut w, 0.0, 1.5);
    let c = cube(&mut w, 8.0, 0.5);
    step(&mut w, 150);
    assert_eq!(w.sleeping_count(), 3);
    let before = w.contacts().to_vec();
    assert!(!before.is_empty());
    let stats = w.advance(3.0 * DT).unwrap();
    assert_eq!(stats.steps, 3);
    assert_eq!(stats.candidate_pairs, 0);
    assert_eq!(stats.contacts, before.len() * 3);
    assert_eq!(w.contacts(), before);
    assert!(w.events().is_empty());
    let hit = w
        .raycast(Vec3::Y * 5., -Vec3::Y, 10., QueryFilter::default())
        .unwrap();
    assert_eq!(hit.body, b);
    w.body_mut(b).unwrap().apply_impulse(Vec3::X * 5.).unwrap();
    assert!(!w.is_sleeping(a) && !w.is_sleeping(b) && w.is_sleeping(c));
    let x = w.body(c).unwrap().position;
    step(&mut w, 4);
    assert_eq!(w.body(c).unwrap().position, x);
    assert!(w.is_sleeping(c));
    assert!(w.contacts().iter().any(|e| e.a == c || e.b == c));
    assert!(w.body(b).unwrap().position.x > 0.1);
}

#[test]
fn projectile_wakes_stack_on_first_contact_without_touching_other_stack() {
    let (mut w, _) = scene();
    let a = cube(&mut w, 0.0, 0.5);
    let b = cube(&mut w, 0.0, 1.5);
    let c = cube(&mut w, 8.0, 0.5);
    step(&mut w, 100);
    let shot = w
        .add_body(
            Body::dynamic(Shape::sphere(0.4), Vec3::new(-1.1, 1.4, 0.), 2.)
                .with_velocity(Vec3::X * 15.),
        )
        .unwrap();
    step(&mut w, 1);
    assert!(
        w.events()
            .iter()
            .any(|e| e.kind == EventKind::Started && (e.a == shot || e.b == shot))
    );
    assert!(!w.is_sleeping(a) && !w.is_sleeping(b) && w.is_sleeping(c));
    assert!(w.body(b).unwrap().linear_velocity.x > 0.2);
}

#[test]
fn moving_sensor_passes_sleeping_cube_without_impulse_or_false_stops() {
    let (mut w, floor) = scene();
    let ball = cube(&mut w, 0., 0.5);
    step(&mut w, 100);
    let sensor = w
        .add_body(
            Body::kinematic(Shape::sphere(0.2), Vec3::new(-1.5, 0.5, 0.))
                .sensor()
                .with_velocity(Vec3::X * 2.),
        )
        .unwrap();
    let mut events = Vec::new();
    for _ in 0..120 {
        step(&mut w, 1);
        assert!(w.is_sleeping(ball));
        for e in w.events() {
            assert!(e.a != floor && e.b != floor && e.is_sensor);
            assert!(e.a == sensor || e.b == sensor);
            events.push(e.kind);
        }
    }
    assert_eq!(events, [EventKind::Started, EventKind::Stopped]);
}

#[test]
fn edits_to_environment_support_and_joint_wake_dependents() {
    let (mut w, ground) = scene();
    let id = cube(&mut w, 0., 0.5);
    step(&mut w, 90);
    w.body_mut(ground).unwrap().position.y -= 1.;
    assert!(!w.is_sleeping(id));
    step(&mut w, 15);
    assert!(w.body(id).unwrap().position.y < 0.3);
    step(&mut w, 160);
    assert!(w.is_sleeping(id));
    w.gravity = Vec3::Y * 4.;
    step(&mut w, 2);
    assert!(w.body(id).unwrap().linear_velocity.y > 0.05);
    w.gravity = Vec3::ZERO;
    w.body_mut(id).unwrap().linear_velocity = Vec3::ZERO;
    let p = cube(&mut w, 2., -0.45);
    let joint = w
        .add_joint(Joint::new(id, p, JointKind::Distance(2.)))
        .unwrap();
    step(&mut w, 130);
    assert!(w.is_sleeping(id) && w.is_sleeping(p));
    assert!(w.wake_up(p));
    assert!(!w.is_sleeping(id));
    step(&mut w, 90);
    w.remove_joint(joint).unwrap();
    assert!(!w.is_sleeping(id) && !w.is_sleeping(p));
    step(&mut w, 90);
    w.remove_body(ground).unwrap();
    assert_eq!(w.sleeping_count(), 0);
    step(&mut w, 90);
    assert_eq!(w.sleeping_count(), 2);
}

#[test]
fn settings_and_loads_work_across_substeps() {
    let (mut w, _) = scene();
    let x = cube(&mut w, 0.0, 0.5);
    step(&mut w, 120);
    let config = SleepSettings {
        linear_speed: f32::NAN,
        ..Default::default()
    };
    assert_eq!(
        w.set_sleeping(Some(config)),
        Err(PhysicsError::InvalidSettings)
    );
    assert!(w.is_sleeping(x));
    w.body_mut(x).unwrap().add_force(Vec3::Y * 30.);
    assert_eq!(w.advance(DT * 0.5).unwrap().steps, 0);
    assert_eq!(w.advance(DT * 2.5).unwrap().steps, 3);
    assert!((w.body(x).unwrap().linear_velocity.y - (30.0 - 9.81) * 3. * DT).abs() < 0.01);
    step(&mut w, 1);
    assert!(w.body(x).unwrap().linear_velocity.y < 0.9);
    step(&mut w, 180);
    assert!(w.is_sleeping(x));
    w.set_sleeping(None).unwrap();
    assert_eq!(w.sleeping_count(), 0);
    assert!(w.step(DT).unwrap().candidate_pairs > 0);
}

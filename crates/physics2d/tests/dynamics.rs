use glam::Vec2;
use kestrel_physics2d::*;

fn close(a: f32, b: f32, tolerance: f32) {
    assert!(
        (a - b).abs() <= tolerance,
        "expected {b} ± {tolerance}, got {a}"
    );
}

fn ticks(world: &mut World, count: usize) {
    for _ in 0..count {
        world.step().unwrap();
    }
}

#[test]
fn hull_filters_redundant_points_and_integrates_inertia() {
    let shift = Vec2::new(1000.0, 2000.0);
    let points = [
        (0., 0.),
        (2., 0.),
        (2., 4.),
        (2., 2.),
        (1., 2.),
        (0., 4.),
        (0., 0.),
    ]
    .map(|p| Vec2::from(p) + shift);
    let shape = Shape::convex(&points).unwrap();
    close(shape.area(), 8.0, 0.0001);
    close(shape.inertia(3.0), 5.0, 0.0001);
    let Shape::Convex(hull) = shape else {
        unreachable!()
    };
    assert_eq!(hull.vertices().len(), 4);
    assert_eq!(hull.vertices()[0], Vec2::new(-1., -2.));
    for input in [
        &[][..],
        &[Vec2::ZERO; 4],
        &[Vec2::ZERO, Vec2::X, Vec2::X * 2.0],
        &[Vec2::ZERO, Vec2::X, Vec2::NAN],
    ] {
        assert_eq!(Shape::convex(input), Err(Error::InvalidShape));
    }
}

#[test]
fn invalid_edits_do_not_partially_commit_or_consume_forces() {
    let mut w = World::new(Vec2::ZERO);
    for s in [
        Shape::circle(-1.0),
        Shape::circle(f32::NAN),
        Shape::rectangle(2.0, 0.0),
    ] {
        assert_eq!(
            w.insert(Body::dynamic(s, Vec2::ZERO)),
            Err(Error::InvalidShape)
        );
    }
    let mut a = Body::dynamic(Shape::circle(1.0), Vec2::ZERO);
    a.mass = 2.0;
    a.apply_force_at(Vec2::new(60., 0.), Vec2::Y);
    let id = w.insert(a.clone()).unwrap();
    let other = w
        .insert(Body::fixed(Shape::circle(1.0), Vec2::splat(10.)))
        .unwrap();
    w.body_mut(other).unwrap().mass = 0.0;
    assert_eq!(w.step(), Err(Error::InvalidBody));
    assert_eq!(w.body(id), Some(&a));
    w.body_mut(other).unwrap().mass = 1.0;
    w.settings.dt = 0.0;
    assert_eq!(w.step(), Err(Error::InvalidSettings));
    w.settings.dt = 1.0 / 60.0;
    ticks(&mut w, 2);
    let a = w.body(id).unwrap();
    close(a.velocity.x, 0.5, 1e-6);
    close(a.angular_velocity, -1.0, 1e-6);
    assert_eq!(a.force, Vec2::ZERO);
    assert_eq!(a.torque, 0.);
    assert_eq!(w.advance(f32::NAN), Err(Error::InvalidTime));
    assert_eq!(w.advance(-1.0), Err(Error::InvalidTime));
}

#[test]
fn impulse_at_point_and_locked_rotation() {
    let mut b = Body::dynamic(Shape::rectangle(2., 2.), Vec2::X);
    b.mass = 3.;
    b.apply_impulse_at(3. * Vec2::Y, 2. * Vec2::X);
    assert_eq!(b.velocity, Vec2::Y);
    close(b.angular_velocity, 1.5, 1e-6);
    close(b.velocity_at(2. * Vec2::X).y, 2.5, 1e-6);
    b.lock_rotation = true;
    b.apply_impulse_at(Vec2::Y, 2. * Vec2::X);
    assert_eq!(b.inverse_inertia(), 0.);
    let mut w = World::new(Vec2::ZERO);
    let id = w.insert(b).unwrap();
    ticks(&mut w, 3);
    assert_eq!(w.body(id).unwrap().angle, 0.);
}

#[test]
fn accumulator_caps_catchup_and_supports_interpolation() {
    let mut w = World::default();
    w.settings.max_steps = 2;
    let mut b = Body::kinematic(Shape::circle(1.), Vec2::ZERO);
    b.velocity = Vec2::X * 60.;
    b.angular_velocity = 6.;
    let id = w.insert(b).unwrap();
    let dt = w.settings.dt;
    let first = w.advance(dt * 0.5).unwrap();
    assert_eq!(first.steps, 0);
    close(first.alpha, 0.5, 1e-6);
    let report = w.advance(dt * 5.).unwrap();
    assert_eq!(report.steps, 2);
    close(report.dropped_seconds, 3. * dt, 1e-6);
    close(report.alpha, 0.5, 1e-6);
    let pose = w.interpolated(id, report.alpha).unwrap();
    close(pose.position.x, 1.5, 1e-6);
    close(pose.angle, 0.15, 1e-6);
    close(w.body(id).unwrap().position.y, 0., 1e-6);
}

#[test]
fn elastic_unequal_mass_collision_preserves_momentum_and_energy() {
    let mut w = World::new(Vec2::ZERO);
    let mut a = Body::dynamic(Shape::circle(0.5), Vec2::new(-1.0, 0.0));
    a.velocity = Vec2::X * 3.0;
    a.restitution = 1.0;
    let mut b = Body::dynamic(Shape::circle(0.5), Vec2::ZERO);
    b.mass = 2.0;
    let first = w.insert(a).unwrap();
    let second = w.insert(b).unwrap();
    w.step().unwrap();
    let a = w.body(first).unwrap();
    let b = w.body(second).unwrap();
    close(a.velocity.x, -1., 1e-5);
    close(b.velocity.x, 2., 1e-5);
    let c = w.contacts()[0];
    assert_eq!((c.a, c.b), (first, second));
    assert_eq!(c.normal, Vec2::X);
    close(c.points()[0].normal_impulse, 4.0, 1e-5);
    w.step().unwrap();
    assert_eq!(w.events().len(), 2);
    assert_eq!(w.events()[1].kind, EventKind::Stopped);
}

#[test]
fn offset_contact_transfers_angular_momentum_and_friction_rolls() {
    let mut w = World::new(Vec2::ZERO);
    let mut ball = Body::dynamic(Shape::circle(0.25), Vec2::new(-0.75, 0.4));
    ball.velocity = Vec2::X * 6.;
    ball.friction = 0.;
    w.insert(ball).unwrap();
    let block = w
        .insert(Body::dynamic(Shape::rectangle(1., 1.), Vec2::ZERO))
        .unwrap();
    w.step().unwrap();
    assert!(w.body(block).unwrap().angular_velocity < -1.);
    assert!(w.body(block).unwrap().velocity.x > 0.);

    let mut w = World::default();
    w.insert(Body::fixed(Shape::rectangle(100., 1.), Vec2::Y))
        .unwrap();
    let mut ball = Body::dynamic(Shape::circle(0.5), Vec2::ZERO);
    ball.velocity = Vec2::X * 3.;
    let ball = w.insert(ball).unwrap();
    ticks(&mut w, 90);
    let b = w.body(ball).unwrap();
    close(b.velocity.x, 2.0, 0.03);
    close(b.angular_velocity, 4.0, 0.03);
    assert!(w.contacts()[0].points()[0].tangent_impulse.abs() < 0.001);
}

#[test]
fn two_point_stack_is_stable_and_repeatable() {
    fn simulate() -> Vec<Pose> {
        let mut w = World::default();
        w.insert(Body::fixed(Shape::rectangle(12., 1.), Vec2::new(0., 0.5)))
            .unwrap();
        let ids: Vec<_> = (0..6)
            .map(|i| {
                w.insert(Body::dynamic(
                    Shape::rectangle(1., 1.),
                    Vec2::new(0., -0.5 - i as f32),
                ))
                .unwrap()
            })
            .collect();
        ticks(&mut w, 600);
        assert_eq!(w.contacts().len(), 6);
        assert!(w.contacts().iter().all(|c| c.points().len() == 2));
        assert_eq!(w.events().len(), 6);
        ids.iter()
            .enumerate()
            .map(|(i, id)| {
                let b = w.body(*id).unwrap();
                close(b.velocity.length(), 0.0, 0.002);
                close(b.position.y, -0.5 - i as f32, 0.015);
                close(b.angle, 0.0, 0.001);
                b.pose()
            })
            .collect()
    }
    assert_eq!(simulate(), simulate());
}

#[test]
fn contained_circles_and_coincident_centers_recover() {
    let mut w = World::new(Vec2::ZERO);
    let mut obstacle = Body::fixed(Shape::rectangle(4., 2.), Vec2::ZERO);
    obstacle.angle = 0.4;
    w.insert(obstacle).unwrap();
    let ball = w
        .insert(Body::dynamic(Shape::circle(0.25), Vec2::ZERO))
        .unwrap();
    ticks(&mut w, 10);
    close(w.body(ball).unwrap().position.length(), 1.25, 0.005);
    let mut w = World::new(Vec2::ZERO);
    let a = w
        .insert(Body::dynamic(Shape::circle(1.), Vec2::ZERO))
        .unwrap();
    let b = w
        .insert(Body::dynamic(Shape::circle(1.), Vec2::ZERO))
        .unwrap();
    ticks(&mut w, 10);
    let a = w.body(a).unwrap();
    let b = w.body(b).unwrap();
    close(a.position.distance(b.position), 2.0, 0.005);
    assert_eq!(a.velocity, Vec2::ZERO);
    assert_eq!(b.velocity, Vec2::ZERO);
}

#[test]
fn rotating_convex_comes_to_rest_on_box() {
    let mut w = World::default();
    w.insert(Body::fixed(Shape::rectangle(30., 1.), Vec2::new(0., 5.)))
        .unwrap();
    let triangle =
        Shape::convex(&[Vec2::new(-1., 0.), Vec2::new(1., 0.), Vec2::new(0., -1.)]).unwrap();
    let mut b = Body::dynamic(triangle, Vec2::ZERO);
    b.angle = 0.4;
    b.angular_velocity = 0.4;
    let id = w.insert(b).unwrap();
    ticks(&mut w, 480);
    let b = w.body(id).unwrap();
    assert!(b.velocity.length() < 0.01, "{b:?}");
    assert!(b.angular_velocity.abs() < 0.01, "{b:?}");
    close(b.aabb().max.y, 4.5, 0.01);
}

#[test]
fn moving_kinematic_floor_carries_box() {
    let mut w = World::default();
    let mut conveyor = Body::kinematic(Shape::rectangle(30., 1.), Vec2::Y);
    conveyor.velocity = Vec2::X;
    let id = w.insert(conveyor).unwrap();
    let block = w
        .insert(Body::dynamic(Shape::rectangle(1., 1.), Vec2::ZERO))
        .unwrap();
    ticks(&mut w, 120);
    close(w.body(id).unwrap().position.x, 2., 1e-4);
    close(w.body(block).unwrap().velocity.x, 1., 1e-3);
    assert!(w.body(block).unwrap().position.x > 1.7);
}

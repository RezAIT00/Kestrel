use glam::Vec2;
use kestrel_physics2d::*;

#[test]
fn one_second_at_sixty_hz_and_failed_tick_retry() {
    let mut w = World::default();
    w.settings.max_steps = 60;
    let report = w.advance(1.).unwrap();
    assert_eq!(report.steps, 60);
    assert_eq!(report.dropped_seconds, 0.);
    assert_eq!(report.alpha, 0.);
    let id = w
        .insert(Body::dynamic(Shape::circle(0.25), Vec2::ZERO))
        .unwrap();
    w.body_mut(id).unwrap().force = Vec2::NAN;
    assert_eq!(w.advance(w.settings.dt), Err(Error::InvalidBody));
    w.body_mut(id).unwrap().force = Vec2::ZERO;
    assert_eq!(w.advance(0.).unwrap().steps, 1);
}

#[test]
fn static_friction_stops_subthreshold_force_without_drift() {
    let mut w = World::default();
    w.insert(Body::fixed(Shape::rectangle(30., 1.), Vec2::Y))
        .unwrap();
    let id = w
        .insert(Body::dynamic(Shape::rectangle(1., 1.), Vec2::ZERO))
        .unwrap();
    for _ in 0..600 {
        w.body_mut(id).unwrap().force = Vec2::X;
        w.step().unwrap();
    }
    let b = w.body(id).unwrap();
    assert!(b.position.length() < 1e-4, "{b:?}");
    assert!(b.velocity.length() < 1e-5);
    assert!(b.angle.abs() < 1e-4);
}

#[test]
fn ballistic_circle_sweeps_fixed_walls_in_order_of_arrival() {
    for reverse in [false, true] {
        let mut w = World::new(Vec2::ZERO);
        let mut shot = Body::dynamic(Shape::circle(0.1), Vec2::ZERO);
        shot.velocity = Vec2::X * 1200.;
        shot.restitution = 1.;
        shot.continuous = true;
        let id = w.insert(shot).unwrap();
        let mut trigger = Body::fixed(Shape::rectangle(0.02, 5.), Vec2::X);
        trigger.sensor = true;
        w.insert(trigger).unwrap();
        let mut ignored = Body::fixed(Shape::circle(0.5), Vec2::X * 2.);
        ignored.layers.mask = 0;
        w.insert(ignored).unwrap();
        let near = Body::fixed(Shape::rectangle(0.02, 4.), Vec2::X * 4.);
        let far = Body::fixed(Shape::circle(0.5), Vec2::X * 8.);
        let wall = if reverse {
            w.insert(far).unwrap();
            w.insert(near).unwrap()
        } else {
            let wall = w.insert(near).unwrap();
            w.insert(far).unwrap();
            wall
        };
        w.step().unwrap();
        let b = w.body(id).unwrap();
        assert!((b.position.x - 3.89).abs() < 1e-4, "{b:?}");
        assert!((b.velocity.x + 1200.).abs() < 1e-3, "{b:?}");
        assert_eq!(w.contacts().len(), 1);
        assert_eq!(w.contacts()[0].b, wall);
        w.step().unwrap();
        assert!(w.body(id).unwrap().position.x < 0.);
        assert!(w.contacts().is_empty());
    }
}

#[test]
fn continuous_circle_keeps_tangential_motion_under_gravity() {
    let mut w = World::default();
    w.insert(Body::fixed(Shape::rectangle(1000., 1.), Vec2::Y))
        .unwrap();
    let mut b = Body::dynamic(Shape::circle(0.5), Vec2::ZERO);
    b.continuous = true;
    b.velocity = Vec2::X * 30.;
    b.friction = 0.;
    let id = w.insert(b).unwrap();
    for _ in 0..60 {
        w.step().unwrap();
    }
    assert!((w.body(id).unwrap().position.x - 30.).abs() < 0.001);
}

#[test]
fn discrete_rebound_integrates_free_flight_then_separation() {
    let mut w = World::new(Vec2::ZERO);
    w.settings.dt = 0.1;
    let mut ball = Body::dynamic(Shape::circle(0.5), Vec2::ZERO);
    ball.velocity = Vec2::X * 4.;
    ball.restitution = 0.5;
    let id = w.insert(ball).unwrap();
    w.insert(Body::fixed(Shape::rectangle(1., 2.), Vec2::X * 1.3))
        .unwrap();
    w.step().unwrap();
    let ball = w.body(id).unwrap();
    // 0.075 s to reach the wall, then 0.025 s of rebound at 2 m/s.
    assert!((ball.position.x - 0.25).abs() < 1e-5, "{ball:?}");
    assert!((ball.velocity.x + 2.0).abs() < 1e-5);
}

#[test]
fn oriented_box_manifolds_agree_with_independent_projection_intervals() {
    fn radius(pose: Pose, half: Vec2, axis: Vec2) -> f32 {
        let local_x = Vec2::from_angle(pose.angle);
        axis.dot(local_x).abs() * half.x + axis.dot(local_x.perp()).abs() * half.y
    }
    let mut w = World::new(Vec2::ZERO);
    let half_a = Vec2::new(1.25, 0.7);
    let half_b = Vec2::new(0.7, 0.25);
    let mut a = Body::fixed(
        Shape::Box {
            half_extents: half_a,
        },
        Vec2::ZERO,
    );
    a.sensor = true;
    let a = w.insert(a).unwrap();
    let b = w
        .insert(Body::fixed(
            Shape::Box {
                half_extents: half_b,
            },
            Vec2::ZERO,
        ))
        .unwrap();
    for i in 0..2048 {
        let t = i as f32;
        w.body_mut(a).unwrap().angle = (0.21 * t).sin();
        w.body_mut(b).unwrap().angle = (0.39 * t).cos();
        w.body_mut(b).unwrap().position = Vec2::new((0.65 * t).cos(), (0.12 * t).sin()) * 1.5;
        let p = w.body(a).unwrap().pose();
        let q = w.body(b).unwrap().pose();
        let x = Vec2::from_angle(p.angle);
        let y = Vec2::from_angle(q.angle);
        let min_overlap = [x, x.perp(), y, y.perp()]
            .into_iter()
            .map(|n| {
                radius(p, half_a, n) + radius(q, half_b, n) - n.dot(p.position - q.position).abs()
            })
            .fold(f32::INFINITY, f32::min);
        w.step().unwrap();
        if min_overlap.abs() > 1e-5 {
            assert_eq!(
                w.contacts().len(),
                usize::from(min_overlap > 0.0),
                "poses {p:?} {q:?}"
            );
        }
        if let Some(c) = w.contacts().first() {
            assert!(c.normal.is_normalized());
            assert!((q.position - p.position).dot(c.normal) >= -1e-4);
            assert!((1..=2).contains(&c.points().len()));
        }
    }
}

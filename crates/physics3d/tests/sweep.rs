use glam::{Quat, Vec3};
use kestrel_physics3d::{Body, Joint, JointKind, QueryFilter, Shape, World};

fn close(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 0.0001, "{a:?} != {b:?}");
}

#[test]
fn sphere_sweep_respects_oriented_faces_rounded_edges_and_corners() {
    let mut w = World::new();
    let q = Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.9);
    let center = Vec3::new(2., 3., -4.);
    let b = w
        .add_body(Body::fixed(Shape::cuboid(Vec3::ONE), center).with_rotation(q))
        .unwrap();
    let cast = |y, z| {
        w.sweep_sphere(
            center + q * Vec3::new(-5., y, z),
            0.5,
            q * Vec3::X * 5.,
            10.,
            QueryFilter::default(),
        )
    };
    let face = cast(0., 0.).unwrap();
    assert_eq!(face.body, b);
    assert!((face.distance - 3.5).abs() < 0.0001);
    close(face.normal, -(q * Vec3::X));
    close(face.point, center - q * Vec3::X);
    let edge = cast(1.3, 0.).unwrap();
    assert!((edge.distance - 3.6).abs() < 0.0001);
    close(edge.point, center + q * Vec3::new(-1., 1., 0.));
    close(edge.normal, q * Vec3::new(-0.8, 0.6, 0.));
    let corner = cast(1.2, 1.3).unwrap();
    close(corner.point, center + q * Vec3::new(-1., 1., 1.));
    assert!((corner.distance - (4.0 - 0.12f32.sqrt())).abs() < 0.0001);
    assert!(
        cast(1.4, 1.4).is_none(),
        "an expanded box falsely includes rounded-corner misses"
    );
}

#[test]
fn round_targets_plane_initial_overlap_and_filtering() {
    let mut w = World::new();
    let a = w
        .add_body(Body::fixed(Shape::sphere(1.), Vec3::X * 3.).sensor())
        .unwrap();
    let b = w
        .add_body(Body::fixed(Shape::capsule(1., 0.5), Vec3::X * 5.))
        .unwrap();
    let c = w
        .add_body(Body::fixed(Shape::plane(-Vec3::X), Vec3::X * 7.))
        .unwrap();
    let filter = QueryFilter::default();
    let hits = w.sweep_sphere_all(Vec3::ZERO, 0.5, Vec3::X * 42., 10., filter);
    assert_eq!(hits.iter().map(|h| h.body).collect::<Vec<_>>(), [a, b, c]);
    assert_eq!(
        hits.iter().map(|h| h.distance).collect::<Vec<_>>(),
        [1.5, 4., 6.5]
    );
    close(hits[1].point, Vec3::X * 4.5);
    let filtered = QueryFilter {
        include_sensors: false,
        exclude: Some(b),
        ..filter
    };
    assert_eq!(
        w.sweep_sphere(Vec3::ZERO, 0.5, Vec3::X, 6.5, filtered)
            .unwrap()
            .body,
        c
    );
    assert!(
        w.sweep_sphere(Vec3::ZERO, 0.5, Vec3::X, 6.49, filtered)
            .is_none()
    );
    let hit = w
        .sweep_sphere(Vec3::X * 2., 0.5, Vec3::Y, 1., filter)
        .unwrap();
    assert_eq!(hit.distance, 0.);
    assert_eq!(hit.normal, -Vec3::Y);
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(
            w.sweep_sphere(Vec3::ZERO, bad, Vec3::X, 9., filter)
                .is_none()
        );
    }
    assert!(
        w.sweep_sphere(Vec3::ZERO, 1., Vec3::ZERO, 9., filter)
            .is_none()
    );
}

fn shot() -> Body {
    Body::dynamic(Shape::sphere(0.1), Vec3::new(-4., 0., 0.), 1.)
        .with_continuous(true)
        .with_velocity(Vec3::X * 700.)
        .with_material(0., 0.8)
}

#[test]
fn high_speed_sphere_hits_first_solid_and_rebounds_on_next_tick() {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    let wall = Shape::cuboid(Vec3::new(0.01, 1., 1.));
    w.add_body(Body::fixed(wall, Vec3::X * 3.)).unwrap();
    w.add_body(Body::fixed(wall, Vec3::X * -3.).sensor())
        .unwrap();
    w.add_body(Body::fixed(wall, Vec3::X * -2.).with_filter(2, 0))
        .unwrap();
    let first = w.add_body(Body::fixed(wall, Vec3::ZERO)).unwrap();
    let id = w.add_body(shot()).unwrap();
    w.step(1. / 60.).unwrap();
    let b = w.body(id).unwrap();
    assert!((b.position.x + 0.11).abs() < 0.0001, "{b:?}");
    assert!(b.linear_velocity.x < -500.);
    assert_eq!(w.contacts().len(), 1);
    assert_eq!(w.contacts()[0].a, first);
    w.step(1. / 60.).unwrap();
    assert!(w.body(id).unwrap().position.x < -3.);
}

#[test]
fn joint_exclusions_and_moving_away_from_initial_contact() {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    w.add_body(Body::fixed(Shape::plane(Vec3::X), Vec3::X * -4.1))
        .unwrap();
    let obstacle = w
        .add_body(Body::fixed(Shape::sphere(0.5), Vec3::ZERO))
        .unwrap();
    let id = w.add_body(shot()).unwrap();
    w.add_joint(Joint::new(obstacle, id, JointKind::Rope(100.)))
        .unwrap();
    w.step(1. / 60.).unwrap();
    assert!(w.body(id).unwrap().position.x > 6.);
}

#[test]
fn many_directions_match_exact_overlaps_without_early_corner_hits() {
    let mut w = World::new();
    w.add_body(
        Body::fixed(Shape::cuboid(Vec3::new(0.87, 0.7, 1.2)), Vec3::ZERO)
            .with_rotation(Quat::from_rotation_z(0.41) * Quat::from_rotation_y(-0.25)),
    )
    .unwrap();
    let f = QueryFilter::default();
    for i in 0..160 {
        let angle = (i as f32) * 0.797;
        let start = Vec3::new(3. * angle.cos(), (angle * 7.).sin() * 3., 3. * angle.sin());
        let dir = -start.normalize();
        let hit = w.sweep_sphere(start, 0.3, dir, 10., f).unwrap();
        assert!((hit.normal.length() - 1.0).abs() < 0.0001);
        assert!(
            w.overlap_sphere(hit.center - dir * 0.001, 0.3, f)
                .unwrap()
                .is_empty()
        );
        assert!(
            !w.overlap_sphere(hit.center + dir * 0.001, 0.3, f)
                .unwrap()
                .is_empty()
        );
    }
}

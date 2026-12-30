use glam::{Quat, Vec3};
use kestrel_physics3d::{Body, Contact, EventKind, PhysicsError, QueryFilter, Shape, World};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

fn contacts(a: Body, b: Body) -> Vec<Contact> {
    let mut w = World::new();
    w.gravity = Vec3::ZERO;
    w.add_body(a.sensor()).unwrap();
    w.add_body(b).unwrap();
    w.step(1.0 / 60.0).unwrap();
    w.contacts().to_vec()
}

fn fixed(shape: Shape, p: Vec3) -> Body {
    Body::fixed(shape, p)
}

#[test]
fn sphere_box_face_corner_and_inside_contacts() {
    let q = Quat::from_rotation_z(0.7);
    let b = fixed(Shape::cuboid(Vec3::ONE), Vec3::ZERO).with_rotation(q);
    for (center, normal, depth) in [
        (Vec3::X * 1.2, Vec3::X, 0.3),
        (
            Vec3::new(1.3, 1.3, 0.0),
            Vec3::new(1.0, 1.0, 0.0).normalize(),
            0.5 - 0.3 * 2.0_f32.sqrt(),
        ),
        (Vec3::new(0.2, -0.8, 0.1), -Vec3::Y, 0.7),
    ] {
        let ball = fixed(Shape::sphere(0.5), q * center);
        let a = contacts(b.clone(), ball.clone());
        let reversed = contacts(ball, b.clone());
        assert_eq!(a.len(), 1);
        assert!(a[0].normal.distance(q * normal) < 1e-5);
        assert!((a[0].penetration - depth).abs() < 1e-5);
        assert!(reversed[0].normal.distance(-a[0].normal) < 1e-5);
        assert!(reversed[0].point.distance(a[0].point) < 1e-5);
    }
    assert!(contacts(b, fixed(Shape::sphere(0.5), q * Vec3::splat(1.4))).is_empty());
}

#[test]
fn rotated_boxes_require_narrow_phase_and_yield_distributed_face_contacts() {
    let q = Quat::from_rotation_y(FRAC_PI_4);
    let bar = |p| fixed(Shape::cuboid(Vec3::new(2.0, 0.5, 0.15)), p).with_rotation(q);
    let mut w = World::new();
    w.add_body(bar(Vec3::ZERO).sensor()).unwrap();
    let b = w.add_body(bar(q * Vec3::Z)).unwrap();
    let stats = w.step(0.01).unwrap();
    assert_eq!(stats.candidate_pairs, 1);
    assert!(w.contacts().is_empty());
    w.body_mut(b).unwrap().position = q * Vec3::Z * 0.2;
    w.step(0.01).unwrap();
    assert_eq!(w.contacts().len(), 4);
    for c in w.contacts() {
        assert!((c.penetration - 0.1).abs() < 1e-5);
        assert!(c.normal.distance(q * Vec3::Z) < 1e-5);
    }
    assert_eq!(w.events().len(), 1);
    w.step(0.01).unwrap();
    assert!(w.events().is_empty());
    w.body_mut(b).unwrap().mask = 0;
    w.step(0.01).unwrap();
    assert_eq!(w.events()[0].kind, EventKind::Stopped);
}

#[test]
fn capsule_segment_interior_parallel_and_endpoint_features() {
    let capsule = |p| fixed(Shape::capsule(1.0, 0.25), p);
    let a = capsule(Vec3::ZERO);
    let parallel = contacts(a.clone(), capsule(Vec3::new(0.4, 0.25, 0.0)));
    assert_eq!(parallel.len(), 2);
    assert!((parallel[0].penetration - 0.1).abs() < 1e-5);
    assert!((parallel[0].point.y - parallel[1].point.y).abs() > 1.7);
    let cross = contacts(
        a.clone(),
        capsule(Vec3::Z * 0.35).with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
    );
    assert_eq!(cross.len(), 1);
    assert!(cross[0].normal.distance(Vec3::Z) < 1e-5);
    let top = contacts(a.clone(), fixed(Shape::sphere(0.5), Vec3::Y * 1.65));
    assert!(top[0].normal.distance(Vec3::Y) < 1e-5);
    assert!((top[0].penetration - 0.1).abs() < 1e-5);
    let block = fixed(Shape::cuboid(Vec3::splat(0.25)), Vec3::X * 0.4);
    let shaft = contacts(block.clone(), a);
    assert_eq!(shaft.len(), 2);
    assert!(shaft[0].normal.distance(-Vec3::X) < 1e-5);
    let embedded = contacts(block, capsule(Vec3::X * 0.3));
    assert!((embedded[0].penetration - 0.4).abs() < 1e-5);
    assert!(embedded[0].normal.distance(-Vec3::X) < 1e-5);
    let corner = contacts(
        fixed(Shape::cuboid(Vec3::splat(0.25)), Vec3::ZERO),
        capsule(Vec3::new(0.45, 0.0, 0.45)),
    );
    assert!(corner.is_empty());
}

#[test]
fn degenerate_capsules_and_coincident_centers_have_finite_normals() {
    let shapes = [
        Shape::capsule(0.0, 0.25),
        Shape::capsule(1.0, 0.25),
        Shape::sphere(0.25),
        Shape::cuboid(Vec3::splat(0.25)),
    ];
    for a in shapes {
        for b in shapes {
            let hits = contacts(fixed(a, Vec3::ZERO), fixed(b, Vec3::ZERO));
            assert!(!hits.is_empty(), "{a:?} {b:?}");
            for c in hits {
                assert!(c.normal.is_normalized() && c.point.is_finite() && c.penetration > 0.0);
            }
        }
    }
}

#[test]
fn ray_hits_are_sorted_filtered_and_current_without_a_step() {
    let mut w = World::new();
    let ground = w
        .add_body(fixed(Shape::plane(Vec3::Y), Vec3::ZERO))
        .unwrap();
    let ball = w
        .add_body(
            fixed(Shape::sphere(1.0), Vec3::Y * 2.0)
                .sensor()
                .with_filter(2, 0),
        )
        .unwrap();
    let another = w
        .add_body(fixed(Shape::sphere(1.0), Vec3::Y * 2.0))
        .unwrap();
    let origin = Vec3::Y * 5.0;
    let f = QueryFilter::default();
    let hits = w.raycast_all(origin, -Vec3::Y * 0.2, f32::INFINITY, f);
    assert_eq!(
        hits.iter().map(|h| h.body).collect::<Vec<_>>(),
        [ball, another, ground]
    );
    assert_eq!(hits[0].distance, 2.0);
    assert_eq!(hits[2].distance, 5.0);
    assert_eq!(hits[0].normal, Vec3::Y);
    assert!(w.raycast(origin, -Vec3::Y, 1.99, f).is_none());
    let filtered = QueryFilter {
        include_sensors: false,
        exclude: Some(another),
        ..f
    };
    assert_eq!(
        w.raycast(origin, -Vec3::Y, 5.0, filtered).unwrap().body,
        ground
    );
    w.body_mut(another).unwrap().position = Vec3::X * 10.0;
    assert_eq!(w.overlap_sphere(Vec3::Y * 2.0, 0.1, f).unwrap(), [ball]);
    assert_eq!(
        w.overlap_aabb(
            Vec3::splat(-0.5),
            Vec3::splat(2.0),
            QueryFilter { mask: 1, ..f }
        )
        .unwrap(),
        [ground]
    );
    assert_eq!(
        w.overlap_shape(
            Shape::capsule(0.5, 0.1),
            Vec3::Y,
            Quat::IDENTITY,
            QueryFilter { mask: 2, ..f }
        )
        .unwrap(),
        [ball]
    );
    assert_eq!(
        w.overlap_sphere(Vec3::ZERO, -1.0, f),
        Err(PhysicsError::InvalidShape)
    );
}

#[test]
fn raycast_local_slabs_caps_and_rotated_halfspace() {
    let f = QueryFilter::default();
    let q = Quat::from_rotation_x(0.8) * Quat::from_rotation_y(0.6);
    let center = Vec3::new(1.0, 2.0, -1.0);
    for (shape, dir, distance) in [
        (Shape::cuboid(Vec3::new(0.25, 0.5, 1.0)), Vec3::X, 2.75),
        (Shape::plane(Vec3::Y), Vec3::Y, 3.0),
        (Shape::capsule(1.0, 0.25), Vec3::Y, 1.75),
        (Shape::capsule(1.0, 0.25), -Vec3::Y, 1.75),
        (Shape::capsule(1.0, 0.25), Vec3::X, 2.75),
        (Shape::capsule(0.0, 0.25), Vec3::Z, 2.75),
        (Shape::sphere(0.25), Vec3::Z, 2.75),
    ] {
        let mut w = World::new();
        w.add_body(fixed(shape, center).with_rotation(q)).unwrap();
        let n = q * dir;
        let hit = w.raycast(center + n * 3.0, -n, 5.0, f).unwrap();
        assert!((hit.distance - distance).abs() < 1e-4, "{shape:?} {hit:?}");
        assert!(hit.normal.distance(n) < 1e-4, "{shape:?} {hit:?}");
        assert!(hit.point.distance(center + n * (3.0 - distance)) < 1e-4);
        let inside = w.raycast(center, n, 0.0, f).unwrap();
        assert_eq!(inside.distance, 0.0);
        assert!(inside.normal.distance(-n) < 1e-5);
        assert!(w.raycast(center + n * 3.0, n, 10.0, f).is_none());
    }
}

#[test]
fn rays_parallel_tangent_outside_and_invalid() {
    let mut w = World::new();
    let f = QueryFilter::default();
    w.add_body(fixed(Shape::capsule(1.0, 0.5), Vec3::ZERO))
        .unwrap();
    let hit = w
        .raycast(Vec3::new(0.5, 0.0, 2.0), -Vec3::Z, 2.0, f)
        .unwrap();
    assert!((hit.distance - 2.0).abs() < 1e-6);
    assert_eq!(hit.normal, Vec3::X);
    assert!(
        w.raycast(Vec3::new(0.6, 4.0, 0.0), -Vec3::Y, 8.0, f)
            .is_none()
    );
    assert!(
        w.raycast(Vec3::new(0.0, 4.0, 0.0), Vec3::X, 8.0, f)
            .is_none()
    );
    assert!(w.raycast(Vec3::ZERO, Vec3::ZERO, 1.0, f).is_none());
    assert!(w.raycast(Vec3::ZERO, Vec3::X, -1.0, f).is_none());
    assert!(w.raycast(Vec3::ZERO, Vec3::X, f32::NAN, f).is_none());
    assert!(w.raycast(Vec3::NAN, Vec3::X, 1.0, f).is_none());
    w.add_body(fixed(Shape::cuboid(Vec3::ONE), Vec3::ZERO))
        .unwrap();
    w.add_body(fixed(Shape::plane(Vec3::Y), Vec3::ZERO))
        .unwrap();
    assert!(w.raycast(Vec3::Y * 3.0, Vec3::Z, 10.0, f).is_none());
}

#[test]
fn kinematic_angular_velocity_generates_contact_motion() {
    let mut w = World::new();
    let mut turntable = Body::kinematic(Shape::cuboid(Vec3::new(3.0, 0.5, 3.0)), -Vec3::Y * 0.5);
    turntable.angular_velocity = Vec3::Y;
    let k = w.add_body(turntable).unwrap();
    let b = w
        .add_body(Body::dynamic(
            Shape::sphere(0.5),
            Vec3::new(1.0, 0.5, 0.0),
            1.0,
        ))
        .unwrap();
    w.step(1.0 / 60.0).unwrap();
    assert_eq!(w.body(k).unwrap().angular_velocity, Vec3::Y);
    assert!(w.body(b).unwrap().linear_velocity.z < -0.05);
    assert!(w.body(k).unwrap().rotation.is_normalized());
}

#[test]
fn skew_rods_separate_only_on_edge_cross_axis() {
    let q = Quat::from_rotation_x(0.3) * Quat::from_rotation_y(0.5);
    let n = q * Vec3::Z;
    let mut w = World::new();
    let rod = fixed(Shape::cuboid(Vec3::new(1.0, 0.08, 0.08)), Vec3::ZERO)
        .with_rotation(q * Quat::from_rotation_x(FRAC_PI_4));
    w.add_body(rod.sensor()).unwrap();
    let other = fixed(Shape::cuboid(Vec3::new(0.08, 1.0, 0.08)), n * 0.25)
        .with_rotation(q * Quat::from_rotation_y(FRAC_PI_4));
    let b = w.add_body(other).unwrap();
    let stats = w.step(0.01).unwrap();
    assert_eq!(stats.candidate_pairs, 1);
    assert_eq!(stats.contacts, 0);
    w.body_mut(b).unwrap().position = n * 0.21;
    w.step(0.01).unwrap();
    assert_eq!(w.contacts().len(), 1);
    let hit = w.contacts()[0];
    assert!(hit.normal.distance(n) < 1e-5);
    assert!(hit.point.distance(0.105 * n) < 1e-5);
    assert!((hit.penetration - (0.16 * 2.0_f32.sqrt() - 0.21)).abs() < 1e-5);
}

#[test]
fn nearly_parallel_capsules_can_cross_off_center() {
    let shaft = Shape::capsule(1.0, 0.0001);
    let a = fixed(shaft, Vec3::ZERO);
    let b = fixed(shaft, Vec3::X * 0.0005).with_rotation(Quat::from_rotation_z(0.0006));
    let hits = contacts(a, b);
    assert_eq!(hits.len(), 1);
    assert!((hits[0].point.y - 5.0 / 6.0).abs() < 1e-4);
    assert!((hits[0].penetration - 0.0002).abs() < 1e-6);
}

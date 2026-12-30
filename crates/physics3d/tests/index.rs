use glam::{Quat, Vec3, vec3};
use kestrel_physics3d::{Body, Capsule, QueryFilter, Shape, World};
#[test]
fn snapshots_match_linear_queries_through_rotations_and_parallel_slabs() {
    let mut world = World::new();
    let f = QueryFilter {
        include_sensors: false,
        ..Default::default()
    };
    assert!(world.query_index(f).is_empty());
    world
        .add_body(Body::fixed(Shape::plane(Vec3::Y), Vec3::NEG_Y))
        .unwrap();
    for i in 0..121 {
        let t = i as f32;
        let p = vec3((i % 11 - 5) as f32, t.sin(), (i / 11 - 5) as f32);
        let shape = match i % 3 {
            0 => Shape::cuboid(vec3(0.3, 0.75, 0.26)),
            1 => Shape::capsule(0.35, 0.22),
            _ => Shape::sphere(0.36),
        };
        let mut b = Body::fixed(shape, p);
        b.rotation = Quat::from_rotation_x(t) * Quat::from_rotation_z(t * 0.23);
        b.is_sensor = i % 8 == 0;
        world.add_body(b).unwrap();
    }
    let index = world.query_index(f);
    assert_eq!(index.len(), 106);
    for i in 0..300 {
        let a = i as f32 * 0.3731;
        let p = vec3(a.cos() * 5.6, (a * 0.6).cos() * 2., (a * 0.72).sin() * 5.9);
        let dir = match i % 4 {
            0 => Vec3::X,
            1 => Vec3::NEG_Y,
            2 => Vec3::Z,
            _ => -p,
        };
        let q = Quat::from_rotation_x(a);
        let c = Capsule {
            center: p,
            arm: q * Vec3::Y * 0.32,
            radius: 0.29,
        };
        assert_eq!(world.raycast(p, dir, 50., f), index.raycast(p, dir, 50.));
        assert_eq!(
            world.sweep_capsule(c, dir, 13., f),
            index.sweep_capsule(c, dir, 13.)
        );
        assert_eq!(
            !world
                .overlap_shape(Shape::capsule(0.32, 0.29), p, q, f)
                .unwrap()
                .is_empty(),
            index.overlaps_capsule(c)
        );
    }
}
#[test]
fn static_filter_and_frozen_poses_survive_world_edits() {
    let mut w = World::new();
    let id = w
        .add_body(Body::fixed(Shape::sphere(1.), Vec3::X * 3.))
        .unwrap();
    w.add_body(Body::kinematic(Shape::sphere(0.1), Vec3::X))
        .unwrap();
    let index = w.static_index(QueryFilter::default());
    w.remove_body(id);
    assert_eq!(index.len(), 1);
    assert_eq!(
        index
            .raycast(Vec3::ZERO, Vec3::X, f32::INFINITY)
            .unwrap()
            .body,
        id
    );
    assert!(w.static_index(QueryFilter::default()).is_empty());
}

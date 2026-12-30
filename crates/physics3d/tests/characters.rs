use glam::{Quat, Vec3, vec3};
use kestrel_physics3d::{
    Body, BodyId, Capsule, CharacterController as Walker, QueryFilter, Shape, World,
};

fn fixed(w: &mut World, shape: Shape, pos: Vec3, rotation: Quat) -> BodyId {
    let mut body = Body::fixed(shape, pos);
    body.rotation = rotation;
    w.add_body(body).unwrap()
}
fn ground(w: &mut World) -> BodyId {
    fixed(w, Shape::plane(Vec3::Y), Vec3::ZERO, Quat::IDENTITY)
}
fn block(w: &mut World, pos: Vec3, half: Vec3) -> BodyId {
    fixed(w, Shape::cuboid(half), pos, Quat::IDENTITY)
}
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.002, "{a} differs from {b}");
}
const F: QueryFilter = QueryFilter {
    mask: u32::MAX,
    include_sensors: true,
    exclude: None,
};

#[test]
fn impact_at_middle_of_shaft_cannot_be_missed_by_large_steps() {
    let mut w = World::new();
    let a = block(&mut w, vec3(2., 1.07, 0.), vec3(0.001, 0.012, 1.));
    let b = fixed(
        &mut w,
        Shape::sphere(0.1),
        vec3(4., 0.8, 0.),
        Quat::IDENTITY,
    );
    let c = fixed(
        &mut w,
        Shape::capsule(0.48, 0.12),
        vec3(6., 1., 0.),
        Quat::from_rotation_x(1.57),
    );
    let cap = Walker::default().capsule(Vec3::ZERO);
    let hits = w.sweep_capsule_all(cap, Vec3::X * 20., 100., F);
    assert_eq!(hits.iter().map(|h| h.body).collect::<Vec<_>>(), [a, b, c]);
    close(hits[0].distance, 2. - 0.001 - cap.radius);
    close(hits[1].distance, 4. - 0.1 - cap.radius);
    close(hits[2].distance, 6. - 0.12 - cap.radius);
    assert!(hits.iter().all(|h| h.normal.dot(-Vec3::X) > 0.9999));
    let hit = w
        .sweep_capsule(
            cap,
            Vec3::X,
            4.,
            QueryFilter {
                exclude: Some(a),
                ..F
            },
        )
        .unwrap();
    assert_eq!(hit.body, b);
    assert!(w.sweep_capsule(cap, Vec3::ZERO, 100., F).is_none());
    assert!(w.sweep_capsule(cap, Vec3::X, 1.5, F).is_none());
    assert!(
        w.sweep_capsule(
            Capsule {
                arm: Vec3::NAN,
                ..cap
            },
            Vec3::X,
            100.,
            F
        )
        .is_none()
    );
}

#[test]
fn rotated_sweeps_bracket_the_exact_overlap_boundary() {
    let mut w = World::new();
    for shape in [
        Shape::cuboid(vec3(1., 0.5, 0.2)),
        Shape::capsule(0.66, 0.21),
        Shape::sphere(0.61),
    ] {
        let id = fixed(
            &mut w,
            shape,
            Vec3::ZERO,
            Quat::from_rotation_z(0.67) * Quat::from_rotation_x(0.52),
        );
        for i in 0..128 {
            let a = i as f32 * 2.39996;
            let dir = vec3(a.cos(), (a * 0.41).cos(), a.sin()).normalize();
            let q = Quat::from_rotation_z(a) * Quat::from_rotation_y(a * 0.91);
            let cap = Capsule {
                arm: q * Vec3::Y * 0.63,
                center: -dir * 4.,
                radius: 0.23,
            };
            let hit = w.sweep_capsule(cap, dir, 4., F).expect("must cross target");
            assert!(hit.normal.dot(dir) < 0.);
            let overlap = |s| {
                !w.overlap_shape(Shape::capsule(0.63, 0.23), hit.center + dir * s, q, F)
                    .unwrap()
                    .is_empty()
            };
            assert!(
                !overlap(-0.0005) && overlap(0.0005),
                "{shape:?} #{i} {hit:?}"
            );
        }
        w.remove_body(id);
    }
}
#[test]
fn glides_along_walls_and_stops_at_a_corner_without_tunneling() {
    let mut w = World::new();
    let floor = ground(&mut w);
    let wall = block(&mut w, vec3(3., 1., 0.), vec3(0.01, 1., 5.));
    block(&mut w, vec3(0., 1., 4.), vec3(10., 1., 0.01));
    let c = Walker::default();
    let h = c
        .slide(&w, Vec3::ZERO, vec3(42., -0.01, 15.), true, F)
        .unwrap();
    assert_eq!(h.ground, Some(floor));
    assert_eq!(h.wall, Some(wall));
    close(h.feet.x, 2.99 - c.radius);
    close(h.feet.z, 3.99 - c.radius);
    close(h.feet.y, 0.);
    let back = c.slide(&w, h.feet, vec3(-1., -0.02, -1.), true, F).unwrap();
    close(h.feet.x - back.feet.x, 1.);
    close(h.feet.z - back.feet.z, 1.);
}

#[test]
fn low_ceiling_stops_a_jump_and_sensors_are_ignored() {
    let mut w = World::new();
    ground(&mut w);
    let ceiling = block(&mut w, vec3(0., 2.4, 0.), vec3(4., 0.1, 4.));
    let mut trigger = Body::fixed(Shape::sphere(2.), Vec3::Y);
    trigger.is_sensor = true;
    w.add_body(trigger).unwrap();
    let c = Walker::default();
    let jump = c.slide(&w, Vec3::ZERO, vec3(1., 10., 0.), true, F).unwrap();
    assert_eq!(jump.ceiling, Some(ceiling));
    assert!(jump.ground.is_none());
    close(jump.feet.y, 2.3 - c.height);
    close(jump.feet.x, 1.);
    let back = c.slide(&w, jump.feet, vec3(1., -5., 0.), false, F).unwrap();
    close(back.feet.x, 2.);
    close(back.feet.y, 0.);
}
#[test]
fn climbs_three_risers_descends_and_rejects_a_tall_block() {
    let mut w = World::new();
    ground(&mut w);
    for i in 0..3 {
        let h = (i + 1) as f32 * 0.12;
        block(&mut w, vec3(1.5 + i as f32, h, 0.), vec3(0.5, h, 1.));
    }
    block(&mut w, vec3(4.5, 0.6, 0.), vec3(0.5, 0.6, 1.));
    let c = Walker {
        snap: 0.3,
        ..Walker::default()
    };
    let mut p = Vec3::ZERO;
    let mut steps = 0;
    for _ in 0..100 {
        let h = c.slide(&w, p, vec3(0.05, -0.01, 0.), true, F).unwrap();
        if h.stepped {
            steps += 1;
        }
        p = h.feet;
    }
    close(p.x, 4. - c.radius);
    close(p.y, 0.72);
    assert!(steps >= 3);
    for _ in 0..75 {
        p = c
            .slide(&w, p, vec3(-0.05, -0.01, 0.), true, F)
            .unwrap()
            .feet;
    }
    close(p.x, 4. - c.radius - 75. * 0.05);
    close(p.y, 0.);
}
#[test]
fn a_tread_with_insufficient_headroom_is_blocked() {
    let mut w = World::new();
    ground(&mut w);
    block(&mut w, vec3(2., 0.13, 0.), vec3(1., 0.13, 1.));
    block(&mut w, vec3(1., 2.0, 0.), vec3(4., 0.1, 4.));
    let mut p = Vec3::ZERO;
    for _ in 0..80 {
        p = Walker::default()
            .slide(&w, p, vec3(0.07, -0.01, 0.), true, F)
            .unwrap()
            .feet;
    }
    assert!(p.x < 0.9 && p.y < 0.01, "{p:?}");
}
#[test]
fn follows_a_walkable_ramp_and_refuses_a_steep_face() {
    let c = Walker::default();
    for degrees in [25f32, 64.] {
        let slope = degrees.to_radians();
        let mut w = World::new();
        fixed(
            &mut w,
            Shape::plane(Vec3::Y),
            Vec3::ZERO,
            Quat::from_rotation_z(slope),
        );
        let initial = c.radius / slope.cos() - c.radius;
        let h = c
            .slide(&w, Vec3::Y * initial, vec3(1., -0.02, 0.), true, F)
            .unwrap();
        if degrees < 45. {
            close(h.feet.x, 1.);
            close(h.feet.y, initial + slope.tan());
            assert!(h.ground.is_some());
        } else {
            assert!(h.feet.x <= 0.001 && h.feet.y <= initial + 0.001, "{h:?}");
            assert!(h.ground.is_none());
        }
    }
}
#[test]
fn initial_overlap_is_corrected_and_bad_settings_fail() {
    let mut w = World::new();
    ground(&mut w);
    let c = Walker::default();
    let h = c
        .slide(&w, Vec3::NEG_Y * 0.15, Vec3::ZERO, true, F)
        .unwrap();
    close(h.correction.y, 0.15);
    close(h.feet.y, 0.);
    assert!(c.slide(&w, Vec3::ZERO, Vec3::NAN, true, F).is_err());
    assert!(Walker { height: 0.12, ..c }.validate().is_err());
}

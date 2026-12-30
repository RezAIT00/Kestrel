use glam::Vec2;
use kestrel_physics2d::*;
use std::f32::consts::FRAC_PI_4;

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} != {b}");
}

#[test]
fn queries_respect_rotation_filters_and_user_edits_before_stepping() {
    let mut w = World::default();
    let mut b = Body::fixed(Shape::rectangle(4., 0.2), Vec2::ZERO);
    b.angle = FRAC_PI_4;
    b.layers = Layers::new(8, 4);
    let id = w.insert(b).unwrap();
    let p = Vec2::new(1., -1.);
    let all = QueryFilter::default();
    assert_eq!(w.query_aabb(Aabb::new(p, p), all).unwrap(), [id]);
    assert!(w.query_point(p, all).unwrap().is_empty());
    assert!(
        w.overlap_shape(
            &Shape::circle(0.2),
            Pose {
                position: p,
                angle: 0.
            },
            all
        )
        .unwrap()
        .is_empty()
    );
    let center = Vec2::new(1., 1.);
    assert_eq!(w.query_point(center, all).unwrap(), [id]);
    assert_eq!(
        w.overlap_shape(
            &Shape::rectangle(0.25, 0.25),
            Pose {
                position: center,
                angle: 0.2
            },
            all
        )
        .unwrap(),
        [id]
    );
    assert!(
        w.query_point(
            center,
            QueryFilter {
                exclude: Some(id),
                ..all
            }
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        w.query_point(
            center,
            QueryFilter {
                layers: Layers::new(1, 8),
                ..all
            }
        )
        .unwrap()
        .is_empty()
    );
    w.body_mut(id).unwrap().sensor = true;
    assert!(w.query_point(center, all).unwrap().is_empty());
    assert_eq!(
        w.query_point(
            center,
            QueryFilter {
                include_sensors: true,
                ..all
            }
        )
        .unwrap(),
        [id]
    );
    w.body_mut(id).unwrap().position = Vec2::splat(4.);
    assert!(
        w.query_point(
            center,
            QueryFilter {
                include_sensors: true,
                ..all
            }
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn raycast_nearest_inside_tangent_and_distance_limit() {
    let mut w = World::default();
    let far = w
        .insert(Body::fixed(Shape::rectangle(1., 1.), Vec2::X * 6.))
        .unwrap();
    let target = w
        .insert(Body::fixed(Shape::circle(1.), Vec2::X * 3.))
        .unwrap();
    let f = QueryFilter::default();
    let hit = w
        .raycast(Vec2::ZERO, Vec2::X * 4., 10., f)
        .unwrap()
        .unwrap();
    assert_eq!(hit.body, target);
    close(hit.distance, 2.);
    assert_eq!(hit.point, Vec2::X * 2.);
    assert_eq!(hit.normal, Vec2::NEG_X);
    assert!(w.raycast(Vec2::ZERO, Vec2::X, 1.99, f).unwrap().is_none());
    let tangent = w.raycast(Vec2::Y, Vec2::X, 5., f).unwrap().unwrap();
    close(tangent.distance, 3.);
    assert_eq!(tangent.normal, Vec2::Y);
    let inside = w.raycast(Vec2::X * 3., Vec2::Y, 0., f).unwrap().unwrap();
    close(inside.distance, 0.);
    assert_eq!(inside.point, Vec2::X * 3.);
    let filtered = w
        .raycast(
            Vec2::ZERO,
            Vec2::X,
            10.,
            QueryFilter {
                exclude: Some(target),
                ..f
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(filtered.body, far);
    close(filtered.distance, 5.5);
    assert_eq!(
        w.raycast(Vec2::ZERO, Vec2::ZERO, 10., f),
        Err(Error::InvalidQuery)
    );
    assert_eq!(
        w.cast_circle(Vec2::ZERO, -1., Vec2::X, 10., f),
        Err(Error::InvalidQuery)
    );
    assert_eq!(
        w.query_aabb(Aabb::new(Vec2::ONE, Vec2::ZERO), f),
        Err(Error::InvalidQuery)
    );
}

#[test]
fn hull_rays_and_rounded_corner_sweeps_have_exact_normals() {
    let mut w = World::new(Vec2::ZERO);
    let hull = Shape::convex(&[
        Vec2::new(-1., -1.),
        Vec2::new(-1., 1.),
        Vec2::new(1., 1.),
        Vec2::new(1., -1.),
    ])
    .unwrap();
    let target = w.insert(Body::fixed(hull, Vec2::new(4., 0.))).unwrap();
    let f = QueryFilter::default();
    let hit = w
        .cast_circle(Vec2::new(0., 1.3), 0.5, Vec2::X, 8., f)
        .unwrap()
        .unwrap();
    close(hit.distance, 2.6);
    close(hit.normal.x, -0.8);
    close(hit.normal.y, 0.6);
    assert!(hit.point.distance(Vec2::new(3., 1.)) < 1e-5);
    let miss = w
        .cast_circle(Vec2::new(0., 1.51), 0.5, Vec2::X, 8., f)
        .unwrap();
    assert!(miss.is_none());
    w.body_mut(target).unwrap().angle = FRAC_PI_4;
    let hit = w.raycast(Vec2::Y * 0.5, Vec2::X, 8., f).unwrap().unwrap();
    close(hit.distance, 4.5 - 2.0_f32.sqrt());
    close(hit.normal.x, -FRAC_PI_4.cos());
    close(hit.normal.y, FRAC_PI_4.sin());
}

#[test]
fn character_slides_along_thin_wall_and_ignores_sensors_and_self() {
    let mut w = World::default();
    let avatar = w
        .insert(Body::kinematic(Shape::circle(0.5), Vec2::ZERO))
        .unwrap();
    let mut sensor = Body::fixed(Shape::rectangle(0.25, 10.), Vec2::X);
    sensor.sensor = true;
    w.insert(sensor).unwrap();
    w.insert(Body::fixed(Shape::rectangle(0.02, 20.), Vec2::new(3., 0.)))
        .unwrap();
    let c = Character {
        radius: 0.5,
        ..Default::default()
    };
    let f = QueryFilter {
        exclude: Some(avatar),
        include_sensors: true,
        ..Default::default()
    };
    let m = w
        .move_character(Vec2::ZERO, Vec2::new(100., 4.), c, f)
        .unwrap();
    close(m.position.x, 2.49 - c.skin);
    close(m.position.y, 4.);
    assert!(m.hit_wall && !m.grounded() && !m.hit_ceiling);
    assert_eq!(w.body(avatar).unwrap().position, Vec2::ZERO);
}

#[test]
fn character_depenetration_ground_snap_jump_and_ceiling() {
    let mut w = World::new(Vec2::ZERO);
    let floor = w
        .insert(Body::fixed(Shape::rectangle(12., 1.), Vec2::Y))
        .unwrap();
    w.insert(Body::fixed(Shape::rectangle(12., 1.), Vec2::NEG_Y * 3.))
        .unwrap();
    let f = QueryFilter::default();
    let c = Character {
        radius: 0.5,
        ..Default::default()
    };
    for y in [-0.04, 0.0, 0.2] {
        let m = w.move_character(Vec2::Y * y, Vec2::X, c, f).unwrap();
        assert_eq!(m.ground.unwrap().body, floor);
        close(m.position.y, -c.skin);
        close(m.position.x, 1.);
    }
    let jump = w
        .move_character(Vec2::ZERO, Vec2::NEG_Y * 0.02, c, f)
        .unwrap();
    assert!(!jump.grounded());
    // Initial clearance is applied before upward input.
    close(jump.position.y, -c.skin - 0.02);
    let high = w
        .move_character(Vec2::ZERO, Vec2::NEG_Y * 10., c, f)
        .unwrap();
    assert!(high.hit_ceiling);
    close(high.position.y, -2. + c.skin);
}

#[test]
fn walkable_ramp_vs_steep_slope() {
    let f = QueryFilter::default();
    let c = Character {
        radius: 0.5,
        ..Default::default()
    };
    for (angle, walkable) in [(-0.4_f32, true), (-1.1, false)] {
        let mut w = World::default();
        let normal = Vec2::from_angle(angle).rotate(Vec2::NEG_Y);
        let mut slope = Body::fixed(Shape::rectangle(20., 1.), -normal);
        slope.angle = angle;
        w.insert(slope).unwrap();
        let m = w.move_character(Vec2::ZERO, Vec2::X, c, f).unwrap();
        assert_eq!(m.grounded(), walkable, "{m:?}");
        assert_eq!(m.hit_wall, !walkable);
        if walkable {
            assert!(m.position.y < -0.25);
            assert!(m.ground.unwrap().normal.distance(normal) < 1e-4);
        } else {
            assert!(m.position.y > -0.01);
        }
    }
}

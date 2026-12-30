use glam::{Vec2, Vec3, Vec4};
use kestrel_particles::*;
use std::f32::consts::{FRAC_PI_2, PI};

fn config() -> EmitterConfig {
    EmitterConfig {
        rate: 0.,
        lifetime: Range::constant(4.),
        direction: Direction::Fixed(Vec3::X),
        ..EmitterConfig::default()
    }
}

fn near(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-5), "{a:?} != {b:?}");
}

#[test]
fn straight_alpha_size_and_spin_sample_normalized_age() {
    let curve = Curve::new([(0.25, 2.), (0.75, 0.5)]).unwrap();
    assert_eq!(curve.sample(-1.), 2.);
    assert_eq!(curve.sample(1.5), 0.5);
    assert_eq!(curve.sample(f32::NAN), 2.);
    let mut e = Emitter::new(
        EmitterConfig {
            size: Range::constant(4.),
            aspect: Vec2::new(2., 0.5),
            size_over_life: curve,
            color: Gradient::new([
                (0., Vec4::new(1., 0., 0., 1.)),
                (1., Vec4::new(0., 0., 1., 0.)),
            ])
            .unwrap(),
            spin: Range::constant(0.5 * FRAC_PI_2),
            ..config()
        },
        0,
    )
    .unwrap();
    e.emit(1);
    e.update(2.).unwrap();
    let b = e.billboards().next().unwrap();
    assert_eq!(b.color, Vec4::new(0.5, 0., 0.5, 0.5));
    assert_eq!(b.size, Vec2::new(10., 2.5));
    let (x, y) = b.half_axes(Vec3::X, Vec3::Y);
    near(x, 5. * Vec3::Y);
    near(y, -1.25 * Vec3::X);
}

#[test]
fn local_following_and_world_detachment_include_2d_roll() {
    for space in [Space::World, Space::Local] {
        let mut e = Emitter::new(EmitterConfig { space, ..config() }, 0).unwrap();
        e.set_transform(Transform::from_2d(Vec2::new(10., 20.), FRAC_PI_2))
            .unwrap();
        e.emit(1);
        e.update(1.).unwrap();
        e.set_transform(Transform::from_2d(Vec2::new(30., 40.), PI))
            .unwrap();
        let b = e.billboards().next().unwrap();
        let sprite = e.sprites_2d().next().unwrap();
        match space {
            Space::World => {
                near(b.position, Vec3::new(10., 21., 0.));
                near(b.velocity, Vec3::Y);
                assert!((sprite.rotation - FRAC_PI_2).abs() < 1e-5);
            }
            Space::Local => {
                near(e.particles()[0].position, Vec3::X);
                near(b.position, Vec3::new(29., 40., 0.));
                near(b.velocity, -Vec3::X);
                assert!((sprite.rotation.abs() - PI).abs() < 1e-5);
            }
        }
        assert_eq!(sprite.position, b.position.truncate());
        assert_eq!(sprite.velocity, b.velocity.truncate());
        assert_eq!(sprite.id, b.id);
    }
}

#[test]
fn velocity_alignment_is_applied_in_the_view_plane() {
    let mut e = Emitter::new(
        EmitterConfig {
            size: Range::constant(2.),
            align_to_velocity: true,
            ..config()
        },
        0,
    )
    .unwrap();
    e.set_transform(Transform::from_2d(Vec2::ZERO, FRAC_PI_2))
        .unwrap();
    e.emit(1);
    let b = e.billboards().next().unwrap();
    let (x, y) = b.half_axes(Vec3::X, Vec3::Y);
    near(x, Vec3::Y);
    near(y, Vec3::NEG_X);
    let (x, y) = b.half_axes(Vec3::Y, Vec3::Z);
    near(x, Vec3::Y);
    near(y, Vec3::Z);
    let sprite = e.sprites_2d().next().unwrap();
    assert!((sprite.rotation - FRAC_PI_2).abs() < 1e-5);
}

#[test]
fn sprite_sheet_frames_are_row_major_with_top_left_origin() {
    for (playback, frame) in [
        (Playback::Lifetime, 2),
        (Playback::Loop { fps: 2.5 }, 1),
        (Playback::Once { fps: 2.5 }, 3),
    ] {
        let mut e = Emitter::new(
            EmitterConfig {
                sheet: SpriteSheet {
                    columns: 2,
                    rows: 2,
                    playback,
                    random_start: false,
                },
                ..config()
            },
            7,
        )
        .unwrap();
        e.emit(1);
        assert_eq!(e.billboards().next().unwrap().frame, 0);
        e.update(2.).unwrap();
        let sprite = e.sprites_2d().next().unwrap();
        assert_eq!(sprite.frame, frame);
        let expected = Vec2::new((frame % 2) as f32, (frame / 2) as f32) * 0.5;
        assert_eq!(
            sprite.uv,
            UvRect {
                min: expected,
                max: expected + Vec2::splat(0.5)
            }
        );
    }
}

fn trail() -> TrailConfig {
    TrailConfig {
        points: 3,
        min_distance: 0.,
        width: 0.5,
    }
}

fn center(pair: &[RibbonVertex]) -> Vec3 {
    (pair[0].position + pair[1].position) * 0.5
}

#[test]
fn ribbon_ring_wraps_fades_and_winds_counterclockwise() {
    let mut e = Emitter::new(
        EmitterConfig {
            trail: Some(trail()),
            ..config()
        },
        7,
    )
    .unwrap();
    let mut mesh = RibbonMesh::default();
    e.emit(1);
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert!(mesh.vertices.is_empty());
    for _ in 0..5 {
        e.update(0.5).unwrap();
    }
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert_eq!(mesh.vertices.len(), 6);
    assert_eq!(mesh.indices.len(), 12);
    for (i, pair) in mesh.vertices.chunks_exact(2).enumerate() {
        let t = i as f32 / 2.;
        near(center(pair), Vec3::X * (1.5 + t));
        assert_eq!(pair[0].color.w, t);
        assert_eq!(pair[0].uv, Vec2::new(t, 0.));
        assert_eq!(pair[1].uv, Vec2::new(t, 1.));
    }
    for tri in mesh.indices.chunks_exact(3) {
        let at = |i: usize| mesh.vertices[tri[i] as usize].position;
        assert!((at(1) - at(0)).cross(at(2) - at(0)).z > 0.);
    }
    let old = mesh.clone();
    assert!(e.write_ribbons(Vec3::ZERO, &mut mesh).is_err());
    assert_eq!(mesh, old);
    e.write_ribbons(Vec3::X, &mut mesh).unwrap();
    assert!(mesh.vertices.iter().all(|v| v.position.is_finite()));
    e.restart(7);
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert!(mesh.vertices.is_empty() && mesh.indices.is_empty());
}

#[test]
fn swapping_slots_preserves_survivor_history_and_reuse_clears_stale_points() {
    let mut e = Emitter::new(
        EmitterConfig {
            capacity: 2,
            lifetime: Range::constant(1.),
            trail: Some(trail()),
            ..config()
        },
        1,
    )
    .unwrap();
    e.emit(1);
    e.update(0.5).unwrap();
    e.set_transform(Transform::from_translation(7. * Vec3::Y))
        .unwrap();
    e.emit(1);
    e.update(0.25).unwrap();
    let mut mesh = RibbonMesh::default();
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert_eq!(mesh.vertices.len(), 10);
    assert_eq!(mesh.indices.len(), 18);
    assert!(mesh.indices[12..].iter().all(|&i| (6..10).contains(&i)));
    assert_eq!(e.update(0.25).unwrap().died, 1);
    assert_eq!(e.particles()[0].id, ParticleId(2));
    e.set_transform(Transform::from_translation(3. * Vec3::Y))
        .unwrap();
    e.emit(1);
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert_eq!(mesh.vertices.len(), 6);
    near(center(&mesh.vertices), Vec3::Y * 7.);
    near(center(&mesh.vertices[4..]), Vec3::new(0.5, 7., 0.));
    e.update(0.25).unwrap();
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert_eq!(mesh.vertices.len(), 10);
    near(center(&mesh.vertices[6..]), Vec3::Y * 3.);
}

#[test]
fn local_history_tracks_pose_and_the_live_tip_between_samples() {
    let mut e = Emitter::new(
        EmitterConfig {
            space: Space::Local,
            trail: Some(TrailConfig {
                min_distance: 1.,
                ..trail()
            }),
            ..config()
        },
        0,
    )
    .unwrap();
    e.emit(1);
    for _ in 0..3 {
        e.update(0.25).unwrap();
    }
    e.set_transform(Transform::from_2d(Vec2::new(1., 2.), FRAC_PI_2))
        .unwrap();
    let mut mesh = RibbonMesh::default();
    e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
    assert_eq!(mesh.vertices.len(), 4);
    near(center(&mesh.vertices), Vec3::new(1., 2., 0.));
    near(center(&mesh.vertices[2..]), Vec3::new(1., 2.75, 0.));
}

#[test]
fn all_presets_produce_finite_output_and_finish_when_stopped() {
    for cfg in [
        presets::fire(),
        presets::smoke(),
        presets::fountain(),
        presets::aura(),
        presets::firework(),
        presets::sparks_2d(),
        presets::snow_2d(),
    ] {
        let flat = matches!(cfg.direction, Direction::Arc { .. });
        let mut e = Emitter::new(cfg, 42).unwrap();
        let mut mesh = RibbonMesh::default();
        for _ in 0..24 {
            assert_eq!(e.update(1. / 60.).unwrap().dropped, 0);
        }
        assert!(!e.is_empty());
        for b in e.billboards() {
            assert!(b.position.is_finite() && b.velocity.is_finite());
            assert!(b.color.cmpge(Vec4::ZERO).all() && b.color.cmple(Vec4::ONE).all());
            assert!(b.size.is_finite() && b.size.min_element() >= 0.);
            if flat {
                assert_eq!(b.position.z, 0.);
            }
        }
        e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
        assert_eq!(mesh.indices.is_empty(), e.config().trail.is_none());
        assert!(
            mesh.indices
                .iter()
                .all(|&i| (i as usize) < mesh.vertices.len())
        );
        e.set_emitting(false);
        e.update(12.).unwrap();
        assert!(e.is_finished());
    }
}

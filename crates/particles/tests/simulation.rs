use glam::{Quat, Vec2, Vec3, Vec4};
use kestrel_particles::*;
use std::f32::consts::{FRAC_PI_2, TAU};

fn manual() -> EmitterConfig {
    EmitterConfig {
        rate: 0.,
        lifetime: Range::constant(4.),
        event_capacity: 64,
        ..EmitterConfig::default()
    }
}

fn near(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 2e-5), "{a:?} != {b:?}");
}

#[test]
fn seeded_playback_repeats_after_restart_and_ignores_render_reads() {
    let mut cfg = presets::aura();
    cfg.event_capacity = 512;
    cfg.sheet = SpriteSheet {
        rows: 4,
        columns: 8,
        random_start: true,
        playback: Playback::Loop { fps: 18. },
    };
    let mut e = Emitter::new(cfg, 0).unwrap();
    let run = |e: &mut Emitter, draw| {
        let mut mesh = RibbonMesh::default();
        let mut stats = StepStats::default();
        for i in 0..160 {
            e.set_transform(Transform::from_translation(Vec3::X * i as f32))
                .unwrap();
            stats += e.update(1. / 60.).unwrap();
            if draw {
                e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
                let _ = e.sprites_2d().last();
            }
        }
        e.write_ribbons(Vec3::Z, &mut mesh).unwrap();
        (
            stats,
            e.particles().to_vec(),
            e.events().to_vec(),
            e.billboards().collect::<Vec<_>>(),
            mesh,
        )
    };
    let first = run(&mut e, true);
    assert!(first.0.died > 0);
    assert!(!first.1.is_empty());
    assert!(!first.4.indices.is_empty());
    e.restart(0);
    assert!(e.is_empty() && e.events().is_empty());
    assert_eq!(run(&mut e, false), first);
    e.restart(1);
    assert_ne!(run(&mut e, false).1, first.1);
}

#[test]
fn sorted_bursts_and_rate_are_interleaved_at_actual_birth_times() {
    let mut e = Emitter::new(
        EmitterConfig {
            rate: 4.,
            duration: Some(0.75),
            bursts: vec![Burst::new(0.75, 1), Burst::new(0., 1), Burst::new(0.375, 2)],
            ..manual()
        },
        15,
    )
    .unwrap();
    assert_eq!(e.update(0.).unwrap(), StepStats::default());
    assert!(!e.is_finished());
    assert_eq!(e.update(1.).unwrap().spawned, 7);
    let expected = [1., 0.75, 0.625, 0.625, 0.5, 0.25, 0.25];
    for (p, age) in e.particles().iter().zip(expected) {
        assert_eq!(p.age, age);
        near(p.position, Vec3::Y * age);
    }
    assert_eq!(e.elapsed(), 0.75);
    let stats = e.update(4.).unwrap();
    assert_eq!(stats.died, 7);
    assert_eq!(stats.spawned, 0);
    assert!(e.is_finished());
    assert_eq!(e.events().len(), 14);
    for event in &e.events()[7..] {
        assert_eq!(event.kind, EventKind::Death(DeathReason::Expired));
        near(event.position, Vec3::Y * 4.);
    }
}

#[test]
fn nominal_fixed_steps_reach_lifetime_and_timeline_boundaries() {
    for ticks in [60, 100, 120] {
        let mut e = Emitter::new(
            EmitterConfig {
                capacity: 256,
                rate: ticks as f32,
                duration: Some(1.),
                bursts: vec![Burst::new(1., 2)],
                lifetime: Range::constant(1.),
                ..manual()
            },
            0,
        )
        .unwrap();
        e.emit(1);
        let mut total = StepStats::default();
        for i in 1..=ticks {
            let stats = e.update(1. / ticks as f32).unwrap();
            assert_eq!(
                stats.spawned,
                if i == ticks { 3 } else { 1 },
                "step {i}/{ticks}"
            );
            total += stats;
        }
        assert_eq!(total.died, 1, "{ticks} steps");
        assert_eq!(e.elapsed(), 1.);
        assert_eq!(e.update(1.).unwrap().spawned, 0);
        assert!(e.is_finished());
    }
}

#[test]
fn fractional_credit_survives_pauses_and_manual_emission() {
    let mut e = Emitter::new(
        EmitterConfig {
            rate: 2.,
            ..manual()
        },
        42,
    )
    .unwrap();
    assert_eq!(e.update(0.25).unwrap().spawned, 0);
    e.set_emitting(false);
    assert!(e.is_finished());
    e.emit(1);
    e.update(1.).unwrap();
    assert_eq!(e.elapsed(), 0.25);
    e.set_emitting(true);
    assert_eq!(e.update(0.25).unwrap().spawned, 1);
    assert_eq!(e.particles()[0].age, 1.25);
    assert_eq!(e.particles()[1].age, 0.);
    assert!(!e.is_finished());
}

#[test]
fn huge_requests_are_bounded_and_event_overflow_retains_the_oldest() {
    let mut e = Emitter::new(
        EmitterConfig {
            capacity: 3,
            event_capacity: 2,
            ..manual()
        },
        8,
    )
    .unwrap();
    let stats = e.emit(u32::MAX);
    assert_eq!(stats.spawned, 3);
    assert_eq!(stats.dropped, u32::MAX as u64 - 3);
    assert_eq!(stats.events_dropped, 1);
    assert_eq!(e.events()[0].id, ParticleId(1));
    assert_eq!(e.events()[1].id, ParticleId(2));
    assert_eq!(e.emit(1).dropped, 1);
    assert_eq!(e.drain_events().count(), 2);
    let stats = e.update(5.).unwrap();
    assert_eq!(stats.died, 3);
    assert_eq!(stats.events_dropped, 1);
    assert_eq!(e.emit(1).spawned, 1);
    assert_eq!(e.particles()[0].id, ParticleId(4));

    let mut full = Emitter::new(
        EmitterConfig {
            capacity: 1,
            rate: f32::MAX,
            event_capacity: 0,
            ..manual()
        },
        0,
    )
    .unwrap();
    let stats = full.update(1.).unwrap();
    assert_eq!(stats.spawned, 1);
    assert_eq!(stats.dropped, u64::MAX - 1);
    assert_eq!(stats.events_dropped, 0);
    assert!(full.events().is_empty());
}

#[test]
fn invalid_dt_and_pose_leave_a_running_emitter_unchanged() {
    let mut e = Emitter::new(presets::sparks_2d(), 0).unwrap();
    e.update(0.01).unwrap();
    let snapshot = e.particles().to_vec();
    let clock = e.elapsed();
    for dt in [-0.1, f32::NAN, f32::INFINITY] {
        assert!(e.update(dt).is_err());
    }
    assert!(
        e.set_transform(Transform {
            translation: Vec3::X,
            rotation: Quat::from_xyzw(0., 0., 0., 0.),
        })
        .is_err()
    );
    assert_eq!(e.transform(), Transform::default());
    assert_eq!(e.elapsed(), clock);
    assert_eq!(e.particles(), snapshot);
}

#[test]
fn rejects_bad_settings_before_reserving() {
    let invalid = [
        EmitterConfig {
            capacity: 0,
            ..manual()
        },
        EmitterConfig {
            lifetime: Range::new(0., 1.),
            ..manual()
        },
        EmitterConfig {
            speed: Range::new(3., 2.),
            ..manual()
        },
        EmitterConfig {
            rate: f32::NAN,
            ..manual()
        },
        EmitterConfig {
            size: Range::constant(f32::INFINITY),
            ..manual()
        },
        EmitterConfig {
            spin: Range::new(-f32::MAX, f32::MAX),
            ..manual()
        },
        EmitterConfig {
            shape: Shape::Disk {
                inner_radius: 1.,
                radius: 0.5,
            },
            ..manual()
        },
        EmitterConfig {
            direction: Direction::Fixed(Vec3::ZERO),
            ..manual()
        },
        EmitterConfig {
            direction: Direction::Arc {
                angle: 0.,
                spread: TAU + 1.,
            },
            ..manual()
        },
        EmitterConfig {
            bursts: vec![Burst::new(1.1, 2)],
            duration: Some(1.),
            ..manual()
        },
        EmitterConfig {
            sheet: SpriteSheet {
                rows: 0,
                ..SpriteSheet::default()
            },
            ..manual()
        },
        EmitterConfig {
            forces: vec![Force::Attractor {
                center: Vec3::ZERO,
                strength: 1.,
                softening: 0.,
            }],
            ..manual()
        },
        EmitterConfig {
            planes: vec![Plane {
                normal: Vec3::Y,
                offset: 0.,
                response: Response::Bounce {
                    restitution: 1.1,
                    friction: 0.,
                },
            }],
            ..manual()
        },
        EmitterConfig {
            trail: Some(TrailConfig {
                points: 1,
                min_distance: 0.,
                width: 1.,
            }),
            ..manual()
        },
        EmitterConfig {
            capacity: usize::MAX,
            trail: Some(TrailConfig {
                points: 3,
                min_distance: 0.,
                width: 1.,
            }),
            ..manual()
        },
    ];
    for cfg in invalid {
        assert!(cfg.validate().is_err());
        assert!(Emitter::new(cfg, 1).is_err());
    }
    assert!(Curve::new([]).is_err());
    assert!(Curve::new([(0., 1.), (0., 2.)]).is_err());
    assert!(Curve::new([(0., -1.)]).is_err());
    assert!(Gradient::new([(0., Vec4::splat(f32::NAN))]).is_err());
    assert!(Gradient::new([(0., Vec4::splat(1.1))]).is_err());
}

#[test]
fn shapes_and_directions_respect_their_bounds() {
    let shapes = [
        Shape::Disk {
            inner_radius: 0.35,
            radius: 1.,
        },
        Shape::Disk {
            inner_radius: 1.,
            radius: 1.,
        },
        Shape::Sphere {
            radius: 1.,
            surface: true,
        },
        Shape::Sphere {
            radius: 1.,
            surface: false,
        },
        Shape::Line {
            start: -Vec3::X,
            end: Vec3::X,
        },
        Shape::Rect {
            half_extents: Vec2::ONE,
        },
        Shape::Box {
            half_extents: Vec3::ONE,
        },
    ];
    for shape in shapes {
        let mut e = Emitter::new(
            EmitterConfig {
                shape,
                direction: Direction::Cone {
                    axis: 3. * Vec3::NEG_Z,
                    half_angle: 0.4,
                },
                ..manual()
            },
            1337,
        )
        .unwrap();
        e.emit(240);
        for p in e.particles() {
            let v = p.position;
            assert!(v.abs().max_element() <= 1.00001);
            match shape {
                Shape::Disk {
                    inner_radius,
                    radius,
                } => {
                    assert_eq!(v.z, 0.);
                    assert!(v.length() >= inner_radius - 1e-5 && v.length() <= radius + 1e-5);
                }
                Shape::Sphere { surface, .. } => {
                    assert!(v.length() <= 1.00001);
                    if surface {
                        assert!(v.length() >= 0.99999);
                    }
                }
                Shape::Line { .. } => assert_eq!(v, v.x * Vec3::X),
                Shape::Rect { .. } => assert_eq!(v.z, 0.),
                _ => {}
            }
            assert!((p.velocity.length() - 1.).abs() < 1e-5);
            assert!(p.velocity.dot(Vec3::NEG_Z) >= 0.4_f32.cos() - 1e-5);
        }
    }
}

#[test]
fn forces_use_simulation_coordinates_and_exponential_damping() {
    let mut e = Emitter::new(
        EmitterConfig {
            speed: Range::constant(0.),
            acceleration: Vec3::Y,
            drag: 2_f32.ln(),
            forces: vec![
                Force::Vortex {
                    origin: Vec3::ZERO,
                    axis: 7. * Vec3::Y,
                    strength: 2.,
                },
                Force::Attractor {
                    center: Vec3::ZERO,
                    strength: 8_f32.sqrt(),
                    softening: 1.,
                },
            ],
            ..manual()
        },
        0,
    )
    .unwrap();
    e.set_transform(Transform::from_translation(Vec3::X))
        .unwrap();
    e.emit(1);
    e.update(1.).unwrap();
    near(e.particles()[0].velocity, Vec3::new(-0.5, 0.5, -1.));
    near(e.particles()[0].position, Vec3::new(0.5, 0.5, -1.));
}

#[test]
fn swept_bounce_uses_remaining_time_and_friction() {
    let mut e = Emitter::new(
        EmitterConfig {
            speed: Range::constant(0.),
            velocity: Vec3::new(4., -10., 0.),
            planes: vec![Plane {
                normal: Vec3::Y * 5.,
                offset: 1.,
                response: Response::Bounce {
                    restitution: 0.5,
                    friction: 0.25,
                },
            }],
            ..manual()
        },
        1,
    )
    .unwrap();
    e.set_transform(Transform::from_translation(Vec3::Y * 3.))
        .unwrap();
    e.emit(1);
    let stats = e.update(0.5).unwrap();
    assert_eq!(stats.collisions, 1);
    assert_eq!(stats.died, 0);
    near(e.events()[1].position, Vec3::new(0.8, 1., 0.));
    near(e.events()[1].velocity, Vec3::new(4., -10., 0.));
    near(e.particles()[0].velocity, Vec3::new(3., 5., 0.));
    near(e.particles()[0].position, Vec3::new(1.7, 2.5, 0.));
}

#[test]
fn nearest_plane_wins_and_local_events_are_world_space() {
    let mut e = Emitter::new(
        EmitterConfig {
            space: Space::Local,
            direction: Direction::Fixed(Vec3::NEG_Y),
            speed: Range::constant(12.),
            planes: vec![
                Plane {
                    normal: Vec3::Y,
                    offset: -4.,
                    response: Response::Kill,
                },
                Plane {
                    normal: Vec3::Y,
                    offset: -1.,
                    response: Response::Kill,
                },
            ],
            ..manual()
        },
        13,
    )
    .unwrap();
    e.set_transform(Transform::from_2d(Vec2::new(4., 3.), FRAC_PI_2))
        .unwrap();
    e.emit(1);
    let stats = e.update(1.).unwrap();
    assert_eq!((stats.collisions, stats.died), (1, 1));
    assert!(e.is_empty());
    let events = e.events();
    assert_eq!(events[0].kind, EventKind::Spawn);
    let EventKind::Collision { plane: 1, normal } = events[1].kind else {
        panic!()
    };
    near(normal, Vec3::NEG_X);
    near(events[1].position, Vec3::new(5., 3., 0.));
    near(events[1].velocity, 12. * Vec3::X);
    assert_eq!(events[2].kind, EventKind::Death(DeathReason::Collision));
    assert_eq!(events[2].id, events[0].id);
}

#[test]
fn multiple_contacts_are_bounded_and_overflow_is_culled() {
    let bounce = Response::Bounce {
        restitution: 1.,
        friction: 0.,
    };
    let mut e = Emitter::new(
        EmitterConfig {
            speed: Range::constant(100.),
            planes: vec![
                Plane {
                    normal: Vec3::Y,
                    offset: -1.,
                    response: bounce,
                },
                Plane {
                    normal: -Vec3::Y,
                    offset: -1.,
                    response: bounce,
                },
            ],
            ..manual()
        },
        13,
    )
    .unwrap();
    e.emit(1);
    assert_eq!(e.update(1.).unwrap().collisions, 4);
    assert!(e.particles()[0].position.y.abs() <= 1.);

    let mut overflow = Emitter::new(
        EmitterConfig {
            acceleration: Vec3::X * f32::MAX,
            ..manual()
        },
        0,
    )
    .unwrap();
    overflow.emit(1);
    assert_eq!(overflow.update(2.).unwrap().died, 1);
    assert_eq!(
        overflow.events()[1].kind,
        EventKind::Death(DeathReason::NonFinite)
    );
    near(overflow.events()[1].velocity, Vec3::Y);
}

#[test]
fn emitter_pool_recycles_without_stealing_or_reviving_stale_handles() {
    let mut pool = EmitterPool::new(
        EmitterConfig {
            bursts: vec![Burst::new(0., 3)],
            ..manual()
        },
        2,
    )
    .unwrap();
    assert_eq!(pool.capacity(), 2);
    assert!(pool.update(-1.).is_err());
    assert!(
        pool.play(Transform::from_translation(Vec3::NAN), 0)
            .is_err()
    );
    let a = pool.play(Transform::default(), 1).unwrap().unwrap();
    let b = pool.play(Transform::default(), 2).unwrap().unwrap();
    assert!(pool.play(Transform::default(), 3).unwrap().is_none());
    assert_eq!(pool.recycle_finished(), 0);
    assert_eq!(pool.update(0.5).unwrap().spawned, 6);
    assert!(pool.release(a));
    assert!(!pool.release(a));
    let c = pool.play(Transform::default(), 3).unwrap().unwrap();
    assert_ne!(a, c);
    assert!(pool.get_mut(a).is_none());
    assert!(pool.get(c).unwrap().events().is_empty());
    assert_eq!(pool.iter().count(), 2);
    assert_eq!(pool.update(3.5).unwrap().died, 3);
    let mut count = 0;
    pool.for_each_mut(|_, e| count += e.drain_events().count());
    assert_eq!(count, 9);
    assert_eq!(pool.recycle_finished(), 1);
    assert!(pool.get(b).is_none());
    assert!(pool.release(c));
    assert!(pool.is_empty());
}

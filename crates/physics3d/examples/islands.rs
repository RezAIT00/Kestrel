//! Measure fixed-step cost with settled contact islands and independent movers.
//! Run with cargo run --release -p kestrel-physics3d --example islands
use glam::Vec3;
use kestrel_physics3d::{Body, Shape, SleepSettings, World};
use std::{hint::black_box, time::Instant};

const DT: f32 = 1.0 / 60.0;
const WARMUP: usize = 180;
const SAMPLES: usize = 240;

fn benchmark(enabled: bool, movers: usize) {
    let mut world = World::new();
    if enabled {
        world.set_sleeping(Some(SleepSettings::default())).unwrap();
    }
    world
        .add_body(Body::fixed(Shape::plane(Vec3::Y), Vec3::ZERO))
        .unwrap();
    for i in 0..64 {
        for j in 0..4 {
            let position = Vec3::new((i % 8) as f32 * 2.0, j as f32 + 0.5, (i / 8) as f32 * 2.0);
            world
                .add_body(Body::dynamic(
                    Shape::cuboid(Vec3::splat(0.5)),
                    position,
                    1.0,
                ))
                .unwrap();
        }
    }
    for i in 0..movers {
        let mut body = Body::dynamic(Shape::sphere(0.3), Vec3::new(i as f32, 7., -4.), 1.0)
            .with_velocity(Vec3::Z);
        body.gravity_scale = 0.;
        world.add_body(body).unwrap();
    }
    for _ in 0..WARMUP {
        world.step(DT).unwrap();
    }
    // Batch the cached all-idle case so a sub-timer-resolution fast path
    // does not show as a misleading zero on Windows.
    let batch = if enabled && movers == 0 { 1024 } else { 1 };
    let mut times = [0u64; SAMPLES];
    let mut tested = 0;
    for value in &mut times {
        let start = Instant::now();
        for _ in 0..batch {
            let result = black_box(world.step(DT).unwrap());
            tested += result.candidate_pairs;
        }
        *value = start.elapsed().as_nanos() as u64;
    }
    times.sort_unstable();
    let pct = |n: usize| times[(SAMPLES - 1) * n / 100] as f64 / (1000. * batch as f64);
    println!(
        "sleep={enabled:5} moving={movers:3} resting={:3} candidates={:4} median_us={:9.3} p95_us={:9.3}",
        world.sleeping_count(),
        tested / (SAMPLES * batch),
        pct(50),
        pct(95)
    );
    assert!(world.contacts().len() >= 256);
    if enabled {
        assert_eq!(world.sleeping_count(), 256);
    }
}

fn main() {
    println!(
        "64 stacks of 4 dynamic cubes and a shared floor. {WARMUP} warmup ticks, {SAMPLES} samples per case, 1,024 ticks per sample for the cached idle case."
    );
    for movers in [0, 16, 128] {
        for enabled in [false, true] {
            benchmark(enabled, movers);
        }
    }
}

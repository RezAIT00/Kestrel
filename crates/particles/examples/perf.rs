//! cargo run --release -p kestrel-particles --example perf -- 100000 240
//! Native, single-threaded steady-state simulation and instance extraction.

use kestrel_particles::{Emitter, Range, presets};
use std::hint::black_box;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let capacity: u32 = args.next().as_deref().unwrap_or("100000").parse()?;
    let frames: u32 = args.next().as_deref().unwrap_or("240").parse()?;
    if frames == 0 || capacity == 0 || args.next().is_some() {
        return Err("expected positive [capacity] [frames]".into());
    }

    // Keep the color keys, size keys, random launch, gravity and damping.
    // Continuous replacements exercise the pool after the initial warm-up.
    let mut config = presets::firework();
    config.capacity = capacity as usize;
    config.bursts.clear();
    config.rate = capacity as f32 * 0.58;
    config.lifetime = Range::new(1., 2.);
    config.trail = None;
    let mut emitter = Emitter::new(config, 42)?;
    let mut output = Vec::with_capacity(capacity as usize);
    const DT: f32 = 1. / 60.;
    for _ in 0..120 {
        emitter.update(DT)?;
    }
    output.extend(emitter.billboards());

    let (mut sim, mut extract) = (Duration::ZERO, Duration::ZERO);
    let (mut live, mut births, mut drops) = (0_u64, 0_u64, 0_u64);
    for _ in 0..frames {
        let start = Instant::now();
        let stats = emitter.update(black_box(DT))?;
        sim += start.elapsed();
        births += stats.spawned;
        drops += stats.dropped;
        live += emitter.len() as u64;

        let start = Instant::now();
        output.clear();
        output.extend(emitter.billboards());
        black_box(&output);
        extract += start.elapsed();
    }
    println!(
        "{frames} frames, capacity {capacity}, average live {}, {births} births, {drops} drops",
        live / frames as u64
    );
    println!(
        "simulation {:.3} ms/frame, extraction {:.3} ms/frame",
        1000. * sim.as_secs_f64() / frames as f64,
        1000. * extract.as_secs_f64() / frames as f64
    );
    Ok(())
}

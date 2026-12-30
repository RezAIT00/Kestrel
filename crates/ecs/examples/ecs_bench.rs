//! Native smoke benchmark. Run with `cargo run -p kestrel-ecs --release --example ecs_bench`.
use kestrel_ecs::World;
use std::hint::black_box;
use std::time::{Duration, Instant};

const COUNT: usize = 200_000;
const PASSES: usize = 120;
const STRIDE: usize = 32;

struct Position(f32, f32);
struct Velocity(f32, f32);
struct Selected;

fn report(label: &str, rows: usize, elapsed: Duration) {
    let seconds = elapsed.as_secs_f64();
    println!(
        "{label:23} {rows:>10} rows   {:>9.3} ms   {:>7.2} ns/row",
        seconds * 1e3,
        seconds * 1e9 / rows as f64
    );
}

fn integrate(world: &mut World) {
    for (_, pos, vel) in world.query2_mut::<Position, Velocity>().unwrap() {
        pos.0 += vel.0 / 60.0;
        pos.1 += vel.1 / 60.0;
    }
}

fn main() {
    if cfg!(debug_assertions) {
        eprintln!("Debug build. Use --release for meaningful measurements.");
    }
    println!("{COUNT} entities, {PASSES} query passes, one selection per {STRIDE} entities");
    let mut world = World::new();
    world.reserve_entities(COUNT);
    world.reserve::<Position>(COUNT);
    world.reserve::<Velocity>(COUNT);
    let mut ids = Vec::with_capacity(COUNT);
    let start = Instant::now();
    for i in 0..COUNT {
        let e = world.spawn();
        world.insert(e, Position(i as f32, 0.0)).unwrap();
        world.insert(e, Velocity(2.0, 4.0)).unwrap();
        ids.push(e);
    }
    report("spawn + two inserts", COUNT, start.elapsed());
    // Reverse order forces sparse joins to follow a different column layout.
    for &e in ids.iter().step_by(STRIDE).rev() {
        world.insert(e, Selected).unwrap();
    }
    integrate(&mut world);
    let start = Instant::now();
    for _ in 0..PASSES {
        integrate(black_box(&mut world));
    }
    report("write position + read v", COUNT * PASSES, start.elapsed());
    let start = Instant::now();
    for _ in 0..PASSES {
        for (_, pos) in black_box(&mut world).query_mut::<Position>() {
            pos.1 += 1.0;
        }
    }
    report("single column update", COUNT * PASSES, start.elapsed());
    let matches = COUNT.div_ceil(STRIDE);
    assert_eq!(world.query2::<Position, Selected>().count(), matches);
    let start = Instant::now();
    for _ in 0..PASSES {
        let sum: f32 = black_box(&world)
            .query2::<Position, Selected>()
            .map(|(_, p, _)| p.0 + p.1)
            .sum();
        black_box(sum);
    }
    report("sparse read join", matches * PASSES, start.elapsed());
    let start = Instant::now();
    for _ in 0..PASSES {
        black_box(&mut world)
            .for_each_mut_read::<Position, Selected>(|_, p, _| p.0 += 1.0)
            .unwrap();
    }
    report("sparse write join", matches * PASSES, start.elapsed());
    let checksum: f64 = world
        .query::<Position>()
        .map(|(_, p)| f64::from(p.0 + p.1))
        .sum();
    println!("Position checksum {checksum:.1}");
    let start = Instant::now();
    for e in ids {
        assert!(world.despawn(e));
    }
    report("despawn", COUNT, start.elapsed());
    assert!(world.is_empty());
}

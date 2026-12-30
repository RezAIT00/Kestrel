# kestrel-particles

Seeded CPU particles for headless simulation, 2D sprites and 3D billboards. Uses only `glam`. No GPU or asset loading is required.

```rust
use glam::{Vec2, Vec3};
use kestrel_particles::{Emitter, EventKind, RibbonMesh, Transform, presets};

fn main() -> Result<(), kestrel_particles::ParticleError> {
    let mut config = presets::sparks_2d();
    config.event_capacity = 128;
    let mut fx = Emitter::new(config, 42)?;
    fx.set_transform(Transform::from_2d(Vec2::new(320., 180.), 0.))?;
    let mut ribbons = RibbonMesh::default();

    while !fx.is_finished() {
        let counts = fx.update(1. / 60.)?;
        assert_eq!(counts.dropped, 0);
        for event in fx.drain_events() {
            if let EventKind::Death(reason) = event.kind {
                println!("{reason:?} at {:?}", event.position);
            }
        }

        fx.write_ribbons(Vec3::Z, &mut ribbons)?;
        for sprite in fx.sprites_2d() {
            // Submit sprite.position, size, rotation, color, uv and blend.
            assert!(sprite.position.is_finite());
        }
    }
    Ok(())
}
```

## Authoring

Start with `EmitterConfig::default()` or a preset. `fire()` and `smoke()` layer at the same origin. `fountain()` bounces on world Y=0, `aura()` follows a moving pose and `firework()` emits two timed bursts. `sparks_2d()` and `snow_2d()` use Y-down pixels. The effects suit a soft, white, round texture supplied by the renderer.

- Configure a shape, launch direction, speed, lifetime, initial size, spin, gravity or wind via `acceleration`, drag, attractors, vortices and planes. Distances use meters in 3D, time uses seconds and angles use radians. Poses are rigid.
- `Space::World` transforms births once. `Space::Local` carries live particles and history with the pose. Forces and planes use the simulation frame. Event and render positions are always in world coordinates. Velocities exclude motion of the pose itself.
- `Curve::new` and `Gradient::new` accept strictly increasing normalized age keys. Size multipliers and straight-alpha RGBA interpolate linearly and hold at the ends. Sprite grids use top-left UVs, row-major frames, lifetime, once or looping playback and optional seeded start frames.
- `billboards()` and `sprites_2d()` return allocation-free iterators in dense pool order. Sort externally if needed. Use `Billboard::half_axes` with camera right and up for 3D. Sprite sizes are full dimensions. Velocity alignment points +X along the projected velocity.

## Playback and storage

`Emitter::new` validates settings, sorts bursts and reserves bounded storage. Set `rate` to zero for manual or burst-only effects. A time-zero burst fires on the first positive update. `emit(n)` spawns immediately. `set_emitting(false)` freezes the automatic timeline while survivors age. `restart(seed)` retains the pose and clears live particles, events and IDs. For repeatable playback use the same seed, inputs, build and step sequence. Floating-point math can vary across targets.

Automatic births take free slots at step start and advance for only the part of the step after birth. Excess requests increment `StepStats::dropped` and never queue. Allow one step of capacity headroom. Particle removal swaps with the last slot, so track `ParticleId` within a playback. Set `event_capacity` above zero for snapshots kept until drained. On overflow the oldest events survive and `events_dropped` increases. Spawn records precede integration records in each step.

`EmitterPool::new(config, count)` shares immutable settings across preallocated emitters. `play(pose, seed)` returns a generational handle or `None` when full. Call `update`, read events with `for_each_mut`, then `recycle_finished`. Use `release` to stop an effect immediately.

## Limits and measurement

- Use a small fixed step, typically 1/60 s. Forces use semi-implicit Euler and exponential velocity damping. Collisions sweep points against planes, resolve up to four contacts per step, and discard remaining motion at that limit. They do not model sprite radius or particle pairs.
- Trails reserve up to `capacity × points` positions and one ring descriptor per particle. They sample at most once per step and disappear on death. Reuse a `RibbonMesh` to keep allocations at its high-water mark. The strip uses two vertices per sample and six indices per segment. Tight turns or end-on views can overlap or degenerate.
- Run `cargo run --release -p kestrel-particles --example perf -- 100000 240` for a native simulation and billboard extraction benchmark. Arguments set pool capacity and measured frames. The workload warms up for two seconds and excludes GPU work, trails and collisions.

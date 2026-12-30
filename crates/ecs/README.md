# kestrel-ecs

Kestrel's single-threaded sparse-set ECS uses safe Rust and the standard library.
Any owned `'static` type works as a component, resource or event.

```rust
use kestrel_ecs::{Entity, World};

struct Position(f32);
struct Speed(f32);
let mut world = World::new();
let e = world.spawn();
world.insert(e, Position(0.0))?;
world.insert(e, Speed(3.0))?;
world.insert_resource(0.5_f32);
let (components, resources, events) = world.split();
let dt = *resources.get::<f32>().unwrap();
for (id, position, speed) in components.query2_mut::<Position, Speed>()? {
    position.0 += speed.0 * dt;
    events.send(id);
}
assert_eq!(world.get::<Position>(e).unwrap().0, 1.5);
assert_eq!(world.events::<Entity>(), &[e]);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Storage and queries

Each 64-bit `Entity` belongs to its originating world. Generations prevent
stale access within that world, including after `clear_entities`. Different
worlds may issue identical handles. Slots retire before generation wrap.
`try_spawn` returns `None` if all `u32::MAX` slots are occupied or retired.

Each component type has contiguous value and entity arrays and one sparse
`u32` per slot through its highest populated index. This favors fast probes
at the cost of space for rare components on high indices. Lookups are
expected O(1). Removal swaps in the last row, so dense order can change.
Despawn visits every registered table. Reserve with `reserve_entities` and
`reserve::<T>` for bulk loading.

Queries resolve types once and allocate nothing. Missing columns give empty
results. Shared joins allow identical types. Mutable joins return
`QueryConflict` on aliasing, even for empty tables.

| Method | Access | Iteration order |
| --- | --- | --- |
| `query` / `query_mut` | Read / write one column | Dense |
| `query2::<A, B>` | Read both | Shorter column, A on ties |
| `query2_mut::<A, B>` | Write A, read B | A, so references may outlive a row |
| `for_each_mut_read::<A, B>` | Write A, read B | Shorter column, A on ties |
| `for_each_mut_mut::<A, B>` | Write both | Shorter column, A on ties |

## Systems and events

```rust
use kestrel_ecs::{Schedule, Stage, World};

let mut world = World::new();
let e = world.spawn();
world.insert(e, 0_u32)?;
let mut schedule = Schedule::new();
schedule.add_system(Stage::Update, |world, commands| {
    for (id, health) in world.query::<u32>() {
        if *health == 0 {
            commands.despawn(id);
        }
    }
});
schedule.add_system(Stage::PostUpdate, |world, _| assert!(world.is_empty()));
assert_eq!(schedule.run(&mut world).applied, 1);
# Ok::<(), kestrel_ecs::NoSuchEntity>(())
```

`Schedule::run` executes First, PreUpdate, Update, PostUpdate and Last.
Lower orders run first within a stage, then registration order breaks ties.
`add_system` uses order zero. Direct writes are immediately visible. Queued
closures run FIFO after each stage. `CommandReport` counts stale targets,
absent removals and exhausted spawns. A flush has no rollback. Use a separate
`Commands` buffer and `apply` for manual control outside a schedule.

Event reads are non-consuming. Each type keeps its own FIFO until explicitly
drained or cleared. Use `clear_events` after the last reader each frame when
events should only live for one frame. Resources and events survive
`clear_entities`.

## Native benchmark

Run `cargo run -p kestrel-ecs --release --example ecs_bench` from the workspace.
It times spawning with two components, dense updates, sparse joins with one
match per 32 entities, and despawns. Times are per processed row, including
only matching rows for sparse joins. The library also builds for
`wasm32-unknown-unknown`.

# Kestrel Physics 3D

A headless, fixed-step rigid body world using metres, seconds, kilograms and radians. Coordinates are right-handed, with Y up.

```rust
use glam::Vec3;
use kestrel_physics3d::{Body, Shape, World, QueryFilter, PhysicsError};

let mut world = World::new();
world.add_body(Body::fixed(Shape::plane(Vec3::Y), Vec3::ZERO))?;
let ball = world.add_body(Body::dynamic(Shape::sphere(0.5), Vec3::Y * 3.0, 1.0))?;
for _ in 0..120 {
    world.step(1.0 / 60.0)?;
}
let y = world.body(ball).unwrap().position.y;
assert!((y - 0.5).abs() < 0.01);
let hit = world.raycast(Vec3::Y * 5.0, -Vec3::Y, 10.0, QueryFilter::default());
assert_eq!(hit.unwrap().body, ball);
# Ok::<(), PhysicsError>(())
```

## Simulation

- Use `World::step(dt)` for one tick or `advance(frame_seconds)` for an accumulator at 60 Hz by default. The latter runs up to eight ticks, reports discarded whole ticks in `StepStats::dropped_seconds` and retains fractional time for `interpolation_alpha()`. Configure these limits and solver iterations through `World::settings`.
- Each body has one centered collider. Cuboids take half-extents. Capsules take the local Y segment's half-height and radius, so total height is twice their sum. A plane's solid half-space extends opposite its local normal from the body origin. Planes can be fixed or kinematic.
- Edit pose and world-space velocities through `body_mut(id)`. Kinematic bodies follow their velocities and can carry or push dynamic bodies. Forces and torques accumulate until the next successful tick or batch, then clear. Apply an impulse for an instantaneous velocity change. Off-center loads take world-space points.
- `Joint::new(a, b, kind).with_anchors(local_a, local_b)` supports a fixed distance, a slack rope with a maximum length, and a ball joint. Connected bodies ignore each other unless `collide_connected` is enabled. Removing a body also removes attached joints and stale contact records.

## Contacts and queries

Both bodies' masks must accept the other's group. A sensor generates contacts and pair events without collision impulses. Solid pairs require a dynamic participant. Plane pairs are skipped. Read `contacts()` for the last tick's pre-correction witnesses and solved impulses. Read `events()` for every start and stop in the latest call, including transient overlaps between substeps.

`raycast`, `raycast_all`, `overlap_sphere`, `overlap_aabb` and `overlap_shape` scan current poses, including edits made since the last tick. A query mask selects groups independently of collision masks. Filters can omit sensors or exclude one body. Rays report distances in metres and hit at zero from inside a solid.

Use `sweep_sphere(origin, radius, direction, max_distance, filter)` for a camera or projectile with volume. The first hit reports distance, sphere center, a point on the sphere and the outward surface normal. `sweep_sphere_all` returns every hit in distance order. The query intersects planes, spheres, capsules and oriented boxes including their rounded edge and corner regions. Initial overlaps report zero distance and a normal opposite the cast direction.

## Resting islands

Rust worlds start with sleeping disabled. Scene projects enable it in 3D. With `world.set_sleeping(Some(SleepSettings::default()))?`, a group of dynamic bodies in solid contact or connected by joints can rest after 0.6 seconds below 0.025 m/s and 0.04 rad/s. Static supports keep independent stacks separate. Sleeping bodies keep contact witnesses, queries and moving sensor events, and skip integration and solid constraint solving. A fully idle tick reuses the previous contacts and emits no new events.

Check `is_sleeping(id)` or `sleeping_count()`. Mutable access through `body_mut`, `wake_up(id)`, an incoming impact or a joint edit wakes a connected group. Moving a support wakes its dependents. Changes to gravity, step size or solver settings and body removal conservatively wake the world. Sleeping trades very slow independent motion for stability and lower CPU cost. Disable it with `set_sleeping(None)` when tiny sustained velocities matter.

Run `cargo run --release -p kestrel-physics3d --example islands` for fixed-step timings with 64 stacks on a common plane. The benchmark varies the number of independent moving bodies, compares enabled and disabled worlds, and batches idle steps to avoid clock resolution artifacts.

## Accuracy and limits

The broad phase sweeps finite bounds along the widest center distribution. Dense scenes can still generate quadratic candidate counts. The solver reuses contact impulses, handles angular response and applies penetration correction separately. Friction uses the geometric mean, restitution the higher coefficient. Impacts below 1 m/s are inelastic by default.

Set `Body::continuous` or use `with_continuous(true)` on dynamic spheres to sweep flights longer than the radius against fixed solids. The first blocking hit truncates this tick's displacement. The contact solver applies restitution and friction, then motion resumes on the next tick. Kestrel projects enable this for dynamic solid spheres. Sensors, moving targets, other projectile shapes and multi-impact paths within one tick still need a smaller time step or explicit queries. Large mass ratios and tall stacks can require more iterations. The solver omits gyroscopic precession. Tick order is deterministic for the same inputs on a given build. Floating-point results can vary across targets.
## Character motion and repeated queries

`CharacterController::slide` takes a foot position, world-space displacement and grounded flag. It sweeps a vertical capsule against current poses. Return values include corrected feet, wall, ceiling, supporting body, support normal and step resolution. Supply gravity and persist jump state in the game. Sensors are skipped. Moving obstacles do not receive impulses or carry the player automatically.

```rust
use glam::Vec3;
use kestrel_physics3d::{Body, CharacterController, QueryFilter, Shape, World};
let mut world = World::new();
world.add_body(Body::fixed(Shape::plane(Vec3::Y), Vec3::ZERO)).unwrap();
let c = CharacterController::default();
let filter = QueryFilter::default();
let step = c.slide(&world, Vec3::ZERO, Vec3::new(0.1, -0.01, 0.), true, filter).unwrap();
assert!(step.ground.is_some());
let index = world.static_index(filter);
assert!(index.raycast(Vec3::Y, Vec3::NEG_Y, 10.).is_some());
```

`World::sweep_capsule` also supports an arbitrary oriented shaft. The capsule translates at fixed orientation. Distance to each convex shape gives a conservative time of impact, with bounded iterations and floating-point tolerance near tangencies. Initial overlaps include depth.

`query_index` freezes all matching shapes and `static_index` freezes only fixed ones. Rebuild after a pose, filter or membership change. Repeated raycasts, capsule sweeps and overlap tests use a stackless bounding-volume hierarchy. For a local measurement run `cargo run --release -p kestrel-physics3d --example queries`. It tests a 128 by 128 ray grid against 256 boxes and checks that hit counts and distances agree with the linear scan.

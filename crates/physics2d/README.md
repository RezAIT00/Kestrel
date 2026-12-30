# Kestrel 2D physics

A headless rigid-body world using metres, kilograms, seconds and radians. Default
gravity points along +Y (screen down). Positive rotation takes +X toward +Y.

```rust
use glam::Vec2;
use kestrel_physics2d::{Body, Shape, World};

let mut world = World::default();
world.insert(Body::fixed(Shape::rectangle(20.0, 1.0), Vec2::new(0.0, 5.0)))?;
let ball = world.insert(Body::dynamic(Shape::circle(0.5), Vec2::ZERO))?;
for _ in 0..120 {
    world.step()?;
}
assert!((world.body(ball).unwrap().position.y - 4.0).abs() < 0.02);
# Ok::<(), kestrel_physics2d::Error>(())
```

## Using the world

* `World::new(gravity)` sets gravity explicitly. `step()` simulates one tick
  (default 1/60 s). `advance(frame_seconds)` accumulates time and reports
  `steps`, `alpha` for `interpolated(id, alpha)`, and excess `dropped_seconds`.
  The default catch-up limit is eight ticks. A failed tick consumes no forces
  and retains unsimulated time. Fix the invalid edit and call `advance(0.0)`.
* Use `Body::dynamic`, `kinematic` or `fixed`. Each body has one centered shape.
  Rectangles take full dimensions. `Shape::convex` builds a hull from unordered
  points and centers it at its area centroid. Set `mass = density * shape.area()`
  for a chosen density. The default mass is 1 kg. Forces and torques apply for
  one tick. Impulses act immediately. Use `step()` for per-tick input.
* `body_mut(id)` allows direct edits. Invalid shapes, materials, masses, poses
  and joint endpoints return errors during insertion or stepping. IDs belong
  to one world. Removal retires the ID and removes its attached joints.
* `Joint::distance` constrains anchor separation. `Joint::revolute` pins two
  local points together and supports a torque-limited motor. For a world-space
  pivot, convert it with each body's `pose().inverse_transform_point(pivot)`.
  Connected pairs ignore each other unless `collide_connected` is enabled.
* Both layer masks must admit the other body's membership. Sensors produce
  manifolds and events without impulses. Fixed pairs are skipped unless a
  sensor is present. `contacts()` describes the most recent tick at detection
  time. Drain `drain_events()` regularly to consume accumulated start/stop
  events, including stops caused by removing a body.

## Queries and character movement

`query_aabb` returns bounds candidates. `query_point` and `overlap_shape`
test actual geometry. `raycast` and `cast_circle` return the closest hit,
including starts inside a target at distance zero. Directions need only
be finite and nonzero. Default queries exclude sensors.

```rust
use glam::Vec2;
use kestrel_physics2d::{Body, Character, QueryFilter, Shape, World};

let mut world = World::default();
world.insert(Body::fixed(Shape::rectangle(20., 1.), Vec2::Y))?;
let controller = Character { radius: 0.5, ..Default::default() };
let movement = world.move_character(Vec2::ZERO, Vec2::X, controller, QueryFilter::default())?;
assert!(movement.grounded());
assert_eq!(movement.position.x, 1.);
# Ok::<(), kestrel_physics2d::Error>(())
```

The controller resolves initial overlap, sweeps a circle, slides along
obstacles and snaps down onto walkable slopes. It ignores sensors and leaves
the world unchanged. Supply gravity and jump displacement in game code. To
move a kinematic avatar, exclude its own ID in the filter and use the resulting
position or drive it with `(movement.position - start) / world.settings.dt`.

## Solver and limits

The solver reuses buffers and sweeps sorted bounds along the wider axis.
Separating-axis tests and edge clipping produce up to two contacts per pair.
Solid contacts tolerate 0.00001 m of separation for rounding. Warm-started
impulses solve both ends of a flat contact together when well conditioned.
Friction mixes by geometric mean and restitution by maximum. Position
correction is separate from velocity. Pair order is stable for identical
inputs on one build. Floating-point results can vary across platforms.

For fast projectiles, set `continuous = true` on a dynamic circle. Sweeps
against fixed solids can truncate travel at the first impact. Remaining
travel after a truncated impact is discarded. Other body pairs and sensor
events are discrete and can tunnel. Reduce `settings.dt` for small or fast
objects. There is no sleeping or compound geometry. Dense overlap can cost
quadratic time. Queries scan current bodies so they see edits before the
next tick. Prefer small hulls and metre-scale geometry near the origin.

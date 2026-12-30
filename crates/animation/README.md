# kestrel-animation

Headless animation for Kestrel. Time is in seconds. 3D uses right-handed, Y-up model space.
The only dependency is the workspace version of `glam`.

## Tracks and sprites

```rust
use kestrel_animation::{AnimationError, Ease, Marker, Playback, SpriteClip, Tween};

let mut opacity = Tween::new(0.0, 1.0, 0.5, Ease::QuadIn)?;
let run = SpriteClip::uniform(8..12, 8.0)?
    .with_markers(vec![Marker::new(0.25, "footstep")])?;
let mut player = run.play(Playback::Loop);
let step = player.advance(0.25)?;
assert_eq!(player.frame(), 10);
assert_eq!(step.events().next().unwrap().name, "footstep");
assert_eq!(opacity.advance(0.25)?, 0.25);
# Ok::<(), AnimationError>(())
```

Use `SpriteClip::new` for variable frame durations. The caller maps each `u32` frame
to an atlas region or texture. `Track<T>` accepts finite, strictly increasing,
nonnegative key times. Each key's `Ease` applies to the segment after it. Supported
values include `f32`, `Vec2`, `Vec3`, `Vec4`, unit `Quat`, `Transform` and custom
`Interpolate` types. Quaternion interpolation follows the shortest arc.

## Skeletal playback

```rust
use glam::{Mat4, Vec3};
use kestrel_animation::*;

let rig = Skeleton::new(vec![Joint::new("hips", None, Transform::IDENTITY)])?;
let mut hips = JointTrack::new(0);
hips.translation = Some(Track::new(vec![
    Keyframe::new(0.0, Vec3::ZERO),
    Keyframe::new(1.0, Vec3::NEG_Z * 2.0),
])?);
let stride = Clip::new(1.0, vec![hips])?;
let idle = Clip::new(1.0, vec![])?;
let mut player = Animator::new(&rig, &stride, Playback::Loop)?;
let mut palette = vec![Mat4::IDENTITY; rig.len()];
let mut actor = Mat4::IDENTITY;

let step = player.advance(0.25)?;
actor *= player.clip().root_motion(&rig, 0, step)?.matrix();
player.clip().strip_root_motion(&rig, 0, player.pose_mut())?;
rig.skinning_matrices(player.pose(), &mut palette)?;
assert_eq!(actor.transform_point3(Vec3::ZERO), Vec3::NEG_Z * 0.5);
assert_eq!(palette[0], Mat4::IDENTITY);
player.crossfade(&idle, Playback::Loop, 0.2, Ease::SmoothStep)?;
# Ok::<(), AnimationError>(())
```

Joint indices follow input order, even when children precede parents. Missing channels
use the joint's local rest transform. `Skeleton::new` derives inverse binds from rest.
`Skeleton::with_inverse_bind` accepts imported matrices. Skinning outputs
`global * inverse_bind` in joint order. Vertex weights and rendering belong to the caller.

## Playback behavior and limits

- `Timeline` supports once, loop and ping-pong playback. Advance by signed seconds or
  seek without events. A step visits markers in travel order, excluding departure
  and including arrival. At a forward loop seam, end markers precede zero markers.
  Ping-pong endpoints fire once. A step must fit a signed 32-bit period count.
- Clips and sprites borrow no renderer state. Players borrow immutable assets.
  Steady playback reuses poses and channel cursors. Seeks fall back to binary search.
  `Step::events` iterates lazily. Creation and crossfade setup can allocate.
- Fades progress by absolute elapsed seconds. An interrupted fade starts from the
  visible blend. Only the destination emits events and supplies root motion during
  a fade. Root motion includes translation and rotation. Scale remains in the pose.
- Apply `Skeleton::blend_layer` and `Skeleton::solve_two_bone_ik` to `pose_mut()`
  after sampling and before skinning. Override and rest-relative additive layers
  accept optional per-joint weights. Two-bone IK clamps unreachable targets and
  needs positive uniform scale from the middle joint through its ancestors.

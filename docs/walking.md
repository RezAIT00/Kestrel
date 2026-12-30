# First-person and trailing cameras

Open **Flux Vault** in [Studio](studio.md) or run `kestrel run vault`. Pick up all four gold cells to open the shield. Cross the gate at the top of the stairs before the timer expires. Red patrols take away health. Press P to follow an automatic route or move to take over.

| Action | Keyboard and mouse | Gamepad | Touch |
| --- | --- | --- | --- |
| Move | WASD or arrows | Left stick | Left stick |
| Look | Click to capture, drag, or IJKL | Right stick | Swipe outside the controls |
| Jump | Space | South button | Jump |
| Boost or use | Shift | East button | Boost or Use |
| Pause | Enter | | Tap the pause overlay to resume |
| Restart | R | | Tap the end panel |
| Release mouse | Escape | | |

The browser may block pointer lock in embedded views. Dragging works without lock. Read [the level](../samples/vault.kestrel.json) to see how the fixed floor, raised landing, three stairs and signal-controlled gate fit together.

## Build a walking level

1. In a 3D scene put a cube at `[0,-0.25,0]` with scale `[20,0.5,20]`. Give it a **Rigid body** with **Kind** set to **Fixed**. The top of the floor is now at zero.
2. Create a root node at `[0,0,4]`. Attach **Player controller** and choose **Walk**. Its origin is at the feet. Set gravity on the world to 21 and jump speed on the player to 7.5 for the example's short, responsive jump.
3. In play mode the camera starts looking down negative Z. Set **View yaw** to 90 degrees to look down positive X, or change **View pitch** to aim down. Set **View distance** to 0 for first person or 3.5 for a trailing camera. A sphere cast shortens the camera arm near wall colliders. A mesh attached directly to the player is hidden in first person.
4. Add fixed boxes for walls and stairs. A positive **Step height** lets the capsule climb small obstacles when there is room above. **Max slope** is in degrees. **Ground snap** limits the downward probe. A positive Y jump releases the floor. Place collectible objects within reach of the capsule, such as a power cell at `[0,1,0]`.
5. Use **Play** to test. In **AI Lab**, record a route, then save it and change a wall. Replay it to test the new layout. The recording checks the final position, camera direction and grounded state.

A complete player component for a third-person game is below.

```json
{
  "movement": "walk",
  "speed": 5.7,
  "bounds": [-9, -9, 9, 9],
  "radius": 0.32,
  "height": 1.8,
  "eye_height": 1.59,
  "step_height": 0.32,
  "ground_snap": 0.26,
  "max_slope": 46,
  "jump_speed": 7.5,
  "acceleration": 55,
  "fall_speed": 21,
  "view_yaw": 0,
  "view_pitch": 12,
  "view_distance": 3.5,
  "view_fov": 68,
  "respawn_y": -12
}
```

The player needs a positive-gravity 3D world and a spawn outside solid colliders. A fall below `respawn_y` returns the player to spawn and counts one hit. The controller supports brief jump buffering and coyote time. Releasing jump early shortens the ascent. Rigid bodies obstruct the player and receive no push force from walking. A static `blocker` is a vertical gameplay obstacle, useful with signal receivers. It cannot act as a floor. The walking controller samples a visible height field directly and does not take a separate `ground` component.

## Agent control

```js
await Kestrel.request("mode", {name: "pause"});
const {revision, tick} = await Kestrel.invoke("observe");
const result = await Kestrel.invoke("step", {
  base_revision: revision,
  tick,
  ticks: 15,
  input: {axis: [0, -1], look: [2, 0], jump: true}
});
console.log(result.walk, result.player.position);
```

The API accepts world-space X/Z movement and **per-tick** look deltas in degrees, positive to the right and down. The example turns 30 degrees while moving toward negative Z. `target` steers toward an X/Z waypoint and gently turns the camera. `action` activates nearby action switches and boosts walk speed. A [Rust script](../crates/script/README.md) can read `ctx.jump`, `ctx.grounded`, `ctx.look` and `ctx.forward`. Scripts sample the pose at the start of a tick.

The route planner builds a single navigation layer with a vertical floor probe, capsule clearance checks and cliff edges per cell. A* and smoothing honor the same edge restrictions. It handles stairs, single-level terrain and signal barriers. Stacked floors, jumps across gaps, moving platforms and timed patrol avoidance need authored routes or game-specific logic. Test the returned replay when changing the level.

For lower-level games use [the 3D physics library](../crates/physics3d/README.md) directly.

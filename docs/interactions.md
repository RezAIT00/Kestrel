# Switches, doors and objectives

Open **Relay Run** in Studio or start `kestrel run relay`. Move Pip with the arrow keys, WASD, the touch stick or a gamepad. Reach gold relay 01 to disable its gate. Power the purple relay and move through the second gate to the green airlock. The red patrols take one life per hit. Finish within 45 seconds. P asks the planner to play, and R restarts.

The level is a normal [scene document](../samples/relay.kestrel.json). Every object is editable. The **Station** collection includes the rover, sentry, relay, airlock, deck, bulkhead, crate and energy field sprites.

## Make your first locked door

1. Add a **Relay** sprite to a 2D scene with a player. Choose **Add component → Trigger zone**. Use channel 1, mode **Latch** and radius 0.7.
2. Place a **Field** across a narrow passage. Give it an **Obstacle**. Click **Fit box to scale** to set the half width and height from its current local scale. The box stays aligned to the world axes. For a round post use **Use circle** and set a radius.
3. Attach a **Signal receiver** to that field. Set channel 1 and clear **Show if active**. The sprite and the obstacle disappear together on the tick the relay is activated. A receiver also controls its descendants. Add a child light or effects emitter to the same branch.
4. Place an **Airlock** beyond the door. Give it a **Trigger zone** on channel 2 and set **Requires** to 1.
5. On the world node add a **Level objective** with channel 2. Clear **All pickups** to make pickups optional. For a 30-second time limit set **Time (ticks)** to 1800. Give the win and loss messages distinct names.
6. Add an empty node and a **Text label**. Try `TIME {remaining}   DOOR {signal:1}`. Set its anchor to **Top**. Add another label to the airlock, choose **World** and set its Y offset to −36 pixels.
7. Press **Play** or run an isolated test in **AI Lab**. Save its replay. Move the first relay and run the recording again to check for a regression.

Free controllers sweep a circle and slide along rectangular and round obstacles, including the rounded corner of an expanded box. Obstacles have explicit world-unit sizes in the movement plane. Their transforms must stay still. An obstacle is separate from a rigid body. Use rigid bodies for physics props and solid tiles for the platform controller. A receiver cannot control a player, physics body, terrain or tile layer.

## Interaction rules

Trigger overlap is measured in XY for 2D or XZ for 3D. The player radius contributes to the overlap. There are up to 256 trigger zones and 32 numbered channels. Channel zero denotes no prerequisite or no exit. A trigger or receiver must use 1 through 32.

| Mode | Effect |
| --- | --- |
| Latch | Turn on once. A script can clear the bit. |
| Toggle | Flip once when the trigger becomes pressed. Release before pressing again. |
| Hold | Keep the channel active while any connected plate is pressed. |

**Needs action** adds the requirement to hold Shift, the south gamepad button or the touch action button. **Min pickups** is a threshold on the number collected. A trigger becomes pressed as soon as all its conditions are true, even when the player already occupies the zone.

Each tick takes the following steps.

1. Scripts read the previous channel and overlap state. Transform, tint, ping and channel writes from a failing invocation are discarded.
2. Characters move. Pickups and hazards update, with one second of immunity after a hit.
3. Triggers sample overlap after movement. They see the newly collected pickups and the channels from the start of the tick. Two toggles on the same channel cancel each other. Latches set bits, explicit script clears take priority, and pressed hold zones keep the effective signal active independently.
4. Visibility, obstacles and the result update. The next movement step uses the new doors. An exit reached on the last allowed tick wins unless a lethal hit occurred on that tick.

**All pickups** counts initially enabled pickups, including those behind a receiver. A hidden parent in the authored scene disables its descendants. Use channel zero and no pickups for a sandbox. Enable **Survive** with a time limit to require staying alive until that tick. A zero hit limit disables death from hazards. A zero time limit disables timeout. Results and timer labels freeze on the terminal tick. Background animation can continue.

## Make a Rust switch

Choose a visible mesh or sprite near the player. Add **Rust script** and select **Presets → Switch**. Parameter 0 sets the channel, initially 1. Parameter 1 sets the interaction radius, initially 2 world units. Connect a separate object with a receiver on that channel. Run the scene and press Shift while standing near the switch. One press changes the signal once, even when held. Press again to switch it off. The switch shows amber when near, green when on and gray when out of range.

The [Rust source](../crates/script/presets/switch.rs) keeps the previous button state in slot 0. Expand **Runtime state** to see it. Its two unit tests run with the [generated Cargo package](../crates/script/README.md#edit-while-the-game-runs).

## React in a script

This script belongs on a node with a trigger. A linked light on channel 8 turns on as the player enters and turns off on exit.

```rust
use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    if ctx.entered {
        ctx.set_signal(8, true);
        ctx.ping();
    }
    if ctx.exited {
        ctx.set_signal(8, false);
    }
}
```

- `ctx.inside`, `ctx.entered` and `ctx.exited` read the last completed overlap test.
- `ctx.signal(n)` reads a channel and `ctx.set_signal(n, value)` queues a change. Scripts see a snapshot until the end of the tick.
- `ctx.has_player` and `ctx.player` expose player availability and world coordinates. `ctx.distance` measures planar distance. `ctx.near(radius)` returns false without an active player.
- `ctx.hits`, `ctx.collected`, `ctx.total`, `ctx.score`, `ctx.complete` and `ctx.failed` expose objective progress. See [Rust scripting](../crates/script/README.md).

Labels support `{score}`, `{collected}`, `{total}`, `{hits}`, `{lives}`, `{time}`, `{remaining}`, `{active}` and `{signal:1}` through `{signal:32}`. Time values are whole seconds. Use up to 64 labels with 256 printable ASCII bytes and eight lines each. Screen labels support corner, top, bottom and center anchors. World labels track a node's projected center.

## Plan and regression-test

```sh
kestrel autoplay relay --out escape.replay.json
kestrel test relay escape.replay.json
kestrel run relay --replay escape.replay.json
```

The planner traces prerequisites from the objective, visits available switches and recomputes routes when channels change. It can press action switches and collect prerequisites. It does not search all possible combinations of timed plates, toggles, script state or moving hazards. Use a recorded player demonstration or explicit control inputs for such puzzles.

`observe` includes the active channel numbers, trigger positions and readiness, objective settings, result and end tick. `step` and `simulate` report enter, leave, activate, hurt, pickup, ping, complete and failed events with responsible node IDs where applicable. Replay expectations may include `failed` and `channels`. The channel list asserts the exact final set, in any order.

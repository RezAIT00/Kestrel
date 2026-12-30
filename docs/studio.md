# Kestrel Studio

Open `Kestrel-Studio.html` locally in a browser with WebGL and WebAssembly enabled. Select the scene title in the top bar for new scenes, sample games, file commands and keyboard help. The left tree lists scene nodes. The right inspector edits the selection. The lower panel holds the asset library, timeline, AI Lab, performance data and messages.

## A first playable level

1. Choose **New 2D scene**. In the asset library click **Ship**. Select **Add component** in the inspector and choose **Player controller**. A free-moving controller uses a planar speed, a collision radius and rectangular movement bounds.
2. Drag an **Orb** from the library into the viewport several units away. Give it a **Pickup** component. Duplicate it with Ctrl+D, then move the new copy. Add an asteroid with **Obstacle** to create a detour. An obstacle blocks the player. A hazard can apply a score penalty.
3. Press Space to play. Steer with WASD or the arrows, hold Shift to boost, or click a destination. Press Esc to stop and return to the saved poses. Use **AI Lab** to run the navigation test and inspect the route. Try **Replays** to capture a manual solution.
4. Choose **Save** to download the editable `.kestrel.json`. **Export** downloads a standalone HTML game, including the player and embedded assets. Open that file in another tab to play without editor controls.

For a side scroller, start with **Sunstep**. Its player uses platform movement with a tile layer. Jump with W, Up, Shift or the south controller button. Holding jump longer increases height. Camera follow, offset and damping are set on the environment. For a 3D game start with **Beacon Bay** or **Ridgeline**. The playable plane is XZ in 3D and XY in 2D.

## Start from a generated level

Choose **Generate level** in the scene menu or **Generate** in AI Lab. Pick a preset or enter “small 3D ruins with 4 crystals and one patrol”. Choose **Generate**. The light line traces a verified run from the white start through the gold pickups. Red dots show patrol starting points. The evaluation shows the number of layouts solved and the duration and hits of the selected route.

Try **New seed** for a different layout, or adjust the [supported constraints](agents.md#generate-a-playable-level). The preview leaves your work intact. **Open level** checks for unsaved changes before loading the new scene. Use AI Lab to watch its replay, train a policy or test your edits. Save the new scene and download the replay if you want to keep both.

## Editing

| Action | Input |
| --- | --- |
| Select, move, rotate, scale | 1, 2, 3, 4 |
| Orbit, pan, zoom | Right drag, middle drag, wheel |
| Frame the selection, reset the view | F, Home |
| Toggle grid, maximize viewport | G, Shift+Space |
| Rename, duplicate, remove | F2, Ctrl+D, Delete |
| Undo, redo | Ctrl+Z, Ctrl+Shift+Z |
| Open, save | Ctrl+O, Ctrl+S |
| Play or pause, stop | Space, Esc |
| Auto-play, restart, sound, game HUD | P, R, M, F1 |

Drag a tree row onto a parent to reparent it. Hierarchies use local transforms. Inspector rotation uses degrees, stored as an XYZW quaternion in JSON. Project node IDs are positive 32-bit integers. The play session owns its simulation state. Stop before structural edits or painting. Undo operates on authored changes. The default depth is 64, reduced for large documents according to their compact JSON size.

The environment controls perspective or orthographic framing, lighting, shadows, sky, fog and post-processing. Start with a small bloom amount and tune its threshold to pick highlights. Glow is computed from a low-resolution copy of a standard-range render target. The final HUD stays sharp. Audio starts off. Press M after a user gesture to open the output device.

## Content and reuse

Click or drag an asset from the library. You can also drop a PNG or JPEG into a 2D scene, or a self-contained GLB, glTF or OBJ into a 3D scene. Files are embedded as base64 data. Include buffers and images in the model file itself. A single import is limited to 9 MiB. The compact scene including all embedded bytes must fit in 15 MiB. Source scene files are limited to 16 MiB. Keep large source assets separately.

Right-click a node in the tree to save its subtree as a prefab. Use the library's **Prefabs** category to place it again or load a `.prefab.json` from disk. Prefab instances are independent copies. Instance creation remaps node and parent IDs, preserving opaque custom data verbatim. Update any references inside custom JSON yourself. The in-memory library can be reused across scenes until the page closes.

Each scene has at most one environment and one player. Body, player and agent components require root nodes and cannot be combined on a single node. A body can be dynamic, fixed or kinematic. Free movement uses navigation obstacles. Walking uses solid 3D colliders and supports height fields. **Impact Yard** and **Pinfall** are good starting points for dynamic bodies.

### 3D materials

Add **Material** to a 3D mesh or model. Start with the surface preset, then edit its tint, roughness, metal and emission or drop your own images on the five map slots. Copy a surface between objects or save a reusable `.material.json`. Removing Material restores the original appearance. See [Painting 3D surfaces](materials.md) for an example and the image budgets.

### Walking and cameras

Choose **Walk** on a 3D player to put the camera at eye level. Use **View distance** for a trailing view. Add fixed rigid bodies for walkable surfaces. [Flux Vault](walking.md) shows how to build a level and record a regression test. Space jumps and Enter pauses while walking. The sticks on a gamepad control movement and look.

### Imported animation

For a GLB or glTF with clips, click **Edit model animation** on the imported asset. Pick a clip by name. A second clip or the model's bind pose can be blended with the first using a factor from 0 to 1. **Offset** is in seconds. Speed may be negative, and **Playing** can freeze an animation at its offset. Playback modes are loop, once and ping-pong. Studio drives imported channels and the authored transform timeline independently, so an animated character can also move along a path. Models play their first animation by default.

For a PNG or JPEG, choose **Set up sprite sheet**. Enter the columns and rows of a uniform grid. Image dimensions must be divisible by the corresponding cell counts. **First** is a zero-based row-major index, **Frames** is the length of the sequence, and 0 uses all remaining cells. Set the rate in frames per second. Choose **Fit frame aspect** after switching from the whole image to a cell. **Pixel art** enables nearest-neighbor sampling. Linear sampling insets UV edges by half a texel. Use **Preview on timeline** to inspect frames without advancing gameplay.

### Particle emitters

Choose **Particle emitter** in the add menu, or add the component to an existing node. Flame, smoke, trail, fountain, fireflies and snow are editable starting points. Switching presets keeps the seed, offset and enabled flag. Size, radius and speed use world units. Positive gravity points down. Spread is a cone half-angle in degrees. The node transform positions and rotates the source, with **Offset** in its local space. **Local** carries existing particles with the node. The default keeps the emitted trail in the world. Each emitter runs on fixed ticks with a seed. Editing previews ambient effects and gameplay pause freezes them.

The 2D player draws emitters above the tile map and below sprites. 3D effects use depth-tested billboards after meshes. Transparent meshes and billboards have separate sort orders. The profiler reports the live particle count. Each scene supports 64 emitters, up to 4,096 reserved slots per emitter and 16,384 combined. Lower rate or lifetime to reduce storage. Particles are visual and do not affect the route planner.

### Audio

Drop an uncompressed mono or stereo WAV into either scene type to add a source. You can also add **Audio source** to an existing node and choose a built-in click, impact or laser. **Preview sound** enables output and plays a single non-spatial preview. A standalone game starts muted. Use M to enable audio. WAV files are embedded in the scene and decoded in memory. The mixer supports integer PCM and floating-point WAV. See the [audio guide](../crates/audio/README.md) for formats.

Start plays once and Loop repeats while the node is active. Pickup, Hurt, Ping, Activate, Failed and Complete replace the corresponding default cue. **Own events** restricts positional cues to the node that produced them. Completion is global. A script can emit a Ping. Spatial playback places the listener at the player or the camera target, pans sources with the view and attenuates from **Near** to **Far** in world units. Loops follow their node. Pausing freezes playback and stopping clears it. Scenes have up to 64 authored sources. The player limits simultaneous game voices to 96.

## Maps and terrain

- **Tiles** — Open the tile library in a 2D scene. Create a layer or use the existing one. Select a swatch, then paint, flood fill or erase. A stroke is one undo step. Esc exits the brush. Water, stone, hedge and lava tiles are solid. The same grid is used for rendered edges, controller movement, navigation and physics. One layer may contain up to 256 by 256 tiles.
- **Terrain** — In a 3D scene add a terrain from the scene menu or select the existing landscape. Choose a preset, seed and grid. Drag the brush to raise, lower, smooth or flatten. Flatten samples the first point in the stroke. Finish the stroke to commit it, or use Esc to cancel. Seed and brush edits are stored with the scene. Add **Follow terrain** to a root object to place it at the sampled height plus its Y offset. **Align** follows the surface normal. Ground following does not create a height-field collider for arbitrary rigid bodies. Water and procedural foliage are decorative.

## Build a game with switches

Open **Relay Run**. Its inspector components link the two energy gates with numbered relays and the exit. Select **Cargo orbit** and set the **Level objective** time limit to 120 ticks. **AI Lab → Run test** will fail because two seconds is too short. Undo and rerun to see the successful route. [Follow the full walkthrough](interactions.md) to build a door, author a timer and write trigger scripts.

In a browser with touch support, the game shows a left stick and a right action button while playing. You can still tap open space to move. Set **Portrait width** on a 2D environment to follow the player horizontally on tall screens. Set **Width** to the full level width including margins and **Span** to its height. A zero portrait width uses the regular camera.

## Animation and scripts

**Motion** adds a spin in radians per second or a bob. For authored motion, select a node, open **Timeline**, and record a pose. Scrub to another frame and change the transform in the inspector. With a clip selected, timeline transform changes record keys at the playhead. Adjust easing and preview the clip, then play the scene. Transform clips run at 60 frames per second. Parent transforms still apply.

Add **Rust script** to run an ordinary Rust module once per fixed tick. Try one of the compiled presets first. Select **Tern** in Beacon Bay, expand the editor, and change the height in the boat's motion.

```rust
use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.offset(0.0, (ctx.time * 2.0).sin() * 0.3, 0.0);
}
```

The expanded Rust editor provides syntax highlighting, line numbers and indentation. Use **Go to** on a compiler error to select its token. In the inspector, expand **Runtime state** and step the simulation to see the 32 persistent values, the last invocation’s fuel usage and any fault.

**Build & apply** uses the installed Rust compiler through a directory you choose. For an offline browser without directory access, save the `.rs` file and run `kestrel script build filename.rs`. Import the resulting `.wasm`. A module carries its editable source and runs in both players. The [Rust scripting guide](../crates/script/README.md) covers local builds, IDE integration, triggers, state and live reload. Only compile source you trust.

## Inspect a playtest

Open **AI Lab**, choose **Run test** and then **Inspect**. You can also open a saved recording from **Replays** and select **Inspect timeline**. The viewport pauses at tick zero. Release the slider to seek, use **−1** and **+1** to step, or pick a collision, pickup or switch from the events menu. Each tick represents 1/60 second.

**Frame data** shows the input, next action, active channels, character pose and AI sensors for the selected tick. **Resume** plays the remaining controls from that point. **Exit** restores the authored scene. Your active game state is replaced when you start inspecting a replay. Save a recording first if you want to return to the same playthrough. Audio and transient effects are cleared on seek. The [command line and assistant tools](agents.md#inspect-a-recorded-decision) can inspect the same data without interrupting play.

## Saving and recovery

**Levels** opens the [multi-level organizer](games.md). You can combine 2D and 3D scenes. Keep a key unique across levels and select **Check levels** to run one isolated playtest per level. Pending changes in the organizer apply when you choose **Open** or **Apply**. In the level generator, **Add to game** keeps the current scene open and appends the verified level. **Open level** replaces the project after the usual save prompt.

The viewport display menu can cap rendering at 30 fps. The cap is on by default in Studio. It preserves the 60 Hz simulation and reduces redraws on faster displays.

Save frequently. Studio tries to keep the last edited scene under two million characters in browser storage. The project menu offers **Restore last draft** when a backup exists. Browser policies can disable local storage or isolate it by file. Downloads are the durable copy. Script drafts must be applied before saving. Undo history, selections, camera navigation, temporary simulation state and recording controls are editor state. Save replays and prefabs separately. For reversible automated changes and scripted tests, see [Agents and regression testing](agents.md).

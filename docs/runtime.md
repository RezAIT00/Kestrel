# Rust runtime

## One game on native and the web

Create a project with `kestrel new demo 2d`. The generated manifest points at the SDK's `crates/kestrel` directory. Its entry point implements `Game`. This is a complete replacement for the template's `src/main.rs`.

```rust
use kestrel::prelude::*;

struct Dot(Vec2);

impl Game for Dot {
    fn fixed_update(&mut self, e: &mut Engine, step: Step) {
        let input = &e.fixed_input;
        let dir = vec2(
            (input.down(Key::D) as i8 - input.down(Key::A) as i8) as f32,
            (input.down(Key::S) as i8 - input.down(Key::W) as i8) as f32,
        );
        self.0 = (self.0 + dir.normalize_or_zero() * 240. * step.dt)
            .clamp(Vec2::ZERO, e.size);
    }

    fn update(&mut self, e: &mut Engine, _: Frame) {
        if e.input.pressed(Key::Escape) {
            e.quit();
        }
    }

    fn draw(&mut self, _: &mut Engine, g: &mut Graphics) {
        g.canvas.circle(self.0, 16., vec4(1., 0.65, 0.2, 1.));
    }
}

fn main() {
    run(Config::new("Dot", 960, 540), Dot(vec2(480., 270.)));
}
```

The Rust `run` entry point sets up the event loop and owns GPU resources. The host type-erases the game at the event boundary to keep repeated template links small. Game state and ECS queries remain statically typed. Use `Runner::new(&config, game)` and call `advance(seconds)` directly for a server or a repeatable test.

- `Game::start` runs once. Install reusable system groups with `Engine::install`.
- `fixed_update` runs for each simulation step, followed by `Engine::fixed`. A fixed update sees `Step` in world resources and gets its own input edges through `fixed_input`.
- `update` runs once per presentation frame, followed by `Engine::presentation`. Use `input` for UI and camera handling. A frame may contain zero or multiple fixed ticks.
- `draw` builds a new render queue. The default host uses a 60 Hz clock with up to eight catch-up steps. Interpolate positions with `e.frame.alpha`. `Config::lockstep` advances one tick interval per presented frame for deterministic capture. Headless clients supply their own delta.
- `shutdown` is idempotent at the runner boundary. Drop owned GPU assets using their renderer's removal methods when they are no longer needed. The window host clears remaining GPU resources at shutdown.

## Rendering

3D is right handed and Y-up. Window and sprite coordinates start at the upper left and Y increases downwards. Angles in the Rust math APIs use radians. Scene node rotations use XYZW quaternions. Inspector rotation fields and scene camera yaw and pitch use degrees.

Use `g.upload_mesh(&mesh)?` for static geometry. For skinning, waves or cloth with fixed triangles, call `g.upload_dynamic_mesh(&mesh)?` once and then `g.update_vertices(id, &vertices)?` before drawing. Supply every vertex in the original order. A successful update returns the new local bounds. Invalid attributes or a different vertex count leave the previous upload intact. Use `g.scene.replace_mesh` when topology changes.

A frame submits the optional sun shadow pass, `g.background`, `g.scene`, `g.world2d`, optional screen passes, and `g.canvas`. The final canvas is for text, UI, controls and debug geometry that should remain sharp after world effects. Upload a mesh once through `g.upload_mesh` and reuse its handle with `g.scene.draw`. The 2D renderer batches adjacent compatible draw commands.

```rust
// Enable the "postfx" feature and assign the desired settings in draw.
g.post = kestrel::PostProcess {
    bloom: 0.45,
    threshold: 0.75,
    vignette: 0.18,
    ..Default::default()
};
```

The post-processor allocates targets on demand and releases them on bypass. Color grading uses one pass. Bloom uses three additional quarter-resolution passes. Its source is RGBA8, with no floating-point HDR target. Render metrics separate shadow work from the main draw count.

## Select features

| Feature | Main API and documentation |
| --- | --- |
| Core | [Generational ECS, queries, resources, schedules](../crates/ecs/README.md), [input and replays](../crates/input/README.md), clock, runner and RNG |
| `window` | Native and WebAssembly event loop on miniquad |
| `2d` | [Sprites, shapes, paths, camera, text](../crates/draw2d/README.md) |
| `3d` | [GPU meshes, materials, lighting, culling and shadows](../crates/draw3d/README.md) |
| `postfx` | World color grading, bloom, vignette, RGB separation and pixelation |
| `geometry` | Mesh and image data, primitives, ray queries and triangle BVH |
| `import` | [OBJ, glTF, GLB and image loaders](../crates/import/README.md). Combine with `3d` for `kestrel::model`. |
| `physics2d` and `physics3d` | [2D bodies, constraints and queries](../crates/physics2d/README.md), [3D collision and dynamics](../crates/physics3d/README.md) |
| `animation` | [Key tracks, blending, skeletons, IK and markers](../crates/animation/README.md) |
| `scene` and `project` | [Node graph, revisions, patches, undo and prefabs](../crates/scene/README.md), typed scene player, controllers, terrain, planning and tests |
| `script` | [Rust gameplay modules, live reload and bounded WebAssembly execution](../crates/script/README.md) |
| `nav` and `ai` | [Grid routes, flow fields and crowds](../crates/nav/README.md), [behavior, utility, planning and model integration](../crates/ai/README.md) |
| `audio` | [Mixer, sources, WAV, Windows and web output](../crates/audio/README.md) |
| `particles` | [Seeded emitters, forces, curves and bursts](../crates/particles/README.md). Combine with `2d` for `kestrel::effects`. |
| `tiles` and `terrain` | [Tile layers, editing and collision](../crates/tiles/README.md), [height fields, streaming chunks, sculpting, voxels](../crates/terrain/README.md) |
| `ui` | [Layout, input and controls](../crates/ui/README.md). Combine with `2d` for `kestrel::interface`. |
| `assets` | [Virtual files, handles, reloads and deterministic packs](../crates/assets/README.md) |
| `tasks` | [Task execution and profiling](../crates/tasks/README.md) |
| `net` | [Snapshots, rollback, reliability and native UDP](../crates/net/README.md) |
| `sockets` | [Binary WebSocket clients, a native room host and Arc Rally](multiplayer.md), plus the `net` APIs |
| `bridge` | Browser game commands and events, including mobile text input |
| `full` | All of the above |

Use `cargo doc --workspace --all-features --no-deps --locked` to generate the complete local API reference. Start with `target/doc/kestrel/index.html`.

## Boundaries

A custom Rust game owns its input, assets and logic. It can use individual libraries or drive `Project` directly. Studio edits the built-in scene format and cannot infer components from arbitrary Rust code. Custom WebAssembly imports must be supplied by the host. The bundled web host provides the miniquad bridge, controller, audio and scene messages used by the included games.

Networking, job scheduling, extended animation APIs and UI widgets are Rust APIs. The sample games do not provide a public multiplayer service. The network library does not supply authentication or encryption. Treat its transports as building blocks for controlled environments. Native audio output is wired for Windows, with Web Audio in the browser.

# Kestrel

A modular Rust game engine and offline scene editor. Build a game with Rust, or edit a project, run it and export a standalone HTML file without recompiling. Windows and the browser use the same player and 60 Hz simulation.

## Start here

[Download Kestrel](https://github.com/RezAIT00/Kestrel/releases) to get `Kestrel-SDK-Windows-x64.zip`, the standalone Studio editor and a playable browser game. Extract the SDK to use the Windows player, compiler tools and sample projects.

**Low-CPU mode on Windows** — Run `.\tools\quiet.ps1 .\kestrel.exe dev my-game --check` or `.\tools\quiet.ps1 cargo check -p kestrel-project` to limit that command and its children to one logical processor at below-normal priority, with a combined 2% CPU cap. The packaged editor and data-only games work without compiling Rust.

**Play Expedition** — Open `games/Expedition.html` in the Windows SDK. Travel from the 2D flight deck to a first-person vault and back to Beacon Bay. Press P for a route, Enter to advance after a win and Shift+R to start over. Open `games/Expedition.game.json` in Studio to change the levels.

**Portable Windows SDK** — Extract the entire ZIP. Open `Kestrel-Studio.html` in a WebGL-capable browser. Pick a sample in the upper left and press **Play**. Open **AI Lab** and choose **Run test** to solve the scene or **Replays** to record your own controls. Use **Inspect** to jump to individual ticks and events. **Levels** organizes a game and tests its levels. **Save** downloads the scene or entire game document. **Export** downloads an offline game.

**Windows player** — Double-click `kestrel-player.exe` to play Beacon Bay or drop a scene JSON onto the executable. To run another sample, open a terminal in the SDK folder.

```powershell
.\kestrel-player.exe sunstep
.\kestrel.exe run ridgeline --autoplay
.\kestrel.exe sample beacon my-bay.kestrel.json
.\kestrel.exe run my-bay.kestrel.json --watch
.\kestrel.exe run my-bay.kestrel.json --edit --watch
```

**Source checkout** — Use stable Rust with the native target's build tools. The workspace uses edition 2024 and declares Rust 1.90 or later. Install the WebAssembly target once for browser builds. The first build may download dependencies.

```sh
cargo play beacon
cargo run -p kestrel --example bounce
cargo run -p kestrel --example orbit
rustup target add wasm32-unknown-unknown
cargo studio
cargo kestrel export sunstep dist/sunstep.html
cargo kestrel desktop sunstep dist/Sunstep
```

Open `dist/Kestrel-Studio.html` directly. The browser player embeds its WebAssembly, scene, platform bridge, and dependency notices. It requires no Node installation, web server, HTTP fetches or accounts. For a desktop game, share the entire generated folder and launch `Play.exe` on Windows. It loads `Play.kpak` beside the executable.

The native editor supports selection, transform gizmos, undo and guarded file saves. Ctrl+S writes the open JSON scene, or creates a new file for a built-in or packed scene. Ctrl+Shift+S switches to a numbered copy. Use `--save-as NEW.json` to choose a new file before entering the editor. The watcher preserves play state across compatible script replacements and restarts the simulation for structural changes. Use the browser Studio for the full inspector and asset library.

For native SDK commands in the rest of this guide, use `.\kestrel.exe` in PowerShell or replace `kestrel` with `cargo kestrel` in a source checkout.

## Make a game without compiling

In Studio, click **Levels** to choose scenes and arrange their play order. **Save** downloads a game document. **Export** makes one offline HTML file. Use the CLI for editable folders with separate source files, automatic reload, regression checks and native exports.

```sh
kestrel new Voyage game starwake relay vault beacon
kestrel dev Voyage --level vault
kestrel verify Voyage --out recordings
kestrel run Voyage --profile progress.json --fps 30
kestrel bundle Voyage Voyage.game.json
kestrel export Voyage Voyage.html
kestrel desktop Voyage Voyage-Windows
```

See [game folders and checkpoints](docs/games.md) for source paths, supported file types, save rules and controls. The `2d`, `3d` and `arena` templates below are standalone Rust projects.

## Try the games

| Scene | What to try |
| --- | --- |
| `beacon` | Orbit a coastal island, collect five shards and watch the companion follow. |
| `starwake` | Steer a ship through a field of hazards with a bloom pass. |
| `mosslight` | Find a path through a forest. Paint water over a bridge and rerun the solver. |
| `sunstep` | Run and jump across a mountain trail. Record and replay the ten-fragment route. |
| `ridgeline` | Sculpt a height field. Change its seed, water level and foliage density. |
| `relay` | Power two switches, avoid patrols and reach the airlock before time runs out. [Build a puzzle](docs/interactions.md). |
| `vault` | [Play Flux Vault in first person](docs/walking.md). Recover four cells, climb the stairs and cross the gate. |
| `yard` | Click individual rigid bodies to launch them through a 3D stack. |
| `pinfall` | Try the 2D rigid-body sandbox with a field of pegs. |

Move with WASD, arrows, a gamepad or a click/tap. Hold Shift to boost. In Sunstep, W, Up, Shift or the south gamepad button jumps. Press P for route planning, M for sound, Space to pause, R to restart and F1 to hide the overlay. Right drag orbits and middle drag pans. A mouse wheel changes zoom. Touch devices get a thumbstick and an action button. On a phone, Relay Run follows the player across the station in portrait mode and shows all three rooms in landscape.

## Play or build a multiplayer game

**Arc Rally** runs in a browser or a native window. Play against a bot, share a keyboard or touchscreen, or host a two-seat room on your machine. The SDK includes a playable build and editable Rust project with its own host, browser client and prediction code.

```sh
kestrel arena
kestrel arena --serve
kestrel arena --connect ws://127.0.0.1:3791
kestrel new my-rink arena
```

Use separate terminals for the host and client. See [multiplayer setup and controls](docs/multiplayer.md). Use trusted networks only. The sample has no player authentication.

## Make a Rust game

```sh
kestrel new my-game 2d
kestrel warm 2d
kestrel dev my-game --build
kestrel dev my-game --web dist/my-game.html
cd my-game
cargo run
cargo build --release --target wasm32-unknown-unknown
```

Use `3d` for the orbit template. For fast iteration across projects, run `kestrel warm` once and use `kestrel dev my-game` to play. The development command shares artifacts across trusted projects. Add `--web` to warm up the browser target. Plain Cargo works independently. From the game directory, run the SDK executable with `web target/wasm32-unknown-unknown/release/my-game.wasm dist/game.html`. The scaffolder links the SDK sources by a local path. Update the game's dependency path if moving the SDK.

The default engine features include 2D and 3D. For a smaller dependency graph, specify `default-features = false` and select only what you need. The core works without a display. The two template sources are [bounce.rs](crates/kestrel/examples/bounce.rs) and [orbit.rs](crates/kestrel/examples/orbit.rs).

## Write gameplay in Rust

Each scripted node runs a standard Rust module. Here is a complete behavior.

```rust
use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.offset(0.0, (ctx.time * 2.0).sin() * 0.3, 0.0);
}
```

For a live edit, use the Windows SDK with Rust and its WebAssembly target installed.

```powershell
rustup target add wasm32-unknown-unknown
.\tools\quiet.ps1 .\kestrel.exe new Harbor game beacon
.\tools\quiet.ps1 .\kestrel.exe script project Harbor\scripts
.\tools\quiet.ps1 .\kestrel.exe dev Harbor --rust
```

Edit `Harbor/scripts/01-beacon-8.rs`, then save. Only the changed behavior is compiled. In Studio, select **Tern → Rust script** to edit the sailboat. Link a local compiler directory or import the compiled `.wasm`. The [scripting guide](crates/script/README.md) covers both workflows and the [typed Rust API](crates/script/src/context.rs).

## Generate a playable scene

In **AI Lab**, choose **Generate level**. Try “small 3D keep with four gems and one guard”. Inspect the map and the winning route, open the level and watch its solution. The generator understands a [small vocabulary and typed constraints](docs/agents.md#generate-a-playable-level). It runs locally.

```sh
kestrel generate keep.json --prompt "small 3D keep with four gems and one guard" --seed 42 --replay keep.replay.json
kestrel test keep.json keep.replay.json
kestrel run keep.json --replay keep.replay.json
kestrel export keep.json keep.html
```

## Playtest a change

```sh
kestrel autoplay beacon --out bay.replay.json
kestrel test beacon bay.replay.json
kestrel run beacon --replay bay.replay.json
kestrel test beacon bay.replay.json --patch samples/patches/lantern.json
kestrel learn beacon bay.replay.json --out bay.policy.json
kestrel sense vault
kestrel coach starwake --out flight.policy.json
kestrel evaluate starwake flight.policy.json --ticks 900
kestrel predict beacon bay.policy.json
kestrel evaluate beacon bay.policy.json --ticks 900
kestrel run beacon --policy bay.policy.json
```

The planner uses navigation and controller simulation. In **AI Lab**, choose **Train policy** after a playtest or recording. A local decision tree learns which controls to apply from the live player and goal state. The **Policies** menu can explain a choice, run the controller and test altered starts. A separate MCP server exposes scene inspection, guarded edits, learning, tests and live stepping to an AI client you choose. Studio does not transmit projects to a hosted model. There is no bundled language model.

## Guides

- [Studio and controls](docs/studio.md) covers scene authoring, transforms, prefabs, terrain, tiles, scripts, animations and export.
- [3D materials](docs/materials.md) shows how to create and reuse procedural surfaces and texture maps.
- [Rust runtime](docs/runtime.md) covers the game loop, optional crates and rendering order.
- [Agents and regression testing](docs/agents.md) covers MCP, the browser API, scene patches and replay assertions.
- [Build and verification](docs/build.md) covers performance measurement, native and web tests, packaging and limitations.

## Scope

This is a working 0.1 engine. The packaged desktop target is Windows x64. The browser tests use Chromium with WebGL 1. Other native targets, phone hardware, consoles, driver combinations and large production projects have not been qualified. Studio exposes a subset of the Rust libraries. There is no claim of general feature or performance superiority over another engine.

The workspace packages are private. The SDK contains notices for dependencies in `THIRD-PARTY.txt`. Browser builds include their own notices. No distribution license for the original project has been selected.

# Rust gameplay scripts

Write ordinary Rust 2024 in a `.rs` file. The one required entry point is `pub fn update(ctx: &mut Context)`. It runs once per fixed tick for a visible scripted node. Use functions, enums, traits, structs, loops, pattern matching and standard Rust math. This example rotates a light and activates a gate.

```rust
use kestrel::script::Context;

struct Gate(u8);

impl Gate {
    fn tick(&self, ctx: &mut Context) {
        if ctx.entered {
            ctx.set_signal(self.0, true);
            ctx.ping();
        }
        if ctx.exited {
            ctx.set_signal(self.0, false);
        }
    }
}

pub fn update(ctx: &mut Context) {
    ctx.turn(0.0, ctx.dt * 1.5, 0.0);
    Gate(8).tick(ctx);
}
```

Give the node a trigger to generate the enter and exit events. The [floating boat](presets/float.rs), [patrol](presets/patrol.rs), [pulse](presets/pulse.rs), [signal indicator](presets/signal.rs) [pressure plate](presets/plate.rs) and [interactive switch with two ordinary Rust tests](presets/switch.rs) are working examples.

## Build one file

The developer needs stable Rust 1.90 or newer and the [wasm32-unknown-unknown target](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html). A player needs neither. Extract the Windows SDK. For a low CPU budget, use the following commands from the SDK directory.

```powershell
rustup target add wasm32-unknown-unknown
.\tools\quiet.ps1 .\kestrel.exe script new boat.rs
.\tools\quiet.ps1 .\kestrel.exe script build boat.rs
.\tools\quiet.ps1 .\kestrel.exe script attach beacon 8 boat.wasm --out harbor.json
.\tools\quiet.ps1 .\kestrel.exe run harbor.json --fps 30
```

Edit `boat.rs` in your usual Rust editor. Run `script build boat.rs` to rebuild the neighboring `boat.wasm`. A cached result skips the compiler when the source is unchanged. Use `--force` after changing the toolchain or guest API. The compiler runs `rustc` on the behavior and a small interface without relinking the engine. You can also pass a folder containing several `.rs` files. It processes direct children one at a time.

The source is a self-contained module. The guest [wrapper](guest/lib.rs) provides the [Context](src/context.rs) type. The script can use the Rust standard library supported by the WebAssembly target. The behavior module forbids unsafe Rust. Standalone scripts have no package dependencies or host imports. For third-party crates, OS services, ECS systems and custom render passes, build a Rust game with `kestrel new DIR 2d` or `kestrel new DIR 3d`. See the [runtime guide](../../docs/runtime.md).

## Edit while the game runs

```powershell
.\tools\quiet.ps1 .\kestrel.exe new Harbor game beacon
.\tools\quiet.ps1 .\kestrel.exe script project Harbor\scripts
.\tools\quiet.ps1 .\kestrel.exe dev Harbor --rust
```

Open `Harbor/scripts` in a Rust editor. Edit `01-beacon-8.rs`. Change the height in `ctx.offset` from `0.06` to `0.25` and save. The CLI compiles the changed file. The running player checks the replacement in a separate simulation, then transfers the node's state slots. A failed build leaves the previous module in place. A scene with stale source and module bytes is rejected on a new load until you rebuild.

For a ready-made example with tests, use `kestrel script new Harbor/scripts/Switch.rs switch` and rerun `kestrel script project Harbor/scripts`. The switch reacts only to a new action press within range. Creating a file alone does not attach it to a node.

Use `kestrel script project DIR` for completion, go-to-definition and ordinary Rust tests. It creates a small Cargo package with the real API and a module for each script. It has no external dependencies. Rerun it after adding, removing or renaming files. The generated files are `Cargo.toml` and `.kestrel-rust/{lib,script}.rs`. Edit the behavior files in the script directory. The in-game compiler still builds each independently. Keep code in each script self-contained.

For example, add this unit test to the floating boat source and run `cargo test --offline --manifest-path Harbor/scripts/Cargo.toml`.

```rust
#[test]
fn boat_rises() {
    let mut ctx = Context { dt: 1.0 / 60.0, ..Default::default() };
    update(&mut ctx);
    assert!(ctx.position[1] > 0.0);
}
```

`kestrel script watch DIR` runs only the script watcher. `kestrel dev Harbor --rust --check` builds changed scripts and validates the game without opening a window. Omit `--rust` when working exclusively with precompiled modules.

## Studio

1. Select a compatible node and choose **Add component → Rust script**. In Beacon Bay, select **Tern**, the sailboat, to open an existing script.
2. Choose **Presets** to swap in a precompiled behavior. Change its eight numeric parameters without compiling a new module. **Revert** discards an unbuilt draft.
3. For custom code, expand the Rust editor. Use Tab and Shift+Tab to indent or outdent a selection. Choose **Save .rs**, run `kestrel script build filename.rs`, and **Import** the neighboring `.wasm`. Importing `.rs` alone loads an editable draft.
4. For direct builds in browsers with read/write directory access, run `.\tools\quiet.ps1 .\kestrel.exe script studio RustBuilds` from the Windows SDK. Leave that terminal running. Click **Link compiler** and choose the same directory. Press **Ctrl+Enter** or **Build & apply**. When rustc points to a line in the script, **Go to line:column** selects the reported token. Studio applies the result only if the selected document and draft still match.
5. **Save** and **Export** include the last successfully applied module and its editable source. The exported game runs offline. Save unbuilt drafts separately.

The link uses a local directory. It does not open a network listener. Choose a dedicated, trusted directory. The watcher handles only `studio-` plus 24 hexadecimal digits followed by `.rs`. It leaves the source, successful `.wasm` and a `.build.json` result for each build. Stop it with Ctrl+C. You can archive or remove old jobs after unlinking.

## Context at 60 Hz

| Field or method | Meaning |
| --- | --- |
| `ctx.dt`, `ctx.time`, `ctx.tick` | Step duration, elapsed seconds and step index |
| `ctx.first`, `ctx.state[0..32]` | First update and 32 persistent per-node `f32` slots. Slot indices carry across script-only reloads. |
| `ctx.params[0..8]` | Eight authored `f32` parameters, read again every update |
| `ctx.position`, `ctx.origin` | Current and authored local coordinates in XYZ order |
| `ctx.offset(x,y,z)`, `ctx.move_by(x,y,z)` | Offset from origin or add a displacement to the current position |
| `ctx.turn(x,y,z)`, `ctx.tint` | Accumulate local Euler angles in radians or set an RGB multiplier |
| `ctx.axis`, `ctx.action`, `ctx.jump`, `ctx.look` | Planar input, action, jump and camera deltas |
| `ctx.player`, `ctx.has_player`, `ctx.forward`, `ctx.grounded` | Player position, availability, forward direction and contact state |
| `ctx.distance`, `ctx.near(radius)` | Planar distance to the player and radius test |
| `ctx.inside`, `ctx.entered`, `ctx.exited` | Most recent trigger state and edges |
| `ctx.signal(n)`, `ctx.set_signal(n, value)` | Read or queue a channel change for channels 1 through 32 |
| `ctx.ping()` | Request one audio cue for this node |
| `ctx.score`, `ctx.hits`, `ctx.collected`, `ctx.total`, `ctx.complete`, `ctx.failed` | Snapshot of objective progress |

`kestrel script api` prints the typed Rust definitions. The player commits only position, rotation delta, tint, pending signals, ping and persistent state. Other fields are snapshots. Identical scripts in a scene share translated code, including across parameter-only edits. Each guest has private memory. Use the state slots for data that must survive a live build. A reset starts fresh.

## Inspect a running behavior

Select a scripted object and expand **Rust script → Runtime state**. Studio shows the last update tick, the interpreter fuel charged for that call, all 32 state slots and any trap message. Nonzero slots are highlighted. Pause or step through a recorded playtest to compare values at specific ticks. Fuel is an interpreter work limit, independent of wall time.

The same observations are available to game tools. For example, to inspect the sailboat in Beacon Bay, use this in the browser console.

```js
const { nodes } = await Kestrel.invoke("observe", { nodes: [8] });
console.log(nodes[0].script);
```

The MCP tools `kestrel_observe` and `kestrel_step` accept the same `nodes` selection. `kestrel frame SCENE REPLAY TICK` and `kestrel_replay_at` return a `scripts` array in an isolated snapshot. Before the first update, `last_tick` and `fuel_used` are null. A fault retains the last committed slots and records the failed invocation. No guest code runs just to read live state.

## Execution and trust

**Compile only source you trust.** Rust [compile-time macros](https://doc.rust-lang.org/std/macro.include_str.html) can read files while compiling. The compiler is an explicit local tool. Opening a game, importing a module, MCP inspection and replay testing never invoke the native compiler. The embedded source is an editing aid. Rebuild from reviewed source when provenance matters.

The same [Wasmi runtime](https://docs.rs/crate/wasmi/2.0.6) executes modules on native and browser targets. The host checks the entry points, prohibits imports, limits linear memory to 512 KiB per instance and supplies 65,536 units of interpreter fuel per update. One script accepts up to 32 KiB of UTF-8 source and 256 KiB of compiled module including the source section. A trap, exhausted budget or invalid output leaves that invocation's changes uncommitted and disables that script until reset or replacement. The rest of the scene continues.

The standalone `.wasm` includes a versioned source section and exports the guest API. `kestrel script info FILE.wasm` returns the portable script component as JSON for scene tools. A game folder stores both `filename.rs` and `filename.wasm` beside each other. Game and scene JSON embed both, with the binary encoded as base64. The inspector omits binary data from AI context.

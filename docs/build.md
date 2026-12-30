# Build, measure and package

Use stable Rust with a native linker and the `wasm32-unknown-unknown` standard library. On Windows the builds here used the x64 MSVC toolchain. You can run the unpacked applications and standalone games without installing Rust. Editing Rust or rebuilding the SDK requires the toolchain and Cargo's package cache or network access.

## Keeping CPU use low on Windows

Run a command under `tools/quiet.ps1` to give the build and its children one logical processor and below-normal Windows priority. Cargo builds and Rust tests use one worker. The launcher puts its command in a private Windows job with a 2% hard cap on aggregate CPU time. The calling shell stays outside this job, with its original settings. Other applications can still use the rest of the processor. No system or Cargo settings change. Expect longer clean builds. Avoid running multiple copies.

```powershell
.\tools\quiet.ps1 cargo check -p kestrel-project
.\tools\quiet.ps1 cargo test -p kestrel-project --test games --all-features
.\tools\quiet.ps1 .\kestrel.exe dev my-game --build
.\tools\quiet.ps1 .\kestrel.exe run starwake --fps 24
```

The launcher checks the assigned limit before starting your program. Windows hosts that deny nested jobs may reject the command. Run `python tools/check_quiet.py` directly to verify the job limits, child process, argument handling and exit status with no benchmark workload. Each launcher creates its own CPU budget. Run one at a time.

For packaged scene games, editing components, choosing Rust presets and running the prebuilt player with `--watch` require no compiler. Building changed `.rs` source requires Rust and the WebAssembly target.

The wrapper also requests 30 fps for the native scene player. Studio and native edit mode default to 30 fps. In the browser, Studio keeps the last image while an edited or paused scene is still. Input, resizing or an editor command wakes the viewport immediately. Static views refresh once a second and particle previews refresh at up to 12 fps while idle. Play mode renders normally. The profiler separates update and render rates. In Studio use the viewport display menu's **Limit to 30 fps** toggle. The native player accepts `--fps 10` through `--fps 360`, or `--fps 0` to follow the display. Append `?fps=30` to a scene game's HTML URL or call `await Kestrel.request("frame_limit", {fps:30})`. Rust games can set `Config.max_fps` at creation or `Engine.max_fps` while running. The native window sleeps between frames. WebAssembly can skip a presentation callback while retaining its pending inputs. The fixed simulation rate is independent of this cap during ordinary play. Lockstep recordings with a specified frame count take one tick per frame.

## Fast iteration

Choose the shortest path that exercises your change.

- **Scene edits** — Studio applies transforms, precompiled script modules and component changes in memory. Saving JSON, replaying a test and exporting a browser game from Studio do not invoke the compiler.
- **Rust scripts** — Use `kestrel dev my-game --rust` for live builds of trusted scripts. Only a changed `.rs` file and its small interface go through rustc. The player loads the new module without a full game build. Use [script project](../crates/script/README.md#edit-while-the-game-runs) to get Rust editor support and run unit tests.
- **Game code** — Run `kestrel warm` once per SDK and toolchain. Then `kestrel dev my-game --check` type-checks, `kestrel dev my-game --build` links, and `kestrel dev my-game` builds and plays. `kestrel warm 2d --web` primes the browser target. `kestrel dev my-game --web dist/game.html` builds and packages a browser game.
- **Engine changes** — Target the affected crate, such as `cargo test -p kestrel-project`. Run the workspace suite before distributing a release. `cargo build --timings` reports the compilation graph.
- **Distribution** — Use `--release` for optimized gameplay and the `dist` profile for shipped binaries. Development uses incremental builds with debug information disabled. To debug with source locations, set `CARGO_PROFILE_DEV_DEBUG=1` and rebuild.

The game templates consume the engine as a path dependency with only the features they need. The window backend dispatches through the game interface to avoid regenerating its platform loop for each game. The warmup manifests compile the same dependency graphs as standalone projects. Put `KESTREL_CACHE` on a fast writable disk for the shared game target directory. Without that override the CLI uses `CARGO_TARGET_DIR` when configured, or the SDK's `target/games`. Use separate caches across trust boundaries. Building Rust runs project code, including build scripts and procedural macros. Changing features, Rust versions, profiles, compiler flags, linkers or dependency versions can invalidate reuse.

## Local measurements

Recorded with the default linker, Windows x64 MSVC, a Core i7-13700K (24 logical CPUs), Rust and Cargo 1.97.0. These are local wall-clock measurements. Timings vary with hardware, antivirus settings, file caches and other work. A clean build starts with an empty target directory and dependencies already downloaded. Clean builds and warmup were single trials. Repeated timings are medians of seven trials.

| Operation | 2D template | 3D template |
| --- | ---: | ---: |
| Clean development build | 4.61 s | 4.49 s |
| Unchanged build | 95 ms | 88 ms |
| Source edit plus check | 169 ms | 162 ms |
| Source edit plus link | 410 ms | 503 ms |
| First build of another project after warmup | 520 ms | 500 ms |

One shared warmup for both templates took 4.94 s. The display-free engine library took 3.78 s to build cleanly and the sample player took 11.50 s. A game edit here changes a numeric constant in a template's Rust source. It does not rebuild a library or exercise a large downstream game. These results measure compiler iteration, independent of runtime speed. See [raw times](build-times.json) for individual trials.

A [second run with nine trials](build-times-followup.json) measured median edit-and-link times of 561 ms for the 2D template and 580 ms for 3D. Median edit checks were 242 ms and 217 ms respectively. Both sets of measurements predate the low-CPU wrapper. Expect different timings with a single worker. Use the prebuilt player and [game folders](games.md) to skip Rust code generation and linking during scene, material and script parameter edits. Timings here cover standalone Cargo templates. They do not measure the script compiler.

```sh
cargo fetch --locked
python tools/bench.py --repeats 7
python tools/bench.py --only-templates --keep
python tools/bench.py --only-shared
```

The benchmark uses isolated targets under `.lab/measurements` and removes its own temporary tree on exit unless `--keep` is requested. The shared test gives each game a fresh name and times the CLI including its Cargo invocation. It excludes project generation. Use `--output` to change the JSON report path.

## Simulation timings

Use a release build or an extracted Windows SDK for timing. The CLI returns JSON with one row per workload.

```sh
kestrel bench --all --runs 21
kestrel bench ridgeline --replay route.replay.json
kestrel bench yard --idle 600 --runs 30
```

Each objective scene gets a plan from one isolated playthrough. The two physics sandboxes receive 300 idle ticks by default. A replay replaces the planner and its assertions have to pass. Use `--idle` to supply a fixed number of neutral ticks, including in a game with a player. A warmup pass precedes the measurements.

`initial_load_ms` includes document validation, asset checks, WebAssembly script validation and procedural terrain. `unprepared_setup_ms` constructs a new simulation from an already parsed scene, rebuilding terrain and translating WebAssembly modules. `setup_ms` measures `Project::instantiate` with those immutable products available. `plan_and_drive_ms` measures the optional first solver pass. `simulation_ms` measures one full run with the same inputs and fresh gameplay state. `mean_tick_us` reports percentiles of those run averages. The CLI compares player position, score, channels, hit count and outcome after each run. A mismatch or script fault stops the test. Rendering, OS audio, editor state transfer and real-time pacing are outside this measurement.

Run `cargo run --release -p kestrel-physics3d --example islands` to time 256 cubes in 64 stacks with 0, 16 and 128 moving spheres. Timings isolate `World::step`. See [3D dynamics](../crates/physics3d/README.md#resting-islands) for wake rules.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo check --workspace --all-features --target wasm32-unknown-unknown --locked
cargo doc --workspace --all-features --no-deps --locked
node crates/audio/tests/web.mjs
node crates/input/tests/gamepads.cjs
```

For browser and archive tests, use Python 3.11+, Playwright, Chromium and Pillow. Run these from the workspace root after installing the WebAssembly target. No browser server is needed. The browser tests drive local files with software WebGL. They exercise the renderer and bridge but cannot certify performance on a physical phone.

```sh
python -m pip install playwright pillow
python -m playwright install chromium
python tools/package.py
python tools/check_package.py
python tools/check_game.py
python tools/check_studio.py --player dist/kestrel-player.exe
python tools/check_touch.py
python tools/check_stream.py
python tools/check_materials.py
python tools/check_walk.py
python tools/check_generation.py --seeds 12 --exercise
python tools/check_design.py
python tools/check_rust.py --studio dist/Kestrel-Studio.html
python tools/check_arena.py
python tools/check_web.py --exercise dist/beacon.html dist/starwake.html dist/mosslight.html dist/sunstep.html dist/ridgeline.html dist/relay.html dist/vault.html dist/yard.html dist/pinfall.html dist/bounce.html dist/orbit.html
```

On a Windows desktop with an OpenGL driver also run the native checks.

```powershell
.\tools\check_native.ps1 -Player dist/kestrel-player.exe -Frames 900
.\dist\kestrel-player.exe beacon --autoplay --bench 1200
```

`--bench` disables vsync and advances one simulation tick per frame, with a warmup before measurement. The test script uses hidden windows, so its timings describe an uncapped local test with potentially reduced presentation work. Use a visible player and the target display for gameplay measurements. The automated run checks scene progress and frame completion.

## Shipping

On a constrained machine, run `.\tools\quiet.ps1 python tools/check_package.py --portable-only` after packaging. It checks the distribution, creates and reopens an editable game, solves all four Expedition levels, replays the vault, launches a native export with vsync and verifies embedded browser assets. It skips recompiling the templates and running speed benchmarks.

`python tools/package.py --offline` uses the existing Cargo cache to rebuild the host binaries, browser player, example games, notices, ZIPs and SHA-256 file list. Omit `--offline` to fetch locked dependencies. Run `python tools/check_package.py` to extract the SDK into a fresh path and exercise its binaries, asset archive, desktop export and new Rust game builds. The SDK combines sources, compiled host tools, standalone games and Studio. The source archive omits build outputs.

For a single game, Studio exports a standalone browser file. From a terminal use `kestrel export SCENE OUT.html` or `kestrel desktop SCENE NEW_DIRECTORY`. The latter creates a host-specific copy of the player, a companion asset archive and notices. Keep these files together. Exports include the scene and its embedded data in readable form. Review asset permissions, dependency notices and your own licensing before publishing. No installer, signing identity, store submission or online service is configured.

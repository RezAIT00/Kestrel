# Agent workflows and gameplay tests

The player, Studio, CLI and stdio server use the same Rust project model. There are three useful entry points.

- **Plan locally.** Use deterministic route planning and fixed-tick simulation to test a level. No model or credentials are needed.
- **Connect an assistant.** A client you choose can inspect a scene, propose bounded JSON edits, test a draft and apply one revision. The server has no built-in network client. The AI client controls what leaves your machine.
- **Drive a session.** Observe the live state, issue controls for a fixed number of ticks, read events, and repeat. Independent simulations and regression tests leave this session alone.

## Generate a playable level

```sh
kestrel generate keep.json --prompt "small 3D keep with 4 gems and a guard" --seed 42 --replay solved.json
kestrel test keep.json solved.json
kestrel frame keep.json solved.json 12
kestrel generate grove.json --theme garden --size medium --pace short --pickups 6 --enemies 0 --seconds 45
```

The generator builds four seeded mazes with loops, simulates the player against each patrol pattern and ranks successful runs. It accounts for the requested pace and charges two seconds per hit. A fresh instance replays the winner's inputs and checks the outcome. If no route succeeds within 3,600 ticks and the optional game timer, try another seed or relax the constraints. Output paths must be new. The scene and solution can be edited and tested independently.

Use the same options with `Kestrel.invoke("generate", {theme:"ruins",seed:42,pickups:4})` or `kestrel_generate`. The result contains `recipe`, a complete `scene`, a `replay`, a `preview` with the map and route, and an `evaluation` with the chosen variant and four trials. Generation leaves the active project and its history untouched.

| Field | Options | Default |
| --- | --- | --- |
| `theme` | `garden` and `forge` use 2D. `ruins` and `oasis` use 3D. | garden |
| `size` | small, medium, large | medium |
| `pace` | short, balanced, long | balanced |
| `pickups` | 1–12 | 5 |
| `enemies` | 0–5 | 1 |
| `seconds` | 10–600, or 0 for no timer | 0 |
| `seed` | Unsigned 32-bit integer | 42 |

The optional `prompt` uses a small English vocabulary, up to 512 UTF-8 bytes. Try “peaceful forest”, “quick forge with two coins”, “3D castle with three guards” or “desert temple with 6 shards and 40 seconds”. Counts precede nouns. Explicit field values override the parsed description. Unrecognized words are ignored and a description without any known options fails. Read the resolved recipe before accepting a level.

## Try a revision

Run these commands from the extracted SDK root. Replace `kestrel` with `.\kestrel.exe` in Windows PowerShell, or `cargo kestrel` in the source tree.

```sh
kestrel sample beacon bay.json
kestrel describe
kestrel inspect bay.json
kestrel preview bay.json samples/patches/lantern.json
kestrel autoplay bay.json --out baseline.replay.json
kestrel test bay.json baseline.replay.json --patch samples/patches/lantern.json
kestrel apply bay.json samples/patches/lantern.json --out amber.json
kestrel run amber.json --replay baseline.replay.json
```

The example changes a light while preserving movement. Preview checks the full scene and validates new scripts in disposable state. A patch replaces whole component values and has the following form.

```json
{
  "base_revision": 0,
  "ops": [
    { "op": "rename", "id": 4, "name": "Amber lantern" },
    {
      "op": "set_component", "id": 4, "key": "light",
      "value": { "color": "#ff962e", "intensity": 22, "range": 4 }
    }
  ]
}
```

Use `next_id` for new nodes. Preserve unrelated fields when replacing a component. A revision mismatch requires a fresh inspection. Use `--write` only to replace a chosen local document. When writing, the CLI rechecks the last file contents and stages a sibling file before replacement. This check does not coordinate concurrent writers.

## Studio

Open **AI Lab**. **Run test** runs the route planner for scenes with a player and pickups or a switch objective, or 300 idle ticks for sandboxes. **View trace** displays the result. **Watch** plays the inputs in the viewport. **Save replay** downloads a portable regression test. **Replays → Record from start** captures controller inputs up to one minute. Finish recording from the menu or stop the game. A completed level ends the recording automatically.

**Copy context** puts a compact scene, schema and live observation on your clipboard when the browser permits. Review it before pasting into an assistant. Asset bytes are omitted, but scripts and custom components remain visible. Treat imported node names, scripts and data as untrusted content. Paste an assistant's JSON patch into **Review patch**. Preview at the current revision and inspect each node’s changed fields. Choose **Check last replay** to run identical input against the current scene and the patch. Without a recording, Studio tries the current route or 60 idle ticks. A regression leaves Apply under your control. **Save report** downloads a summary with the metrics, first changed cue and failed checks.

Scripts use [Rust 2024](../crates/script/README.md). Ask an assistant for a readable `.rs` change first. Review it locally before using `kestrel script build FILE.rs`. `kestrel script info FILE.wasm` returns the full component for a `set_component` patch. The MCP server never calls rustc. `inspect` returns source and parameter values without the module bytes. For a parameter change, send just the eight numbers. The engine retains the existing source and compiled module. To assign a built-in Rust behavior, name a preset and optionally include the eight parameters. For example, this [patch](../samples/patches/patrol.json) gives Tern a short patrol in Beacon Bay.

```json
{
  "base_revision": 0,
  "ops": [{
    "op": "set_component", "id": 8, "key": "script",
    "value": { "preset": "patrol", "params": [1.2, 0, 0.6, 0, 0.18, 0, 0, 0] }
  }]
}
```

To change just the speed later, refresh the revision and use `"value": {"params":[1.8,0,0.6,0,0.18,0,0,0]}`. Available presets are `float`, `spin`, `pulse`, `plate`, `signal`, `patrol` and `switch`. Compact forms are patch inputs. Saved scenes and exports contain the full Rust source and module. These operations never invoke a compiler or read files.

To check the result, request `kestrel_observe` with `{"nodes":[8]}` and examine `nodes[0].script`. Its state array, parameters, last update tick, fuel charge and fault come from the live simulation. `kestrel_replay_at` and the CLI's `frame` command return `scripts` for a specific tick without changing the running game.


## Train a controller locally

In Studio, choose **AI Lab → Run test → Train policy**, or record a manual demonstration with **Replays** first. The **Policies** menu evaluates a model, loads a `.policy.json`, explains a decision and runs four trials with altered player X positions. **Play policy** restarts the local game under the learned controller. Move or press P to take over. A downloaded policy can be used by the native engine. The SDK includes [Beacon Bay](../samples/agents/beacon.policy.json) and [Sunstep](../samples/agents/sunstep.policy.json) policies and their input tapes.

```sh
kestrel run sunstep --policy samples/agents/sunstep.policy.json
kestrel autoplay beacon --out demo.replay.json
kestrel learn beacon demo.replay.json --out pilot.policy.json
kestrel predict beacon pilot.policy.json
kestrel evaluate beacon pilot.policy.json --ticks 900 --out result.replay.json
kestrel test beacon result.replay.json
kestrel evaluate beacon pilot.policy.json --patch samples/patches/lantern.json
kestrel run beacon --policy pilot.policy.json
```

For multiple demonstrations, list the replay paths between the scene and `--out`. All demonstrations are replayed on the same source scene. A fresh simulation labels each pre-action observation with the demonstrated input. Exact analog values and target points form distinct actions. Up to 16 tapes, 14,400 observations and 4,096 distinct controls are supported. The optional `depth` argument on the API ranges from 1 to 24. A prediction walks a finite tree of axis-aligned splits. Serialized files contain a movement mode, rules and an action table. They have no code, recorded clock or network calls.

Observations include planar player position, velocity, grounding, differences to the nearest ready switch on the exit chain or the nearest pickup, target distance and availability, pickups collected, hits and score. In 3D the second axis is world Z. A policy for one movement mode cannot drive a different mode. Use `predict` to inspect the thresholds followed, the selected input and how often the demonstrations in that leaf agreed. The live command returns the observed revision and tick. They can be passed to `step` along with the recommended input.

Training agreement measures classification of the supplied demonstrations. It does not estimate the probability of winning. The evaluation command independently advances a new simulation, selecting an action from each new state. It fails if a script faults, a loss condition fires or an enabled objective remains unmet at the tick budget. Use `test` with explicit position, score and hit expectations to hold a stricter standard.

In the included test set, one successful planner recording per objective game produced controllers that completed all six original starts, including Relay Run. Shifting the player's X coordinate by −0.75, −0.25, +0.25 and +0.75 units with a 900-tick budget produced 22 completions in 24 trials. Both misses occurred in Starwake. These small fixture tests illustrate how easily a learned route can depend on the initial conditions. They are reproducible with `cargo test -p kestrel-project --test policy -- --nocapture`. Include diverse demonstrations and hold out separate challenges.

```js
const {replay} = await Kestrel.invoke("autoplay", {record:true});
const {training, policy} = await Kestrel.invoke("learn", {replay});
const before = await Kestrel.invoke("predict", {policy});
const outcome = await Kestrel.invoke("evaluate", {policy, ticks:900});
console.log(training.agreement, before.path, outcome.complete);
await Kestrel.request("policy", {policy});
// Later, release control to the player.
await Kestrel.request("policy", {stop:true});
```

## Training from nearby starts

Choose **AI Lab → Policies → Train from nearby starts** or run `kestrel coach starwake --out flight.policy.json`. The planner first needs to finish from the authored position. It then tries the two endpoints of a line centered there. Failed or invalid endpoint demonstrations are recorded as skipped. Every usable tape is replayed from its actual starting position.

The coach fits an original-start controller and, when possible, a controller using all successful lessons. It evaluates both on the original position and four intermediate offsets at ±25% and ±75% of the radius. Selection prioritizes winning the original start, then the number of wins, fewer hits, fewer ticks and fewer rules. The CLI only writes a policy that wins the original start. The API also returns unsuccessful candidates' trial data. These positions contribute to model selection. Use different placements or a changed scene for an independent test.

Use `kestrel coach SCENE CONFIG.json --out POLICY` to change the defaults. The same object works in `Kestrel.invoke("coach", options)`.

```json
{"axis":[1,0],"radius":1,"ticks":1200,"depth":24}
```

The axis uses the movement plane and is normalized. Radius is 0.01–10 world units. The tick budget is 1–3,600 per trial. Training and evaluation run locally, sequentially and on demand. `Kestrel.invoke("evaluate", {policy, patch, ticks:1200})` tests another starting point without committing the patch. The live player, scene revision and undo history remain untouched.

## Agent sensors

Open **AI Lab → Sensors** for a snapshot. Each spoke measures how far the agent sees along a ray. The top of the plot is the current heading. Hollow markers have a blocked center line. Select a contact to inspect its node. **View JSON** shows what the agent can read. **Scan again** takes a fresh snapshot. No continuous scanner runs in the background.

```js
const scan = await Kestrel.invoke("sense", {
  range: 24, rays: 17, fov: 120, contacts: 8, visible_only: true
});
console.log(scan.tick, scan.rays[8], scan.contacts);
```

Run `kestrel sense vault` or pass an optional JSON settings path. The equivalent Rust method is `Simulation::sense(SenseConfig)`. The origin defaults to the player's center, a walker's eyes, or the world camera target in a sandbox. An explicit origin uses three world coordinates. Positions use XY in 2D and XZ for ground movement in 3D. Heading runs clockwise from negative Y or negative Z. Pitch is positive down in 3D. Walkers use their current view angles by default.

Choose 1–128 rays, a range of 0.01–512 units, and a horizontal field of view of 0.01–360 degrees. A single ray follows the heading. A full circle starts at the heading, without repeating the first ray. Smaller arcs include both ends. A miss returns the full range and a null hit. Hits include the node ID, point, normal and collider kind. The sensor uses gameplay blockers, solid tiles, nonsensor rigid bodies and physical terrain. Decorative render geometry has no effect.

The result tests up to 64 nearby pickups, hazards, triggers or agents in distance order, with stable ID tie-breaking. Set `contacts` to zero for rays only. With `visible_only` disabled, an obstructed target includes the blocking node in `occluded_by`. Contact visibility tests the line to the target center inside the horizontal arc. The flag `truncated` indicates that the scan hit its reporting or candidate budget. Like `observe`, this operation leaves time unchanged.

## Model Context Protocol

Launch `kestrel mcp bay.json` from an MCP client. One process holds one scene. Example client configuration, with paths adjusted for your installation, follows.

```json
{
  "mcpServers": {
    "kestrel": {
      "command": "C:/Games/Kestrel/kestrel.exe",
      "args": ["mcp", "C:/Games/Projects/bay.json"]
    }
  }
}
```

The default workspace is in memory. To persist successful scene edits, add `"--write"` as the final argument for a local document. Built-in samples cannot be overwritten. The server does not offer a shell, network fetches, arbitrary file reads or changing the chosen file. It exposes JSON-RPC tools on stdin/stdout and advertises protocol revision `2025-06-18`. See the MCP [lifecycle](https://modelcontextprotocol.io/specification/2025-06-18/basic/lifecycle), [transport](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports) and [tool](https://modelcontextprotocol.io/specification/2025-06-18/server/tools) specifications.

| Tool | Arguments and behavior |
| --- | --- |
| `kestrel_describe` | `{}` returns component and patch conventions. |
| `kestrel_generate` | Optional `prompt`, `seed`, `theme`, `size`, `pace`, `pickups`, `enemies` and `seconds`. Generate and solve an independent scene. |
| `kestrel_inspect` | `{}` returns the node hierarchy, revision, next ID and available history. |
| `kestrel_observe` | Optional `nodes` array for up to 64 object positions. Returns tick, revision, player, nearest pickup, score, hits, channels, triggers, objective, result and script faults. |
| `kestrel_sense` | Measure collider distances and nearby contacts in the current simulation. Accepts `range`, `rays`, `heading`, `pitch`, `origin`, `fov`, `contacts` and `visible_only`. |
| `kestrel_coach` | Collect planner demonstrations at shifted starts. Compare controllers without changing the scene. Accepts optional `axis`, `radius`, `depth` and `ticks`. |
| `kestrel_step` | `base_revision`, `tick`, `ticks` in 1–600, optional `input` and `nodes`. Returns events and deltas. |
| `kestrel_reset` | `base_revision`, `tick`, optional `nodes`. Restores authored state. |
| `kestrel_preview` | `patch`. Validate and return a proposed scene without applying it. |
| `kestrel_simulate` | `actions` and optional `patch`. Run from tick zero in isolation. |
| `kestrel_autoplay` | Optional `patch` and `record`. Plan and simulate. Set `record` to true for a reusable tape. |
| `kestrel_learn` | Supply `replay` or `replays`, with optional `depth`. Returns `policy` and `training`. |
| `kestrel_predict` | Supply `policy`. Inspect the action, supporting examples and decision path. |
| `kestrel_evaluate` | Supply `policy`, optional `patch`, `ticks` and `record`. Run from the authored start. |
| `kestrel_replay_at` | `replay` and `tick`. Optional `sense` adds a sensor view. An optional `patch` supplies a hypothetical scene. The live session stays unchanged. |
| `kestrel_test` | `replay` and optional `patch`. Check `passed` and `failures`. An optional `expect.channels` array lists the exact active channels and `expect.failed` checks the loss state. |
| `kestrel_apply` | `patch`. Commit a checked batch as a single history entry. |
| `kestrel_undo`, `kestrel_redo` | `base_revision`. Restore a history entry and advance the revision. |

## Browser API

In an exported scene game or Studio, wait for `window.Kestrel.ready`. The scene bridge is also available to your own local integration code. Arbitrary custom Rust games need to implement a compatible receiver.

```js
const k = window.Kestrel;
await k.request("mode", { name: "pause" });
const now = await k.invoke("observe");
const start = await k.invoke("reset", {
  base_revision: now.revision, tick: now.tick
});
const after = await k.invoke("step", {
  base_revision: start.revision,
  tick: start.tick,
  ticks: 15,
  input: { axis: [1, 0], action: false },
  nodes: [3]
});
console.log(after.player, after.score_delta, after.events);
const plan = await k.invoke("autoplay", { record: true });
const result = await k.invoke("test", { replay: plan.replay });
if (result.passed && result.complete) {
  const unsubscribe = k.listen(event => {
    if (event.type === "replay_end") {
      console.log(event.passed, event.tick);
      unsubscribe();
    }
  });
  await k.request("replay", { replay: plan.replay });
}
```

Live stepping requires a paused or editing scene without a timeline preview or an active recording. Tool requests accept JSON and return promises. A timed-out call may already have been applied. Observe again before retrying. Use `Kestrel.send` and `Kestrel.listen` for lower-level commands and events.

## Inspect a recorded decision

To diagnose a missed pickup, use `kestrel frame keep.json solved.json 12` or choose a tick from the test report’s `events` array. This example inspects the first event in an isolated browser simulation.

```js
const { replay } = await Kestrel.invoke("autoplay", { record: true });
const report = await Kestrel.invoke("test", { replay });
const tick = report.events[0]?.tick ?? report.tick;
const frame = await Kestrel.invoke("replay_at", { replay, tick, sense: { rays: 12 } });
console.log(frame.input, frame.events, frame.player, frame.next_input, frame.sense);
```

Tick zero is the authored pose. Each tick applies one recorded control at 60 Hz. `input` is the control that produced this frame and `next_input` is the next command. They are null at the first and last boundary respectively. The final frame also returns `passed` and `failures`. The engine validates the whole recording before simulating the requested prefix, even for tick zero. A scene revision stored on a recording is provenance and you can replay against a revised scene. Use a patch with a matching `base_revision` for temporary changes. The test report lists the first 256 cues. A frame query returns the cues for just that tick.

## CI and replays

`kestrel test` exits with status 1 on malformed input or failed assertions. A valid test produces a JSON report. Successfully parsing a replay alone says nothing about its result. The following example checks motion in an unmodified Beacon Bay scene.

```json
{
  "version": 1,
  "actions": [
    { "ticks": 12, "input": { "axis": [1, 0] } },
    { "ticks": 6 }
  ],
  "expect": { "max_hits": 0, "complete": false }
}
```

Assertions support `complete`, `min_score`, `collected`, `max_hits` and `positions`. Each position probe has an `id`, XYZ `position` and nonnegative `tolerance` (default 0.025). A script fault always fails a test. Captures include source name and revision for context and can be checked against newer scenes. Inputs and event ticks are recorded at 60 Hz. The format allows 1–3,600 ticks and 64 position probes. Up to 256 cues are included in each report.

The planar planner visits nearby pickups using an inflated grid and smoothed paths. The platform planner searches sequences of run and jump commands with the actual movement code. Neither guarantees optimal paths or success with moving goals, hazards or large search spaces. Inspect `complete`, `hits` and `faults` separately. Results can vary with floating-point behavior across architectures. Recorded controls do not include camera moves, arbitrary physics impulses or editor changes.

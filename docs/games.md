# Multi-level games

Studio, the CLI and the player use the same level format. A game adds a title, a list of unique level keys and a play order. Each level can be 2D, 3D, first person, third person or a physics sandbox. Moving between levels creates a fresh simulation. Best scores and completion times stay with the game.

The SDK includes **Expedition**. Recover the flight signals in Starwake, power a station in Relay Run, climb the stairs in Flux Vault, then reach Beacon Bay. Open `games/Expedition.html` directly or drag `games/Expedition.game.json` onto `kestrel-player.exe`. The [source folder](../samples/Expedition/game.json) contains separate scenes, materials and scripts.

## Author a game in Studio

1. Start with any scene and open **Levels** in the toolbar. On small screens, use the scene menu and **Organize levels**.
2. Enter a game title and a short key for the current level. Use **Add sample**, **From file** or **Duplicate level**. Move a row up or down to choose the play order. Remove takes a level out of this list. Changes stay in the dialog until **Apply** or **Open**.
3. **Open** a row to edit it. Committed edits to the previous level stay in memory. Compile or discard any script drafts first. Switching levels starts a new undo history.
4. **Play** previews the active scene. **Save** downloads all the levels together as `.game.json`. **Export** makes a standalone HTML game that starts at the first level. To share just one level, use **Download this level** in the scene menu.

Studio opens a bundled game with **Open scene or game** or drag and drop. A browser cannot resolve asset paths relative to a local source folder. Bundle the folder with the CLI or open a Studio containing that folder with `kestrel studio MyGame --out Editor.html`. The editor's last-draft backup is best effort and limited to two million characters.

## Author a game in a folder

Use `.\kestrel.exe` in an extracted Windows SDK. Run `cargo kestrel` from a source checkout. The prebuilt SDK can perform all the commands below with Cargo unavailable.

```sh
kestrel new MyGame game starwake relay vault beacon
kestrel dev MyGame --check
kestrel dev MyGame --level vault
kestrel run MyGame --watch
kestrel run MyGame --autoplay
kestrel studio MyGame --out Editor.html
kestrel bundle MyGame MyGame.game.json
kestrel export MyGame MyGame.html
kestrel desktop MyGame MyDesktopGame
```

Pass one to 32 sample names or local scene files to `new DIR game`. With no inputs, the first level is Beacon Bay. Passing a single existing bundle instead extracts that game into a new folder. Use an empty destination name that does not already exist. For example, `kestrel new NewRevision game MyGame.game.json` extracts a downloaded Studio revision without replacing your work.

`dev` watches the manifest, level documents and linked source files. With `kestrel dev MyGame --rust`, changes to trusted `.rs` files in `MyGame/scripts` compile to sibling `.wasm` modules. A script-only change carries over the running state. Structural edits restart that level. A change elsewhere in the game keeps the current level by key, including after a reorder. Invalid edits leave the last playable version active. Reinstating the current key or fixing the source lets the watcher resume. Best records survive a reload for matching, unchanged levels with the same game title.

When the native editor opens a game with `--edit`, Ctrl+S writes the active scene to a new standalone JSON file and detaches it from the game. Ctrl+Shift+S makes a numbered copy. To choose a destination use `--save-as NEW.json`. The native editor never overwrites a multi-level document with a single scene.

## Source format

The root `game.json` lists level sources in order. All paths, including those inside materials, start at the game folder. Use relative paths with forward slashes. The reader resolves paths within the selected folder, checks file types and validates every level before play.

```json
{
  "version": 1,
  "title": "Two shores",
  "levels": [
    {"key": "launch", "source": "levels/01-launch.kestrel.json"},
    {"key": "port", "source": "levels/02-port.kestrel.json"}
  ]
}
```

Keys are 1–48 ASCII letters, digits, underscores or hyphens. They must be unique even when case is ignored. Select a level by its exact key. Titles use 1–120 UTF-8 bytes of printable text. A folder can reference at most 4,096 files including the manifest and level documents. The cumulative read budget is 48 MiB, with each reference counted separately. The compiled game including embedded assets must fit in 15 MiB.

Inside a node's `components` object, replace inline data with a file reference. The following rows are independent examples.

| Component | Value |
| --- | --- |
| Rust script | `"script": {"file":"scripts/boat.rs"}` with `scripts/boat.wasm` beside it |
| Model | `"asset": {"file":"assets/boat.glb"}` |
| Sprite texture | `"asset": {"file":"assets/pilot.png"}` |
| WAV clip | `"audio": {"clip":"wav","file":"audio/bell.wav","trigger":"pickup","volume":0.6}` |
| Material | `"material": {"file":"materials/deck.material.json"}` |
| Texture inside a material's maps | `"albedo": {"file":"textures/deck.jpg"}` |

Use `kestrel script build MyGame/scripts` after editing trusted Rust source. The source must match the module. Use `kestrel script project MyGame/scripts` for Rust editor support. See the [Rust scripting guide](../crates/script/README.md).

Model imports support self-contained OBJ, glTF and GLB. The texture formats are PNG and JPEG. Use version 1 [material files](materials.md) for named surface styles. Several levels may point to the same file. Each reference is embedded when bundling, so the exported HTML and desktop pack need no source directory.

## Play, resume and verify

- Finish a level, then press Enter, gamepad Start or tap the victory panel. The last level restarts the game. In a sandbox use Enter or the top-left button. R retries the current level. Shift+R returns to the first level and keeps the best runs.
- Each best run prefers a higher score and breaks ties with fewer simulation ticks. The total is the sum of the best scores. A checkpoint restores the active level at its authored start. It does not capture a physics snapshot or script memory.
- An exported browser game stores progress locally when storage is available. Private tabs and some file viewers may restrict storage. A matching title and ordered set of keys identify the save. A local checkpoint is editable and intended for single-player progress.
- To save on desktop use `kestrel run MyGame --profile Progress.json`. A new file starts a fresh profile. An existing file must be a compatible checkpoint. The player checks for outside changes before replacing the file. Use manual play for this option. Editor, watcher, automated inputs and an explicit `--level` cannot be combined with a profile.
- P toggles route planning on this level. Running with `--autoplay` crosses level boundaries automatically while a solution is available. Movement takes over from the planner.

```sh
kestrel verify MyGame --out recordings
kestrel level MyGame vault --out vault.json
kestrel test vault.json recordings/03-vault.replay.json
```

`verify` tries each objective with the route planner and replays the exact controls in a fresh simulation. Survival scenes use neutral input. A sandbox gets 60 neutral ticks. The maximum per objective is 3,600 ticks. The report includes the outcome of every level, including failures. An unreachable goal, script fault, unmet expectation or solver failure exits with status 1. A planner failure is a reason to investigate. A human may still be able to finish the level.

Scene-specific CLI operations on a game use its first level. Extract a different level with `level` before using its agent tools. A game cannot be a `--write` target for a single-scene MCP session.

## Browser controls

The player API is asynchronous. Calls are processed at frame boundaries. A request that fails validation rejects its promise without switching scenes.

```js
const progress = await Kestrel.invoke("campaign");
const checkpoint = await Kestrel.invoke("checkpoint");
const unsubscribe = Kestrel.listen(event => {
  if (event.type === "level_complete") console.log(event.campaign);
});
await Kestrel.request("restore_checkpoint", {checkpoint});
await Kestrel.request("autoplay", {all: true});
// Manual progression after a win uses await Kestrel.request("next_level").
unsubscribe();
```

Use `restart_game` to go back to the first level. The `level`, `level_complete` and `progress` events expose current status. The CLI's bundled form is `{"game":1,"title":"…","levels":[{"key":"…","scene":{…}}]}`. You can load this object into an existing player with `Kestrel.request("load_game", {game, key:"port"})`. A programmatic game can persist the checkpoint from `progress` using its own storage.

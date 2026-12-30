# kestrel-scene

Use `Scene::from_json(&str) -> Result<Scene, SceneError>` and
`scene.to_json() -> Result<String, SceneError>` for version 1 editor documents.

```json
{"version":1,"name":"Demo","nodes":[{"id":1,"name":"A","parent":null,"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1],"visible":true,"components":{"mesh":{"shape":"cube"}}}]}
```

`NodeId` is `u32`. `scene.node(id) -> Option<&Node>`, `scene.nodes()` in ID order,
`scene.children(id)`, `scene.roots()` and `scene.with_component("mesh")` expose
read-only nodes with the public fields shown above. Translation and scale use
`glam::Vec3`, rotation uses `glam::Quat` (xyzw), parent is `Option<NodeId>` and
components are a `BTreeMap<String, serde_json::Value>`.
`scene.world_transform(id) -> Option<glam::Mat4>` and
`scene.is_visible(id) -> bool` include all ancestors. Use `scene.descendants(id)`
for depth-first traversal, `scene.find_by_name(name)` for exact matches, and
`scene.visible_nodes()` for effective visibility.

Fields default to version 1, an untitled empty scene, root-level unnamed nodes,
identity transforms, visible and empty components. Import accepts any node order
and assigns missing IDs above the greatest explicit ID. Automatic IDs start at 1,
never wrap and stay consumed after deletion or undo. Explicit IDs may include 0.
Finite, nonzero quaternions are normalized. Duplicate IDs, cycles, missing
parents, invalid transforms and non-finite world matrices fail validation.

## Patch protocol

Read `scene.revision() -> u64`, then call
`scene.apply_patch_json(&str) -> Result<u64, SceneError>` with that base revision.
The result is the committed revision. Typed callers can deserialize `Patch`,
inspect `scene.preview_patch(&patch)?` without changing the scene and commit
with `scene.apply_patch(&patch)?`.

```json
{
  "base_revision": 0,
  "ops": [
    {"op":"rename_scene","name":"Example"},
    {"op":"add","node":{"id":2,"name":"Child","parent":1}},
    {"op":"rename","id":1,"name":"Group"},
    {"op":"set_transform","id":2,"translation":[1,2,3]},
    {"op":"set_visible","id":2,"visible":false},
    {"op":"set_component","id":2,"key":"tag","value":{"active":true}},
    {"op":"remove_component","id":2,"key":"tag"},
    {"op":"reparent","id":2,"parent":null},
    {"op":"remove","id":1}
  ]
}
```

Operations execute in order. `add` requires an unused ID and any parent must
already exist. `reparent` keeps the local transform and requires an explicit
parent ID or null. `remove` deletes the subtree. `set_transform` accepts any
nonempty subset of translation, rotation and scale. `set_component` replaces
the entire value, including JSON null. Removing a missing component fails.

Stale revisions and invalid batches leave the scene, ID allocation and history
unchanged. A batch that changes state advances the revision once and clears
redo. `scene.undo()` and `scene.redo()` return `Result<u64, SceneError>` and
advance the revision. Editor documents start at revision 0. Use
`scene.to_snapshot_json()` with `Scene::from_json` to retain the revision
and ID allocator across tool invocations. Snapshots omit undo history.

## Rust transactions and prefabs

```rust
use kestrel_scene::{Edit, Scene, SceneError};

let mut scene = Scene::new("Forest");
let tree = scene.spawn("Tree", None)?;
let leaf = scene.spawn("Leaf", Some(tree))?;
let prefab = scene.prefab(tree)?;
let copy = scene.transaction(scene.revision(), |tx| {
    let instance = tx.instantiate(&prefab, None)?;
    tx.edit(&Edit::SetVisible { id: instance.ids[&leaf], visible: false })?;
    Ok(instance.root)
})?;
assert!(scene.is_visible(leaf));
assert!(!scene.children(copy).next().unwrap().visible);
scene.undo()?;
assert!(scene.node(copy).is_none());
# Ok::<(), SceneError>(())
```

`Prefab::from_json` accepts a single-root scene. Capturing a subtree detaches
the root and retains local transforms. `scene.instantiate(&prefab, parent)`
returns the new root and source-to-instance ID map. Only hierarchy links are
remapped. Applications can use `instance.ids` to update references inside
their own components.

Each commit copies the node index and rebuilds world matrices. Node data and
child lists stay shared until changed. Batch related edits with `transaction` and propagate
errors with `?`. History defaults to 64 steps per direction. Set
`scene.set_history_limit(0)` to clear and disable history.

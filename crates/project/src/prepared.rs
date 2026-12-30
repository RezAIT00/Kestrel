//! Immutable, validated build products. These are deliberately separate from
//! the public live world. A caller editing a height field, VM state or an
//! Arc-backed asset in one simulation cannot poison the next instantiation.
use crate::{
    Asset, Error, Landscape, NodeId, Result, Scene, Script, TerrainLayer, logic::Logic, read,
    require,
};
use kestrel_script::Program;
use std::{collections::BTreeMap, sync::Arc};

// Include the exact editable source in the key. Sharing a binary alone
// would let stale source slip through validation after a parameter edit.
fn script_key(n: &crate::Node) -> Option<(&str, &str)> {
    let value = n.components.get("script")?;
    Some((value.get("wasm")?.as_str()?, value.get("source")?.as_str()?))
}

#[derive(Default)]
pub(crate) struct Prepared {
    pub terrain: Option<TerrainLayer>,
    pub scripts: BTreeMap<NodeId, (Program, [f32; 8])>,
    pub assets: BTreeMap<NodeId, Arc<Asset>>,
    pub materials: BTreeMap<NodeId, Arc<crate::Surface>>,
    maps: crate::material::MapBank,
}
impl Prepared {
    pub fn compile(scene: &Scene, previous: Option<(&Scene, &Self)>) -> Result<Self> {
        require(scene.len() <= 32_768, "project exceeds 32768 nodes")?;
        require(
            scene.with_component("script").take(129).count() <= 128,
            "project exceeds 128 scripts",
        )?;
        let mut ready = Self::default();
        let cached = |id, key: &str| {
            previous.and_then(|(old, plan)| {
                let before = old.node(id)?.components.get(key)?;
                let after = scene.node(id)?.components.get(key)?;
                (before == after).then_some(plan)
            })
        };
        // Reuse translated code across prefab instances and parameter edits.
        // The index borrows the documents and is discarded after preparation.
        // Mutable Wasm stores and state slots stay private to each node.
        let mut modules = BTreeMap::new();
        if let Some((old, plan)) = previous {
            for n in old.with_component("script") {
                if let (Some(key), Some((code, _))) = (script_key(n), plan.scripts.get(&n.id)) {
                    modules.entry(key).or_insert_with(|| code.clone());
                }
            }
        }
        for n in scene.with_component("script") {
            let program = match cached(n.id, "script").and_then(|p| p.scripts.get(&n.id)) {
                Some(code) => code.clone(),
                None => {
                    let script = read::<Script>(n, "script")?.unwrap();
                    let key = script_key(n);
                    let known = key.and_then(|k| modules.get(&k));
                    let script = Logic::load(&script, known)
                        .map_err(|e| Error(format!("node {} ({}): {e}", n.id, n.name)))?;
                    if let Some(key) = key {
                        modules.entry(key).or_insert_with(|| script.0.clone());
                    }
                    script
                }
            };
            ready.scripts.insert(n.id, program);
        }
        for n in scene.with_component("asset") {
            let asset = match cached(n.id, "asset").and_then(|p| p.assets.get(&n.id)) {
                Some(asset) => Arc::clone(asset),
                None => Arc::new(read::<Asset>(n, "asset")?.unwrap()),
            };
            ready.assets.insert(n.id, asset);
        }
        for n in scene.with_component("material") {
            let style = match cached(n.id, "material").and_then(|p| p.materials.get(&n.id)) {
                Some(surface) => surface.style.clone(),
                None => read::<crate::MaterialStyle>(n, "material")?.unwrap(),
            };
            let surface = ready
                .maps
                .material(style, previous.map(|(_, p)| &p.maps))
                .map_err(|e| Error(format!("node {} material: {e}", n.id)))?;
            ready.materials.insert(n.id, surface);
        }
        let mut landscapes = scene.with_component("terrain");
        if let Some(n) = landscapes.next() {
            require(
                landscapes.next().is_none(),
                "a 3D scene supports one editable terrain",
            )?;
            ready.terrain = Some(
                match cached(n.id, "terrain").and_then(|p| p.terrain.as_ref()) {
                    Some(old) => TerrainLayer {
                        translation: n.translation,
                        visible: n.visible,
                        ..old.clone()
                    },
                    None => TerrainLayer::new(n, read::<Landscape>(n, "terrain")?.unwrap())
                        .map_err(|e| Error(format!("node {} ({}): {e}", n.id, n.name)))?,
                },
            );
        }
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Controls, Simulation};
    use serde_json::json;

    #[test]
    fn shared_rust_code_keeps_per_node_memory_and_validates_revisions() {
        let mut first =
            Script::from_module(include_bytes!("../../script/tests/fixtures/count.wasm")).unwrap();
        first.params[1] = 1.;
        let mut second = first.clone();
        second.params[1] = 3.;
        let mut document = json!({"version":1, "name":"Instances","nodes":[
            {"id":1,"components":{"script":first}},
            {"id":2,"components":{"script":second}}
        ]});
        let scene = Scene::from_json(&document.to_string()).unwrap();
        let ready = Prepared::compile(&scene, None).unwrap();
        let source = |id| ready.scripts[&id].0.source().unwrap();
        // The source slice is borrowed from the translated module.
        assert!(std::ptr::eq(source(1), source(2)));
        let mut sim = Simulation::instantiate(&scene, &ready).unwrap();
        for _ in 0..3 {
            sim.step(Controls::default()).unwrap();
        }
        assert_eq!(sim.script_state(1, 0), Some(3.));
        assert_eq!(sim.script_state(2, 0), Some(9.));
        let root = &mut document["nodes"][0]["components"]["script"];
        root["params"][1] = json!(4);
        let next = Scene::from_json(&document.to_string()).unwrap();
        let newer = Prepared::compile(&next, Some((&scene, &ready))).unwrap();
        assert!(std::ptr::eq(
            source(1),
            newer.scripts[&1].0.source().unwrap()
        ));
        assert_eq!(newer.scripts[&1].1[1], 4.);
        document["nodes"][0]["components"]["script"]["source"] = json!("// stale");
        let bad = Scene::from_json(&document.to_string()).unwrap();
        assert!(Prepared::compile(&bad, Some((&scene, &ready))).is_err());
    }
}

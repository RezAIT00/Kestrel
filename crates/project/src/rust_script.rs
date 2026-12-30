//! Prebuilt Rust behaviors for offline scenes and editor components.
use crate::{Edit, Error, NodeId, Patch, Result, Scene, Script, require};
use kestrel_script::Program;
use serde::Deserialize;
use serde_json::Value;
use std::{borrow::Cow, collections::BTreeMap};

fn compact(value: &Value) -> bool {
    value.get("preset").is_some()
        || value
            .as_object()
            .is_some_and(|o| o.len() == 1 && o.contains_key("params"))
}

/// Translate compact patch data to the full portable component before both
/// preview and commit. No files, compilers or external module registry are used.
/// The default editor path (full components) needs no extra document clone.
pub(crate) fn resolve_patch<'p>(scene: &Scene, patch: &'p Patch) -> Result<Cow<'p, Patch>> {
    require(patch.ops.len() <= 1024, "at most 1024 edits per patch")?;
    if patch.base_revision != scene.revision()
        || !patch.ops.iter().any(|op| match op {
            Edit::SetComponent { key, value, .. } => key == "script" && compact(value),
            Edit::Add { node } => node.components.get("script").is_some_and(compact),
            _ => false,
        })
    {
        return Ok(Cow::Borrowed(patch));
    }
    let mut expanded = patch.clone();
    // Borrow earlier operation outputs. Parameter edits see the version at
    // this point in the patch, including a just-added or replaced behavior.
    let mut recent: BTreeMap<NodeId, Option<&Value>> = BTreeMap::new();
    let mut budget = 15usize * 1024 * 1024;
    for op in &mut expanded.ops {
        let (id, value) = match op {
            Edit::SetComponent { id, key, value } if key == "script" => (*id, value),
            Edit::Add { node } => match node.components.get_mut("script") {
                Some(value) => (node.id, value),
                None => {
                    recent.insert(node.id, None);
                    continue;
                }
            },
            Edit::RemoveComponent { id, key } if key == "script" => {
                recent.insert(*id, None);
                continue;
            }
            Edit::Remove { id } => {
                recent.insert(*id, None);
                continue;
            }
            _ => continue,
        };
        if compact(value) {
            let mut script = if let Some(preset) = value.get("preset") {
                require(
                    value
                        .as_object()
                        .unwrap()
                        .keys()
                        .all(|k| matches!(k.as_str(), "preset" | "params")),
                    "a Rust preset edit accepts only preset and params",
                )?;
                Script::preset(
                    preset
                        .as_str()
                        .ok_or_else(|| Error("expected a Rust preset name".into()))?,
                )?
            } else {
                let previous = recent
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| scene.node(id).and_then(|n| n.components.get("script")))
                    .ok_or_else(|| {
                        Error(format!(
                            "node {id} needs a Rust module or preset before tuning parameters"
                        ))
                    })?;
                Script::deserialize(previous)?
            };
            if let Some(params) = value.get("params") {
                script.params = <[f32; 8]>::deserialize(params)?;
                require(
                    script.params.iter().all(|p| p.is_finite()),
                    "Rust parameters must be finite",
                )?;
            }
            budget = budget
                .checked_sub(script.source.len() + script.wasm.len())
                .ok_or_else(|| Error("expanded Rust edits exceed 15 MiB".into()))?;
            *value = serde_json::to_value(script)?;
        }
        recent.insert(id, Some(value));
    }
    Ok(Cow::Owned(expanded))
}

impl Script {
    pub const PRESETS: [&'static str; 7] = [
        "float", "spin", "pulse", "plate", "signal", "patrol", "switch",
    ];
    /// Import a compiled Rust script. Its source is stored in a custom section
    /// for editing, while the portable executable remains the source of truth.
    pub fn from_module(bytes: &[u8]) -> Result<Self> {
        let program = Program::load(bytes).map_err(Error)?;
        program.instantiate().map_err(Error)?;
        Ok(Self {
            source: program.source().map_err(Error)?.to_owned(),
            wasm: kestrel_script::encode(bytes),
            params: [0.; 8],
        })
    }
    /// Presets work offline without the compiler. Each was built by rustc
    /// from the matching .rs file in crates/script/presets.
    pub fn preset(name: &str) -> Result<Self> {
        macro_rules! module {
            ($key:literal) => {{
                const BYTES: &[u8] =
                    include_bytes!(concat!("../../script/presets/", $key, ".wasm"));
                const SOURCE: &str = include_str!(concat!("../../script/presets/", $key, ".rs"));
                (SOURCE, BYTES)
            }};
        }
        let (source, bytes) = match name {
            "float" => module!("float"),
            "spin" => module!("spin"),
            "signal" => module!("signal"),
            "patrol" => module!("patrol"),
            "plate" => module!("plate"),
            "switch" => module!("switch"),
            "pulse" => module!("pulse"),
            _ => return Err(Error(format!("Unknown Rust script preset {name}"))),
        };
        let params = match name {
            "signal" => [1., 0., 0., 0., 0., 0., 0., 0.],
            "patrol" => [2., 0., 0.57, 0., 0., 0., 0., 0.],
            "switch" => [1., 2., 0., 0., 0., 0., 0., 0.],
            _ => [0.; 8],
        };
        Ok(Self {
            source: kestrel_script::normalize(source),
            wasm: kestrel_script::encode(bytes),
            params,
        })
    }
}

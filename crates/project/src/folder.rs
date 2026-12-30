//! Source folders resolve paths on the host before a game is exported.
//! Runtime documents never resolve links or perform I/O on behalf of a scene.
use crate::{
    GameFile, MAX_LEVELS,
    files::{self, FileResult},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

const MIB: usize = 1024 * 1024;
const MAX_FILES: usize = 4096;
pub const MANIFEST: &str = "game.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    title: String,
    levels: Vec<Source>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    key: String,
    source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}
impl Stamp {
    fn of(path: &Path) -> std::io::Result<Self> {
        let stat = path.metadata()?;
        Ok(Self {
            length: stat.len(),
            modified: stat.modified().ok(),
        })
    }
}

/// Source file stamps, independent of compiled scenes and gameplay state.
#[derive(Clone, Default, Debug)]
pub struct Dependencies(BTreeMap<PathBuf, Stamp>);
impl Dependencies {
    pub fn changed(&self) -> bool {
        self.0
            .iter()
            .any(|(path, stamp)| Stamp::of(path).as_ref().ok() != Some(stamp))
    }
    pub fn paths(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.0.keys().map(PathBuf::as_path)
    }
}

/// Resolved and validated game, plus the files to watch for edits.
pub struct GameFolder {
    pub game: GameFile,
    pub dependencies: Dependencies,
}

fn format_of(path: &str) -> FileResult<String> {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("missing file extension")?
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "obj" | "glb" | "gltf" | "png" | "jpg" | "jpeg" | "wav" | "rs" | "json"
    ) {
        return Err(format!("unsupported file type in {path}").into());
    }
    Ok(ext)
}

struct Reader {
    root: PathBuf,
    deps: Dependencies,
    budget: usize,
    count: usize,
}

impl Reader {
    fn read(&mut self, name: &str, limit: usize) -> FileResult<Vec<u8>> {
        let relative = Path::new(name);
        if name.is_empty()
            || name.contains(['\\', ':', '\0'])
            || name
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(
                format!("use a path inside the game folder with forward slashes: {name}").into(),
            );
        }
        let target = self.root.join(relative);
        let resolved = target
            .canonicalize()
            .map_err(|e| format!("cannot open {name}: {e}"))?;
        if !resolved.starts_with(&self.root) || !resolved.is_file() {
            return Err(format!("expected a local game file: {name}").into());
        }
        self.count += 1;
        if self.count > MAX_FILES {
            return Err("a game can link up to 4096 source files".into());
        }
        let stamp = Stamp::of(&resolved)?;
        let limit = limit.min(self.budget);
        if stamp.length > limit as u64 {
            return Err(format!("{name} exceeds the source budget").into());
        }
        let mut data = Vec::with_capacity(stamp.length as usize);
        fs::File::open(&resolved)?
            .take(limit as u64 + 1)
            .read_to_end(&mut data)?;
        if data.len() > limit || data.len() as u64 != stamp.length || Stamp::of(&resolved)? != stamp
        {
            return Err(format!("{name} changed while it was being read").into());
        }
        self.budget -= data.len();
        self.deps.0.insert(target, stamp);
        Ok(data)
    }

    fn text(&mut self, name: &str, limit: usize) -> FileResult<String> {
        let mut s = String::from_utf8(self.read(name, limit)?)?;
        if s.starts_with('\u{feff}') {
            s.drain(..3);
        }
        Ok(s)
    }

    fn resolve(&mut self, component: &mut Value, slot: &str) -> FileResult<()> {
        let Some(key) = component.get("file") else {
            return Ok(());
        };
        let name = key
            .as_str()
            .ok_or("file must be a relative path")?
            .to_owned();
        let ext = format_of(&name)?;
        let fields = component
            .as_object_mut()
            .ok_or("expected an object with a file path")?;
        let invalid = match slot {
            "audio" => fields.contains_key("data"),
            "script" => fields
                .keys()
                .any(|k| !matches!(k.as_str(), "file" | "params")),
            _ => fields.len() != 1,
        };
        if invalid {
            return Err(format!("ambiguous {slot} link in {name}").into());
        }
        match slot {
            "script" if ext == "rs" => {
                let source =
                    kestrel_script::normalize(&self.text(&name, kestrel_script::MAX_SOURCE + 3)?);
                let compiled = format!("{}wasm", &name[..name.len() - 2]);
                let bytes=self.read(&compiled,kestrel_script::MAX_MODULE)
                    .map_err(|e|format!("Missing Rust module for {name}. Run kestrel script build on the scripts folder. {e}"))?;
                fields.remove("file");
                fields.insert("source".into(), Value::String(source));
                fields.insert("wasm".into(), Value::String(STANDARD.encode(bytes)));
            }
            "audio" if ext == "wav" => {
                let encoded = STANDARD.encode(self.read(&name, 9 * MIB)?);
                fields.remove("file");
                fields.insert("clip".into(), json!("wav"));
                fields.insert("data".into(), Value::String(encoded));
            }
            "material" if ext == "json" => {
                let mut v: Value = serde_json::from_str(&self.text(&name, 16 * MIB)?)?;
                if v["version"] != 1 || !v["material"].is_object() {
                    return Err(format!("expected a version 1 material in {name}").into());
                }
                *component = v["material"].take();
            }
            "asset" | "map"
                if matches!(ext.as_str(), "png" | "jpg" | "jpeg")
                    || slot == "asset" && matches!(ext.as_str(), "glb" | "gltf" | "obj") =>
            {
                *component = json!({"format":ext,"data":STANDARD.encode(self.read(&name,9*MIB)?)});
            }
            _ => return Err(format!("invalid {slot} file extension in {name}").into()),
        }
        Ok(())
    }

    fn level(&mut self, name: &str) -> FileResult<Value> {
        if format_of(name)? != "json" {
            return Err("level sources must end in .json".into());
        }
        let mut scene: Value = serde_json::from_str(&self.text(name, 16 * MIB)?)?;
        for node in scene
            .get_mut("nodes")
            .and_then(Value::as_array_mut)
            .ok_or("level needs a nodes array")?
        {
            let Some(components) = node.get_mut("components") else {
                continue;
            };
            for slot in ["script", "audio", "asset", "material"] {
                if let Some(v) = components.get_mut(slot) {
                    self.resolve(v, slot)?;
                }
            }
            if let Some(maps) = components
                .get_mut("material")
                .and_then(|m| m.get_mut("maps"))
            {
                for key in ["albedo", "normal", "metal_rough", "emission", "occlusion"] {
                    if let Some(asset) = maps.get_mut(key) {
                        self.resolve(asset, "map")?;
                    }
                }
            }
        }
        Ok(scene)
    }
}

impl GameFolder {
    pub fn open(root: &Path) -> FileResult<Self> {
        let mut reader = Reader {
            root: root.canonicalize()?,
            deps: Dependencies::default(),
            budget: 48 * MIB,
            count: 0,
        };
        let manifest: Manifest = serde_json::from_str(&reader.text(MANIFEST, 256 * 1024)?)?;
        if manifest.version != 1 || !(1..=MAX_LEVELS).contains(&manifest.levels.len()) {
            return Err("expected game.json version 1 with 1..32 levels".into());
        }
        let mut levels = Vec::with_capacity(manifest.levels.len());
        for entry in manifest.levels {
            let scene = reader
                .level(&entry.source)
                .map_err(|e| format!("{}: {e}", entry.source))?;
            levels.push((entry.key, scene));
        }
        Ok(Self {
            game: GameFile::new(manifest.title, levels)?,
            dependencies: reader.deps,
        })
    }
    /// Extract to a new folder. Never replace an existing file or directory.
    /// Write the manifest last so partial extraction is never a runnable game.
    pub fn create(root: &Path, game: &GameFile) -> FileResult<()> {
        let mut count = 1 + game.len();
        for index in 0..game.len() {
            let scene = game.scene(index).unwrap();
            for node in scene["nodes"].as_array().unwrap() {
                let c = &node["components"];
                count += ["script", "asset", "material"]
                    .iter()
                    .filter(|k| c.get(**k).is_some())
                    .count();
                count += usize::from(c.get("script").is_some()); // .wasm beside .rs
                count += usize::from(c["audio"]["clip"] == "wav");
                let maps = &c["material"]["maps"];
                count += ["albedo", "normal", "metal_rough", "emission", "occlusion"]
                    .iter()
                    .filter(|k| !maps[**k].is_null())
                    .count();
                if count > MAX_FILES {
                    return Err("extracting this game would exceed 4096 source files".into());
                }
            }
        }
        if let Some(parent) = root.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(root)
            .map_err(|e| format!("choose a new game folder at {}: {e}", root.display()))?;
        let mut manifest = Manifest {
            version: 1,
            title: game.title().into(),
            levels: vec![],
        };
        // Reserve space for the inline compact payload and file references.
        let mut pretty_budget = 20 * MIB;
        for index in 0..game.len() {
            let key = game.key(index).unwrap();
            let stem = format!("{:02}-{key}", index + 1);
            let source = format!("levels/{stem}.kestrel.json");
            let mut scene = game.scene(index).unwrap().clone();
            for node in scene["nodes"].as_array_mut().unwrap() {
                let id = node["id"].as_u64().ok_or("expected a numeric node ID")?;
                let Some(components) = node.get_mut("components") else {
                    continue;
                };
                if let Some(script) = components.get_mut("script") {
                    let file = format!("scripts/{stem}-{id}.rs");
                    files::create(
                        &root.join(&file),
                        script["source"].as_str().ok_or("missing script source")?,
                    )?;
                    let bytes = kestrel_script::decode(
                        script["wasm"]
                            .as_str()
                            .ok_or("missing compiled Rust module")?,
                    )?;
                    files::publish(&root.join(&file).with_extension("wasm"), &bytes, None)?;
                    let fields = script.as_object_mut().ok_or("expected script component")?;
                    fields.remove("source");
                    fields.remove("wasm");
                    fields.insert("file".into(), Value::String(file));
                }
                if let Some(media) = components.get_mut("asset") {
                    externalize(root, &format!("assets/{stem}-{id}"), media, false)?;
                }
                if let Some(audio) = components.get_mut("audio")
                    && audio["clip"] == "wav"
                {
                    externalize(root, &format!("audio/{stem}-{id}"), audio, true)?;
                }
                if let Some(material) = components.get_mut("material") {
                    let file = format!("materials/{stem}-{id}.material.json");
                    if let Some(maps) = material.get_mut("maps") {
                        for slot in ["albedo", "normal", "metal_rough", "emission", "occlusion"] {
                            if let Some(map) = maps.get_mut(slot).filter(|v| !v.is_null()) {
                                externalize(
                                    root,
                                    &format!("textures/{stem}-{id}-{slot}"),
                                    map,
                                    false,
                                )?;
                            }
                        }
                    }
                    files::create(
                        &root.join(&file),
                        &serde_json::to_string_pretty(&json!({"version":1,"material":material}))?,
                    )?;
                    *material = json!({"file":file});
                }
            }
            let mut text = serde_json::to_string_pretty(&scene)?;
            if text.len() >= 16 * MIB || text.len() > pretty_budget {
                text = serde_json::to_string(&scene)?;
            } else {
                pretty_budget -= text.len();
            }
            files::create(&root.join(&source), &(text + "\n"))?;
            manifest.levels.push(Source {
                key: key.to_owned(),
                source,
            });
        }
        files::create(
            &root.join(MANIFEST),
            &(serde_json::to_string_pretty(&manifest)? + "\n"),
        )
    }
}

fn externalize(root: &Path, stem: &str, asset: &mut Value, audio: bool) -> FileResult<()> {
    let ext = if audio {
        "wav"
    } else {
        asset["format"].as_str().ok_or("expected an asset type")?
    };
    if !matches!(ext, "obj" | "glb" | "gltf" | "png" | "jpg" | "jpeg" | "wav") {
        return Err("unsupported asset format".into());
    }
    let file = format!("{stem}.{ext}");
    let bytes = STANDARD.decode(asset["data"].as_str().ok_or("expected base64 asset data")?)?;
    files::publish(&root.join(&file), &bytes, None)?;
    if audio {
        let fields = asset.as_object_mut().unwrap();
        fields.remove("data");
        fields.insert("file".into(), Value::String(file));
    } else {
        *asset = json!({"file":file});
    }
    Ok(())
}

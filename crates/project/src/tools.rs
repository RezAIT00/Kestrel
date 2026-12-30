use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One run-length encoded action in a reproducible headless playtest.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub ticks: u32,
    #[serde(default)]
    pub input: Controls,
}

/// Result of replacing the source document in a running project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reload {
    /// Only serialization, allocator or revision metadata changed.
    Unchanged,
    /// Compatible script state and the running simulation were preserved.
    Scripts,
    /// An authored property changed and required a fresh simulation.
    Restart,
}

fn compare_documents(current: &Scene, next: &Scene) -> Reload {
    if current.name() != next.name() || current.len() != next.len() {
        return Reload::Restart;
    }
    let mut change = Reload::Unchanged;
    for (a, b) in current.nodes().zip(next.nodes()) {
        if a.id != b.id
            || a.name != b.name
            || a.visible != b.visible
            || a.parent != b.parent
            || a.translation != b.translation
            || a.rotation != b.rotation
            || a.scale != b.scale
            || !a
                .components
                .iter()
                .filter(|(key, _)| *key != "script")
                .eq(b.components.iter().filter(|(key, _)| *key != "script"))
        {
            return Reload::Restart;
        }
        if a.components.get("script") != b.components.get("script") {
            // Removal must restore the authored pose and color.
            if !b.components.contains_key("script") {
                return Reload::Restart;
            }
            change = Reload::Scripts;
        }
    }
    change
}

/// Scene document and independent, disposable play state. Serialized edits
/// never bake a preview's physics, collection state or AI decisions into a file.
pub struct Project {
    scene: Scene,
    prepared: Prepared,
    pub simulation: Simulation,
    media: std::collections::BTreeMap<NodeId, AssetInfo>,
}

impl Project {
    pub fn from_json(data: &str) -> Result<Self> {
        require(
            data.len() <= 16 * 1024 * 1024,
            "maximum document size is 16 MiB",
        )?;
        Self::new(Scene::from_json(data)?)
    }
    pub fn new(scene: Scene) -> Result<Self> {
        Self::checked(scene, None)
    }
    fn checked(mut scene: Scene, previous: Option<&Self>) -> Result<Self> {
        // The root entry in Studio is distinct from any node. Revision
        // guards must survive a round trip through JS numbers without loss.
        require(scene.node(0).is_none(), "project node IDs start at 1")?;
        require(
            scene.revision() < 1 << 53,
            "revision exceeds safe JSON integer range",
        )?;
        // Leave room for the JSON envelope used by Studio and WebAssembly.
        let bytes = scene.to_snapshot_json()?.len();
        require(bytes <= 15 * 1024 * 1024, "expanded scene exceeds 15 MiB")?;
        // Graphs share unchanged nodes. Moving an embedded asset can still
        // copy its entire payload. Bound the worst case by serialized size
        // and respect any smaller history limit from the host application.
        scene.set_history_limit(scene.history_limit().min(48 * 1024 * 1024 / bytes.max(1)));
        let prepared = Prepared::compile(&scene, previous.map(|p| (&p.scene, &p.prepared)))?;
        let simulation = Simulation::instantiate(&scene, &prepared)?;
        #[cfg(feature = "import")]
        for &(id, sound) in &simulation.sounds {
            if sound.clip != ClipSource::Wav {
                continue;
            }
            let node = scene.node(id).unwrap();
            let old = previous
                .and_then(|s| s.scene.node(id))
                .and_then(|n| n.components.get("audio"))
                .and_then(|a| a.get("data"));
            if old != node.components["audio"].get("data") {
                embedded::decode_wave(node).map_err(|e| Error(format!("node {id} audio: {e}")))?;
            }
        }
        #[cfg(feature = "import")]
        let mut media = std::collections::BTreeMap::new();
        #[cfg(not(feature = "import"))]
        let media = std::collections::BTreeMap::new();
        #[cfg(feature = "import")]
        for o in simulation.objects() {
            let Some(asset) = &o.asset else { continue };
            let old = previous
                .and_then(|s| s.scene.node(o.id))
                .and_then(|n| n.components.get("asset"));
            let cached = previous
                .filter(|_| old == scene.node(o.id).and_then(|n| n.components.get("asset")))
                .and_then(|s| s.media.get(&o.id));
            let info = match cached {
                Some(meta) => meta.clone(),
                None => {
                    embedded::inspect_asset(asset)
                        .map_err(|e| Error(format!("node {} asset: {e}", o.id)))?
                        .1
                }
            };
            info.validate(o)
                .map_err(|e| Error(format!("node {}: {e}", o.id)))?;
            media.insert(o.id, info);
        }
        Ok(Self {
            scene,
            prepared,
            simulation,
            media,
        })
    }
    /// Compact, derived import metadata. Empty without the import feature.
    pub fn media(&self) -> &std::collections::BTreeMap<NodeId, AssetInfo> {
        &self.media
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    /// Hot-reload an entire validated document. Probe a candidate privately
    /// before changing either the live document or a script's persistent state.
    /// The revision, allocator and undo stack belong to the new source.
    pub fn reload(&mut self, mut next: Self) -> Result<Reload> {
        let change = compare_documents(&self.scene, &next.scene);
        if change != Reload::Unchanged && next.scene.with_component("script").next().is_some() {
            if change == Reload::Scripts {
                next.simulation.migrate_scripts(&self.simulation);
            }
            next.simulation.probe_scripts()?;
            next.reset()?;
        }
        match change {
            Reload::Unchanged => {}
            Reload::Scripts => {
                next.simulation.migrate_scripts(&self.simulation);
                self.simulation.install_scripts(next.simulation);
            }
            Reload::Restart => self.simulation = next.simulation,
        }
        self.scene = next.scene;
        self.media = next.media;
        self.prepared = next.prepared;
        Ok(change)
    }
    /// Prepare a detached subtree for the same revision-checked validation
    /// pipeline as manual edits. Component payloads are copied verbatim.
    pub fn instance_patch(
        &self,
        prefab: &Prefab,
        parent: Option<NodeId>,
    ) -> Result<(Patch, NodeId)> {
        require(
            prefab.nodes().len() <= 1024,
            "a prefab supports up to 1024 nodes",
        )?;
        let mut draft = self.scene.clone();
        let instance = draft.instantiate(prefab, parent)?;
        let ops = prefab
            .nodes()
            .iter()
            .map(|n| {
                let node = draft.node(instance.ids[&n.id]).unwrap().clone();
                Edit::Add { node }
            })
            .collect();
        Ok((
            Patch {
                base_revision: self.scene.revision(),
                ops,
            },
            instance.root,
        ))
    }
    /// A fresh world with private gameplay state. Reuse the validated
    /// landscape, asset payloads and script bytecode from this revision.
    pub fn instantiate(&self) -> Result<Simulation> {
        Simulation::instantiate(&self.scene, &self.prepared)
    }
    pub fn reset(&mut self) -> Result<()> {
        self.simulation = self.instantiate()?;
        Ok(())
    }
    pub fn snapshot(&self) -> Result<Value> {
        Ok(serde_json::from_str(&self.scene.to_snapshot_json()?)?)
    }
    /// A compact model-facing view without large binary asset payloads.
    pub fn inspect(&self) -> Value {
        let nodes=self.scene.nodes().map(|n| json!({"id":n.id,"name":n.name,"parent":n.parent,
            "visible":n.visible,"translation":n.translation,"rotation":n.rotation,"scale":n.scale,
            "components":n.components.iter().map(|(k,v)| (k,if k=="asset"{
                json!({"format":v.get("format"),"encoded_bytes":v.get("data").and_then(Value::as_str).map(str::len)})
            }else if k=="script"{
                json!({"source":v.get("source"),"params":v.get("params"),"encoded_bytes":v.get("wasm").and_then(Value::as_str).map(str::len)})
            }else if k=="material"{
                crate::material::summary(v)
            }else if k=="audio" && v.get("data").is_some() {
                let mut small=v.as_object().unwrap().iter().filter(|(k,_)|*k!="data").map(|(k,v)|(k.clone(),v.clone())).collect::<serde_json::Map<_,_>>();
                small.insert("encoded_bytes".into(),json!(v["data"].as_str().map(str::len)));
                Value::Object(small)
            }else{v.clone()})).collect::<std::collections::BTreeMap<_,_>>() })).collect::<Vec<_>>();
        json!({"name":self.scene.name(),"revision":self.scene.revision(),"next_id":self.scene.next_id(),
            "nodes":nodes,"media":self.media,"can_undo":self.scene.can_undo(),"can_redo":self.scene.can_redo()})
    }
    fn staged(&self, p: &Patch) -> Result<Self> {
        let draft = self.scene.preview_patch(p)?;
        let mut candidate = Self::checked(draft, Some(self))?;
        if script_only(p) && self.simulation.tick > 0 {
            candidate.simulation.migrate_scripts(&self.simulation);
        }
        // Probe scripts against isolated state so an invalid first tick cannot
        // replace a working script or leak any buffered output.
        if p.ops.iter().any(|e| {
            matches!(e,Edit::SetComponent{key,..} if key=="script")
                || matches!(e,Edit::Add{node} if node.components.contains_key("script"))
        }) {
            candidate.simulation.probe_scripts()?;
            candidate.reset()?;
            if script_only(p) && self.simulation.tick > 0 {
                candidate.simulation.migrate_scripts(&self.simulation);
            }
        }
        Ok(candidate)
    }
    pub fn preview(&self, p: &Patch) -> Result<Self> {
        self.staged(crate::rust_script::resolve_patch(&self.scene, p)?.as_ref())
    }
    pub fn apply(&mut self, p: &Patch) -> Result<u64> {
        let expanded = crate::rust_script::resolve_patch(&self.scene, p)?;
        let p = expanded.as_ref();
        let candidate = self.staged(p)?;
        let revision = self.scene.revision();
        let result = self.scene.apply_patch(p)?;
        if revision != result {
            self.media = candidate.media;
            self.prepared = candidate.prepared;
            self.scene.set_history_limit(
                self.scene
                    .history_limit()
                    .min(candidate.scene.history_limit()),
            );
            if script_only(p) && self.simulation.tick > 0 {
                self.simulation.install_scripts(candidate.simulation);
            } else {
                self.simulation = candidate.simulation;
            }
        }
        Ok(result)
    }
    pub fn undo(&mut self) -> Result<u64> {
        let mut draft = self.scene.clone();
        let rev = draft.undo()?;
        *self = Self::checked(draft, Some(self))?;
        Ok(rev)
    }
    pub fn redo(&mut self) -> Result<u64> {
        let mut draft = self.scene.clone();
        let rev = draft.redo()?;
        *self = Self::checked(draft, Some(self))?;
        Ok(rev)
    }
    pub fn observe(&self) -> Value {
        let mut result = observation(&self.simulation);
        result["revision"] = self.scene.revision().into();
        result
    }
    fn observe_nodes(&self, ids: &[NodeId]) -> Value {
        let mut result = self.observe();
        if !ids.is_empty() {
            result["nodes"] = ids.iter().filter_map(|&id| self.simulation.object(id)).map(|o| {
                let mut row = json!({"id":o.id,"position":o.center(),"visible":o.visible,"collected":o.collected,"inside":o.inside(),"entered":o.entered(),"exited":o.exited()});
                if let Some(script) = self.simulation.script_snapshot(o.id) {
                    row["script"] = json!(script);
                }
                row
            }).collect();
        }
        result
    }
    fn interact(&mut self, name: &str, args: &Value) -> Result<Value> {
        let ids: Vec<NodeId> = match args.get("nodes") {
            Some(v) => serde_json::from_value(v.clone())?,
            None => vec![],
        };
        require(ids.len() <= 64, "observe up to 64 node ids per call")?;
        for &id in &ids {
            require(
                self.simulation.object(id).is_some(),
                format!("unknown node {id}"),
            )?;
        }
        if name == "observe" {
            return Ok(self.observe_nodes(&ids));
        }
        require(
            args["base_revision"].as_u64() == Some(self.scene.revision()),
            "expected the current base_revision",
        )?;
        require(
            args["tick"].as_u64() == Some(self.simulation.tick),
            "stale tick, observe before stepping",
        )?;
        if name == "reset" {
            self.reset()?;
            return Ok(self.observe_nodes(&ids));
        }
        let ticks = args["ticks"].as_u64().unwrap_or(0);
        require((1..=600).contains(&ticks), "step requires 1..600 ticks")?;
        let input: Controls = match args.get("input") {
            Some(v) => serde_json::from_value(v.clone())?,
            None => Controls::default(),
        };
        let score = self.simulation.score;
        let hits = self.simulation.hits;
        let mut events = Vec::new();
        for _ in 0..ticks {
            self.simulation.step(input)?;
            append_cues(&mut events, &self.simulation);
        }
        let mut result = self.observe_nodes(&ids);
        result["events"] = Value::Array(events);
        result["score_delta"] = (i64::from(self.simulation.score) - i64::from(score)).into();
        result["hits_delta"] = (self.simulation.hits - hits).into();
        Ok(result)
    }
    /// Simulation always starts at the document's authored transforms, even
    /// when requested during a live play session.
    pub fn simulate(&self, actions: &[Action]) -> Result<Value> {
        replay::validate_actions(actions)?;
        self.run_actions(actions, None)
    }
    /// Replay a recorded game in isolation. Script faults always fail a test.
    pub fn test(&self, replay: &Replay) -> Result<Value> {
        replay.validate()?;
        self.run_actions(&replay.actions, Some(&replay.expect))
    }
    fn run_actions(&self, actions: &[Action], expect: Option<&Expectations>) -> Result<Value> {
        let mut sim = self.instantiate()?;
        let mut cues = Vec::new();
        let mut checkpoints = Vec::with_capacity(actions.len());
        for action in actions {
            for _ in 0..action.ticks {
                sim.step(action.input)?;
                append_cues(&mut cues, &sim);
            }
            checkpoints.push(json!({"tick":sim.tick,"score":sim.score,"player":sim.player().map(Object::center)}));
        }
        let mut result = observation(&sim);
        result["revision"] = self.scene.revision().into();
        if let Some(expect) = expect {
            let failures = expect.failures(&sim);
            result["passed"] = failures.is_empty().into();
            result["failures"] = json!(failures);
        }
        result["events"] = Value::Array(cues);
        result["checkpoints"] = Value::Array(checkpoints);
        Ok(result)
    }
    /// Same commands are used by the CLI, browser and stdio adapter.
    pub fn invoke(&mut self, tool: &str, args: &Value) -> Result<Value> {
        require(args.is_object(), "arguments must be an object")?;
        match tool {
            "describe" => Ok(describe()),
            "generate" => Recipe::from_args(args)?.generate(),
            "learn" | "evaluate" | "predict" | "coach" => self.policy_command(tool, args),
            "inspect" => Ok(self.inspect()),
            "sense" => {
                let config = SenseConfig::deserialize(args)?;
                let mut reading = serde_json::to_value(self.simulation.sense(config)?)?;
                reading["revision"] = self.scene().revision().into();
                Ok(reading)
            }
            #[cfg(feature = "import")]
            "swatch" => {
                let id = args["id"]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| Error("provide a material node id".into()))?;
                let surface = self
                    .simulation
                    .object(id)
                    .and_then(|o| o.material.as_deref())
                    .ok_or_else(|| Error("node has no material".into()))?;
                Ok(surface.swatch())
            }
            "prefab" => {
                let id = serde_json::from_value(args["id"].clone())?;
                let source = self.scene.prefab(id)?.to_json()?;
                Ok(serde_json::from_str(&source)?)
            }
            "read_prefab" => {
                let prefab = Prefab::from_json(&args["prefab"].to_string())?;
                require(
                    prefab.nodes().len() <= 1024,
                    "a prefab supports up to 1024 nodes",
                )?;
                Ok(serde_json::from_str(&prefab.to_json()?)?)
            }
            "observe" | "step" | "reset" => self.interact(tool, args),
            "autoplay" => {
                let draft;
                let project = if let Some(value) = args.get("patch") {
                    let patch = serde_json::from_value(value.clone())?;
                    draft = self.preview(&patch)?;
                    &draft
                } else {
                    &*self
                };
                let scene = project.scene();
                let mut sim = project.instantiate()?;
                let mut tape = (args["record"] == true).then(Recorder::default);
                let steps = sim.autoplay_with(MAX_REPLAY_TICKS, |input| {
                    if let Some(rec) = &mut tape {
                        rec.record(input);
                    }
                })?;
                let mut result = observation(&sim);
                result["waypoints"] = json!(steps);
                result["revision"] = scene.revision().into();
                if let Some(tape) = tape {
                    result["replay"] = serde_json::to_value(tape.finish(scene, &sim)?)?;
                }
                Ok(result)
            }
            "script_preset" => {
                let name = args["name"]
                    .as_str()
                    .ok_or_else(|| Error("Expected a Rust preset name".into()))?;
                Ok(json!(Script::preset(name)?))
            }
            "script_info" => {
                let wasm = args["wasm"]
                    .as_str()
                    .ok_or_else(|| Error("Expected a base64 Rust module".into()))?;
                let bytes = kestrel_script::decode(wasm).map_err(Error)?;
                Ok(json!(Script::from_module(&bytes)?))
            }
            "replay_at" => {
                let replay = Replay::deserialize(&args["replay"])?;
                let tick = u32::deserialize(&args["tick"])?;
                let sense = args
                    .get("sense")
                    .map(SenseConfig::deserialize)
                    .transpose()?;
                if let Some(value) = args.get("patch") {
                    let patch = Patch::deserialize(value)?;
                    self.preview(&patch)?.inspect_frame(&replay, tick, sense)
                } else {
                    self.inspect_frame(&replay, tick, sense)
                }
            }
            "test" => {
                let replay: Replay = serde_json::from_value(args["replay"].clone())?;
                if let Some(value) = args.get("patch") {
                    let patch = serde_json::from_value(value.clone())?;
                    self.preview(&patch)?.test(&replay)
                } else {
                    self.test(&replay)
                }
            }
            "preview" | "apply" => {
                let patch: Patch = serde_json::from_value(args["patch"].clone())?;
                if tool == "preview" {
                    let mut v = self.preview(&patch)?.inspect();
                    v["preview"] = true.into();
                    Ok(v)
                } else {
                    let revision = self.apply(&patch)?;
                    Ok(
                        json!({"revision":revision,"next_id":self.scene.next_id(),"nodes":self.scene.len()}),
                    )
                }
            }
            "undo" | "redo" => {
                require(
                    args["base_revision"].as_u64() == Some(self.scene.revision()),
                    "expected the current base_revision",
                )?;
                let rev = if tool == "undo" {
                    self.undo()?
                } else {
                    self.redo()?
                };
                Ok(json!({"revision":rev}))
            }
            "simulate" => {
                let actions: Vec<Action> = serde_json::from_value(args["actions"].clone())?;
                if let Some(value) = args.get("patch") {
                    let patch = serde_json::from_value(value.clone())?;
                    self.preview(&patch)?.simulate(&actions)
                } else {
                    self.simulate(&actions)
                }
            }
            _ => Err(Error(format!("unknown tool {tool}"))),
        }
    }
}

pub(crate) fn append_cues(events: &mut Vec<Value>, sim: &Simulation) {
    for (source, cue) in sim.events().take(256 - events.len()) {
        let (kind, position) = match cue {
            Cue::Pickup(p) => ("pickup", Some(p)),
            Cue::Hurt(p) => ("hurt", Some(p)),
            Cue::Enter(p) => ("enter", Some(p)),
            Cue::Leave(p) => ("leave", Some(p)),
            Cue::Activate(p) => ("activate", Some(p)),
            Cue::Failed => ("failed", None),
            Cue::Complete => ("complete", None),
            Cue::Ping(p) => ("ping", Some(p)),
        };
        events.push(json!({"tick":sim.tick,"cue":kind,"source":source,"position":position}));
    }
}

fn script_only(p: &Patch) -> bool {
    !p.ops.is_empty()
        && p.ops
            .iter()
            .all(|e| matches!(e,Edit::SetComponent{key,..} if key=="script"))
}
pub(crate) fn observation(sim: &Simulation) -> Value {
    let player = sim
        .player()
        .map(|o| json!({"id":o.id,"position":o.center()}));
    let mut nearest = None;
    if let Some(p) = sim.player() {
        let mut d = f32::INFINITY;
        for item in sim.pickups() {
            let v = sim.environment.planar(item.center() - p.center());
            if v.length_squared() < d {
                d = v.length_squared();
                nearest = Some(
                    json!({"id":item.id,"position":item.center(),"direction":v.normalize_or_zero(),"distance":v.length()}),
                );
            }
        }
    }
    json!({"tick":sim.tick,"time":sim.tick as f64/HZ as f64,"player":player,"score":sim.score,
        "platform":sim.platform.map(|s|json!({"velocity":s.velocity,"grounded":s.grounded})),
        "walk":sim.walk.map(|s|json!({"velocity":s.velocity,"grounded":s.grounded,"yaw":s.yaw,"pitch":s.pitch,"camera":sim.walk_camera()})),
        "failed":sim.failed(),"end_tick":sim.end_tick(),"has_goal":sim.has_goal(),"channels":sim.channels().collect::<Vec<_>>(),
        "objective":{"channel":sim.objective.channel,"collect_all":sim.objective.collect_all,"max_hits":sim.objective.max_hits,
                     "limit_ticks":sim.objective.limit_ticks,"survive":sim.objective.survive},
        "triggers":sim.triggers().map(|(o,t)|json!({"id":o.id,"position":o.center(),"channel":t.channel,"visible":o.visible,"inside":o.inside(),
            "action":t.action,"ready":t.ready(sim.active(),sim.collected)})).collect::<Vec<_>>(),
        "nearest_pickup":nearest,"collected":sim.collected,"total":sim.total,"complete":sim.complete(),
        "physics":sim.physics_stats(),
        "hits":sim.hits,"agents":sim.decisions().map(|(id,decision)|json!({"id":id,"decision":decision})).collect::<Vec<_>>(),
        "faults":sim.faults().map(|(id,why)|json!({"id":id,"message":why})).collect::<Vec<_>>()})
}

pub fn describe() -> Value {
    json!({
        "version":1,"tick_hz":HZ,
        "sense":{"range":16,"rays":24,"contacts":12,"fov":360,"visible_only":false,
            "coordinates":"Heading goes clockwise from -Y in 2D or -Z in 3D. Pitch points down. Both angles are degrees. The origin defaults to the player, the walker's eyes or the scene target. Contacts use line of sight to their center."},
        "particle_presets":ParticleStyle::descriptions(),
        "generation":{"tool":"generate","theme":["garden","forge","ruins","oasis"],"size":["small","medium","large"],"pace":["short","balanced","long"],"seed":"u32","pickups":"1..12","enemies":"0..5","seconds":"0 or 10..600","prompt":"Optional limited vocabulary, e.g. small 3D ruins with four crystals and two guards. Explicit fields override the prompt. Returns an isolated scene, solver trials, map preview and verified replay."},
        "imitation":{"features":POLICY_FEATURES,"learn":"Pass replay or replays, optional depth 1..24, up to 14400 ticks total","predict":"Pass policy to get a live recommendation without advancing time","evaluate":"Pass policy, optional ticks, patch and record. Rollout starts from the authored scene."},
        "coordinates":"Right handed, Y up for 3D. Input axis is X/Z in 3D, X/Y down in 2D. Rotations are XYZW unit quaternions. Colors are #RRGGBB.",
        "workflow":["inspect","preview","simulate","apply"],
        "interactive":{"observe":{"nodes":[1]},"step":{"base_revision":0,"tick":0,"ticks":12,"input":{"axis":[1,0]}},"reset":{"base_revision":0,"tick":12},"limits":"Pass the last observed tick and scene revision. Step accepts 1..600 ticks. Request up to 64 node positions."},
        "testing":"Use autoplay with record=true to capture a replay, then test it against an optional patch. Inspect one tick with replay_at {replay,tick,patch?,sense?}. Tick zero is the authored pose. A replay has 1..3600 ticks, optional expect {complete,failed,channels,min_score,collected,max_hits,positions:[{id,position,tolerance}]}. Script faults fail tests.",
        "patch":{"base_revision":0,"ops":[{"op":"add","node":{"id":1,"name":"Cube","translation":[0,2,0],"components":{"mesh":{"shape":"cube","color":"#fa995a"},"body":{"kind":"dynamic"}}}}]},
        "operations":["add(node)","rename(id,name)","rename_scene(name)","remove(id) deletes subtree","reparent(id,parent)","set_visible(id,visible)","set_transform(id,translation?,rotation?,scale?)","set_component(id,key,value) replaces whole value","remove_component(id,key)"],
        "rules":"Use the inspected revision and fresh next_id. Body, player and agent are root-only and mutually exclusive with each other, script and motion. Commit a batch as one undo step. Asset data is omitted from inspect.",
        "components":{
            "world":"mode 2d or 3d, sky, horizon, ambient, sun, strength, sun_direction, fog, shadows, target, yaw and pitch in degrees, distance, span, width, portrait_width (2D, zero disables tall-screen player framing), gravity, stars, grid. Post-process fields bloom 0..4, threshold 0..1, exposure -4..4, saturation and contrast 0..3, vignette 0..1, fringe 0..8, pixel_size 1..64",
            "tiles":"2D static root. One layer. tile_size and rows of 1..256 ASCII characters per row. Dot = empty. g grass, f flowers, r trail, a sand, p paving, b bridge. Solid cells w water, s stone, t hedge, l lava.",
            "mesh":"shape, color, metallic, roughness, opacity, glow, unlit, cast, receive",
            "material":"3D mesh/model override: color, metallic, roughness, emission_color, glow, normal_scale, uv_scale [x,y], uv_offset [x,y], opacity, alpha opaque/mask/blend, cutoff, double_sided, unlit, cast, receive. maps: {pattern none/checker/panel/brick/wood/basalt/carbon, seed, repeat, pixel_art, albedo, normal, metal_rough, emission, occlusion}. Each image slot is an inline {format:png/jpg, data:base64}. Inspection redacts bytes.",
            "sprite":"shape, color, layer, opacity",
            "light":"color, intensity, range",
            "animator":"glTF clip index, speed, offset in seconds, playing, playback (loop, once, ping_pong), blend_clip (index or null for rest pose), blend 0..1. See media for clip names.",
            "sheet":"image grid columns, rows, first frame, frames (0 for remaining cells), fps, playback (loop, once, ping_pong), flip_x, flip_y, pixel_art",
            "audio":"clip (click, impact, laser, wav), trigger (start, loop, pickup, hurt, ping, activate, failed, complete), volume, pitch, pan, spatial, near, far, own_events, enabled. A wav clip requires base64 RIFF/WAVE data",
            "particles":"preset (flame, smoke, trail, fountain, fireflies, snow), rate, lifetime, speed, radius, size, gravity, spread, seed, offset, color, fade, opacity, local, additive, enabled. Maximum 64 emitters and 16384 slots per scene",
            "body":"kind fixed/dynamic/kinematic, shape box/sphere/plane/capsule, mass, friction, restitution, velocity, angular_velocity, sensor, gravity_scale. Use box or sphere in 2D",
            "motion":"spin [x,y,z] in radians/s, bob, rate, phase",
            "animation":"frames 1..36000 at 60 Hz, playback once/loop/ping_pong, keys sorted by frame with optional translation, rotation, scale and ease linear/smooth/hold/ease_in/ease_out/sine. Omitted channels inherit rest pose. Cannot share a transform with body, agent, player, motion, script or blocker.",
            "script":{"source":"use kestrel::script::Context;\npub fn update(ctx: &mut Context) { ctx.offset(0.0, ctx.time.sin(), 0.0); }","wasm":"base64 module from kestrel script build FILE.rs or script_preset","params":"eight f32 values, optional"},
            "player":"speed, radius, bounds [minX,minY,maxX,maxY], face_direction, movement free/platform/walk. Platform uses jump_speed, acceleration, fall_speed and positive 2D gravity, with tile collisions. Jump with action or axis.y < -0.5. Walk uses 3D gravity, feet as node origin, height, eye_height, step_height, ground_snap, max_slope, view_yaw, view_pitch, view_fov in degrees, view_distance and respawn_y. Input axis is world X/Z. Send jump and look:[right,down] deltas in degrees per tick. Use body colliders for floors, stairs and walls.",
            "camera":"Set follow=true, follow_offset [x,y,z], damping 0..100 and mountains on the world component.",
            "terrain":"One unrotated 3D root. preset meadow/alpine/archipelago/badlands, seed, cells 4..192, spacing, frequency, height_scale, erosion 0..8, skirt, water, water_level, foliage 0..1. edits [{tool:raise/lower/smooth/flatten,at:[x,z],radius,strength:0..1,level}] relative to the field center.",
            "ground":"3D root with no rigid body. Use authored Y as an offset from terrain height. Set align=true to follow the surface normal.",
            "agent":"behavior follow/flee/patrol/hunt, speed, radius, distance",
            "trigger":"radius, channel 1..32, mode latch/toggle/hold, requires prerequisite channel (0 none), min_collected, action bool. Uses player overlap in the movement plane.",
            "receiver":"channel 1..32, show_when_on boolean. Show or hide this subtree, including circular blockers and hazards. Cannot control terrain, tiles, players or rigid bodies.",
            "objective":"One per scene. channel (0 none), collect_all (true), max_hits, limit_ticks (0 unlimited), survive (needs limit_ticks), win and lose text, show_counter, show_hints.",
            "label":"ASCII text up to 256 bytes, anchor top/top_left/top_right/bottom/bottom_left/bottom_right/center/world, offset [x,y] in pixels, size, color, panel. Bind {score} {collected} {total} {hits} {lives} {time} {remaining} {active} {signal:1}.",
            "pickup":"radius, value","hazard":"radius, penalty","blocker":"static radius for a disk or positive half_extents [x,y] for a box in world axes, in world units"
        },
        "shapes":["cube","sphere","cylinder","cone","plane","torus","capsule","crystal","island","sea","lighthouse","cabin","pine","rock","dock","sailboat","cloud","pilot","drone","meadow","archipelago","bridge","windmill","crate","flower","buoy","iris","halo","pylon","conduit","cell","cradle","chevrons"],
        "sprites":["rect","disc","star","ship","asteroid","orb","planet","gate","hexagon","comet","scout","deck","bulkhead","field","relay","airlock","rover","cargo","sentry"],
        "rust_scripting":{"language":"Rust 2024","entry":"pub fn update(ctx: &mut kestrel::script::Context)","compiler":"kestrel script build FILE.rs","presets":Script::PRESETS,"state_slots":32,"parameters":8,"patch":"Use set_component key=script and value={preset, params?} for a built-in Rust module, or value={params} to keep the node's code. A params array has exactly eight finite numbers. Never copy encoded_bytes from inspect into a patch.","debug":"Request observe or step with nodes:[id] to read nodes[].script last_tick, params, state[32], fuel_used, fuel_budget and fault. replay_at returns scripts for every scripted node.","source_limit":kestrel_script::MAX_SOURCE,"module_limit":kestrel_script::MAX_MODULE,"fuel":kestrel_script::FUEL,"note":"Build reviewed source explicitly on a trusted native machine. Scene loading and automation only run bounded modules."},
        "simulate":{"actions":[{"ticks":60,"input":{"axis":[1,0],"action":false}},{"ticks":30,"input":{"target":[0,0]}}]}
    })
}

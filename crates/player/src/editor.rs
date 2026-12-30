use super::*;
use kestrel::project::{Edit, Node, Patch};
use serde_json::{Value, json};
use std::collections::HashMap;
use view::Tool;

pub struct Drag {
    start: Vec2,
    axis: Option<Vec3>,
    original: Node,
    parent: Mat4,
    pub models: HashMap<u32, Mat4>,
    edit: Option<Edit>,
}

const AXES: [(Vec3, Vec4, &str); 3] = [
    (Vec3::X, vec4(1., 0.26, 0.26, 1.), "X"),
    (Vec3::Y, vec4(0.46, 0.98, 0.38, 1.), "Y"),
    (Vec3::Z, vec4(0.16, 0.58, 1., 1.), "Z"),
];
fn snap(n: f32, step: f32) -> f32 {
    (n / step).round() * step
}
impl App {
    pub fn state(&self) {
        if !self.editor || !cfg!(target_arch = "wasm32") {
            return;
        }
        let Ok(scene) = self.project.snapshot() else {
            return;
        };
        bridge::send(
            json!({"type":"state","scene":scene,"media":self.project.media(),"selected":self.selection,"mode":self.mode.name(),
            "recording":self.recorder.is_some(),"replaying":self.playback.is_some(),"scrubbing":self.scrubbing,"tick":self.project.simulation.tick,
            "policy":self.policy.is_some(),"campaign":self.campaign.as_ref().map(Campaign::status),"frame_limit":self.frame_limit,
            "sculpt":self.sculpt.as_ref().map(sculpt::Sculptor::state),
            "cursor":self.cursor,"brush":self.brush.as_ref().map(brush::Brush::state),"two":self.view.flat,"tool":self.view.tool.name(),"undo":self.project.scene().can_undo(),
            "redo":self.project.scene().can_redo(),"grid":self.view.grid,"snap":self.view.snap,
            "gizmos":self.view.gizmos,"shadows":self.view.shadows,"ortho":self.view.ortho,"effects":!self.painter.bypass_post,
            "sound":self.sound.enabled(),"unlit":self.painter.unlit,"bounds":self.painter.bounds,"hud":self.hud}),
        );
        self.pose_message();
    }
    pub fn replace(&mut self, p: Project, play: bool) -> Result<(), String> {
        self.campaign = None;
        self.project = p;
        self.reset_document(play);
        Ok(())
    }
    pub fn reset_document(&mut self, play: bool) {
        self.look.enable(false);
        self.initial = false;
        self.sculpt = None;
        self.brush = None;
        self.cursor = None;
        self.view = View::new(self.project.simulation.environment, self.view.size);
        self.selection = focus_id(&self.project);
        self.mode = if play { Mode::Play } else { Mode::Edit };
        self.painter.imports.clean = false;
        self.notifications.clear();
        self.reset_actions();
        self.state();
    }
    pub(crate) fn reset_actions(&mut self) {
        self.scrubbing = false;
        self.campaign_auto = false;
        if self
            .project
            .simulation
            .terrain
            .as_ref()
            .is_none_or(|t| !t.visible || Some(t.id) != self.selection)
        {
            self.sculpt = None;
        } else if let Some(s) = &mut self.sculpt {
            s.draft = None;
        }
        self.playback = None;
        self.recorder = None;
        self.drag = None;
        if self
            .project
            .simulation
            .board
            .as_ref()
            .is_none_or(|b| !b.visible || Some(b.id) != self.selection)
        {
            self.brush = None;
        }
        if self.cursor.is_some() {
            self.project.simulation.seek_animation(self.cursor);
        }
        self.pointer_target = None;
        self.sparks.clear();
        self.effects.clear();
        self.sound.reset();
        self.plan = None;
        self.platform_plan = None;
        self.policy = None;
        self.single_step = false;
    }
    pub fn mode(&mut self, name: &str) -> Result<(), String> {
        if self.mode == Mode::Edit && matches!(name, "play" | "step") {
            self.effects.clear();
        }
        self.sculpt = None;
        self.brush = None;
        if self.cursor.is_some() {
            self.seek(None)?;
        }
        match name {
            "play" => {
                self.scrubbing = false;
                self.mode = Mode::Play;
                self.drag = None;
            }
            "pause" => {
                self.mode = Mode::Pause;
                self.pointer_target = None;
            }
            "edit" | "stop" | "reset" => {
                self.finish_recording()?;
                self.project.reset().map_err(|e| e.to_string())?;
                self.mode = if name == "reset" || !self.editor {
                    Mode::Play
                } else {
                    Mode::Edit
                };
                self.reset_actions();
            }
            "step" => {
                self.mode = Mode::Pause;
                self.single_step = true;
            }
            _ => return Err("invalid player mode".into()),
        }
        self.state();
        Ok(())
    }
    pub fn select(&mut self, id: Option<u32>) {
        self.selection = id.filter(|&n| self.project.scene().node(n).is_some());
        if self.sculpt.is_some()
            && self
                .project
                .simulation
                .terrain
                .as_ref()
                .is_none_or(|t| Some(t.id) != self.selection)
        {
            self.sculpt = None;
            self.state();
        }
        if self.brush.is_some()
            && self
                .project
                .simulation
                .board
                .as_ref()
                .is_none_or(|b| Some(b.id) != self.selection)
        {
            self.brush = None;
            self.state();
        }
        bridge::send(json!({"type":"select","id":self.selection}));
        self.pose_message();
    }
    pub fn apply(&mut self, p: Patch, select: Option<u32>) -> Result<u64, String> {
        let previous = self.project.simulation.environment;
        let revision = self.project.apply(&p).map_err(|e| e.to_string())?;
        let next = self.project.simulation.environment;
        if previous.mode != next.mode
            || previous.yaw != next.yaw
            || previous.pitch != next.pitch
            || previous.distance != next.distance
            || previous.target != next.target
            || previous.span != next.span
            || previous.width != next.width
        {
            self.view = View::new(next, self.view.size);
        }
        if previous.shadows != next.shadows {
            self.view.shadows = next.shadows;
        }
        if previous.grid != next.grid {
            self.view.grid = next.grid;
        }
        self.selection = select
            .or(self.selection)
            .filter(|&id| self.project.scene().node(id).is_some());
        self.painter.imports.clean = false;
        self.reset_actions();
        self.state();
        Ok(revision)
    }
    pub(crate) fn change(&mut self, ops: Vec<Edit>, selection: Option<u32>) -> Result<(), String> {
        self.apply(
            Patch {
                base_revision: self.project.scene().revision(),
                ops,
            },
            selection,
        )?;
        Ok(())
    }
    fn undo_redo(&mut self, redo: bool) -> Result<(), String> {
        let before = self.project.simulation.environment;
        if redo {
            self.project.redo()
        } else {
            self.project.undo()
        }
        .map_err(|e| e.to_string())?;
        let after = self.project.simulation.environment;
        if before.mode != after.mode
            || before.target != after.target
            || before.yaw != after.yaw
            || before.pitch != after.pitch
            || before.distance != after.distance
            || before.span != after.span
            || before.width != after.width
        {
            self.view = View::new(after, self.view.size);
        }
        if before.grid != after.grid {
            self.view.grid = after.grid;
        }
        if before.shadows != after.shadows {
            self.view.shadows = after.shadows;
        }
        self.painter.imports.clean = false;
        self.selection = self
            .selection
            .filter(|&id| self.project.scene().node(id).is_some());
        self.reset_actions();
        self.state();
        Ok(())
    }
    pub fn dropped_asset(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let (stem, ext) = name.rsplit_once('.').ok_or("expected a file extension")?;
        if ext.eq_ignore_ascii_case("json") {
            let json = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            #[cfg(not(target_arch = "wasm32"))]
            return self.desktop_drop_scene(json);
            #[cfg(target_arch = "wasm32")]
            return self.replace(
                Project::from_json(json.trim_start_matches('\u{feff}'))
                    .map_err(|e| e.to_string())?,
                !self.editor,
            );
        }
        if ext.eq_ignore_ascii_case("wav") {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            if bytes.len() > 9 * 1024 * 1024 {
                return Err("WAV files are limited to 9 MiB".into());
            }
            let id = self.project.scene().next_id().ok_or("no node IDs left")?;
            let mut node = Node::new(id, stem);
            node.translation = self.view.target;
            node.components.insert(
                "audio".into(),
                json!({"clip":"wav","data":STANDARD.encode(bytes)}),
            );
            return self.change(vec![Edit::Add { node }], Some(id));
        }
        let (a, scale) = kestrel::project::embedded::embedded(ext, bytes)?;
        let image = matches!(a.format.as_str(), "png" | "jpg" | "jpeg");
        if image != self.view.flat {
            return Err(if image {
                "Open a 2D scene to import a sprite"
            } else {
                "Open a 3D scene to import a model"
            }
            .into());
        }
        let id = self.project.scene().next_id().ok_or("no node IDs left")?;
        let mut node = Node::new(id, stem);
        node.scale = scale;
        node.translation = self.view.target;
        node.components
            .insert("asset".into(), json!({"format":a.format,"data":a.data}));
        if image {
            node.components.insert("sprite".into(), json!({"layer":10}));
        }
        self.change(vec![Edit::Add { node }], Some(id))
    }

    pub fn command(&mut self, v: Value) -> Result<(), String> {
        let id = |key: &str| v[key].as_u64().and_then(|n| u32::try_from(n).ok());
        let name = v["name"].as_str().unwrap_or_default();
        match v["type"].as_str().unwrap_or_default() {
            "brush" => return self.set_brush(name, &v),
            "sculpt" => return self.set_sculpt(name, &v),
            "instantiate" => {
                if v["base_revision"].as_u64() != Some(self.project.scene().revision()) {
                    return Err("Scene changed before placing prefab".into());
                }
                let prefab = kestrel::project::Prefab::from_json(&v["prefab"].to_string())
                    .map_err(|e| e.to_string())?;
                let parent = id("parent");
                let (mut patch, root) = self
                    .project
                    .instance_patch(&prefab, parent)
                    .map_err(|e| e.to_string())?;
                if let Edit::Add { node } = &mut patch.ops[0] {
                    if let Some(value) = v.get("pixel") {
                        let pixel =
                            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                        let point = self
                            .view
                            .ground(pixel, &self.project.simulation)
                            .ok_or("Point is outside the ground plane")?;
                        let mut pos = self.project.simulation.environment.lift(point);
                        if self.view.snap {
                            pos = (pos * 4.).round() / 4.;
                        }
                        if self.view.flat {
                            pos.z = node.translation.z;
                        } else {
                            pos.y = node.translation.y;
                        }
                        node.translation = pos;
                    }
                    if let Some(offset) = v.get("offset") {
                        node.translation += serde_json::from_value::<Vec3>(offset.clone())
                            .map_err(|e| e.to_string())?;
                    }
                    if let Some(name) = v["label"].as_str() {
                        node.name = name.into();
                    }
                }
                self.apply(patch, Some(root))?;
            }
            "seek" | "keyframe" => return self.timeline_command(&v),
            "preview_sound" => {
                self.sound.preview(
                    &self.project,
                    id("id").ok_or("expected an audio source ID")?,
                )?;
                self.state();
            }
            "import" => {
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                let bytes = STANDARD
                    .decode(v["data"].as_str().ok_or("expected asset data")?)
                    .map_err(|e| e.to_string())?;
                return self.dropped_asset(name, &bytes);
            }
            "place" => {
                let pixel: Vec2 =
                    serde_json::from_value(v["pixel"].clone()).map_err(|e| e.to_string())?;
                let mut node: Node =
                    serde_json::from_value(v["node"].clone()).map_err(|e| e.to_string())?;
                if let Some(point) = self.view.ground(pixel, &self.project.simulation) {
                    let mut position = self.project.simulation.environment.lift(point);
                    if self.view.snap {
                        position = (position * 4.).round() / 4.;
                    }
                    if !self.view.flat {
                        position.y = node.translation.y;
                    }
                    node.translation = position;
                }
                let id = node.id;
                return self.change(vec![Edit::Add { node }], Some(id));
            }
            "load" => {
                let p = Project::from_json(&v["scene"].to_string()).map_err(|e| e.to_string())?;
                return self.replace(p, v["play"].as_bool().unwrap_or(false));
            }
            "load_game" => {
                let game = GameFile::from_value(v["game"].clone()).map_err(|e| e.to_string())?;
                return self.load_game(
                    game,
                    v["key"].as_str(),
                    v["play"].as_bool().unwrap_or(true),
                );
            }
            "next_level" => self.change_level(false)?,
            "restart_game" => self.change_level(true)?,
            "restore_checkpoint" => {
                let data =
                    serde_json::from_value(v["checkpoint"].clone()).map_err(|e| e.to_string())?;
                self.restore_progress(data)?;
            }
            "sample" => {
                let (_, data) = SAMPLES
                    .iter()
                    .find(|(k, _)| *k == name)
                    .ok_or("unknown project")?;
                return self.replace(
                    Project::from_json(data).map_err(|e| e.to_string())?,
                    v["play"] == true,
                );
            }
            "state" => self.state(),
            "frame_limit" => {
                let fps = v["fps"]
                    .as_u64()
                    .filter(|&v| v == 0 || (10..=360).contains(&v))
                    .ok_or("Choose 10 to 360 fps or 0 to disable the limit")?;
                self.frame_limit = fps as u32;
                self.state();
            }
            "cursor_lock" => self
                .look
                .browser_lock(v["enabled"].as_bool().ok_or("expected enabled boolean")?),
            "touch_controls" => {
                self.touch_controls = v["enabled"].as_bool().ok_or("expected enabled boolean")?;
            }
            "mode" => return self.mode(name),
            "record" => {
                if self.recorder.is_some() {
                    self.finish_recording()?;
                } else {
                    self.begin_recording()?;
                }
            }
            "seek_replay" => {
                if !self.editor {
                    return Err("Replay inspection needs the editor".into());
                }
                if v["base_revision"].as_u64() != Some(self.project.scene().revision()) {
                    return Err("The scene changed. Reopen the replay inspector.".into());
                }
                let replay =
                    serde_json::from_value(v["replay"].clone()).map_err(|e| e.to_string())?;
                let tick = id("tick").ok_or("Expected a non-negative replay tick")?;
                self.seek_replay(replay, tick)?;
            }
            "replay" => {
                let replay =
                    serde_json::from_value(v["replay"].clone()).map_err(|e| e.to_string())?;
                self.watch(replay)?;
            }
            "policy" => {
                if v["stop"] == true {
                    self.policy = None;
                    self.state();
                } else {
                    let policy =
                        serde_json::from_value(v["policy"].clone()).map_err(|e| e.to_string())?;
                    self.start_policy(policy)?;
                }
            }
            "select" => self.select(id("id")),
            "focus" => {
                if let Some(o) = id("id")
                    .or(self.selection)
                    .and_then(|id| self.project.simulation.object(id))
                {
                    self.view.focus(o);
                    if let Some(b) = self.painter.local_bounds(o) {
                        let b = b.transformed(o.model);
                        self.view.target = b.center();
                        let size = b.size().max_element().max(0.75);
                        self.view.distance = size * 2.3;
                        self.view.span = size * 2.;
                    }
                }
            }
            "camera" => {
                match name {
                    "home" => {
                        self.view = View::new(self.project.simulation.environment, self.view.size);
                    }
                    "front" => {
                        self.view.yaw = 0.;
                        self.view.pitch = 0.;
                        self.view.ortho = true;
                    }
                    "side" => {
                        self.view.yaw = std::f32::consts::FRAC_PI_2;
                        self.view.pitch = 0.;
                        self.view.ortho = true;
                    }
                    "top" => {
                        self.view.yaw = 0.;
                        self.view.pitch = 1.569;
                        self.view.ortho = true;
                    }
                    "in" => self.view.zoom(0.8),
                    "out" => self.view.zoom(1.25),
                    _ => return Err("unknown camera view".into()),
                }
                self.state();
            }
            "toggle" => {
                match name {
                    "grid" => self.view.grid ^= true,
                    "snap" => self.view.snap ^= true,
                    "ortho" => self.view.ortho ^= true,
                    "gizmos" => self.view.gizmos ^= true,
                    "shadows" => self.view.shadows ^= true,
                    "unlit" => self.painter.unlit ^= true,
                    "effects" => self.painter.bypass_post ^= true,
                    "bounds" => self.painter.bounds ^= true,
                    "sound" => self.sound.enable(!self.sound.enabled())?,
                    "hud" => self.hud ^= true,
                    _ => return Err("unknown viewport flag".into()),
                }
                self.state();
            }
            "tool" => {
                self.sculpt = None;
                self.brush = None;
                self.view.tool = match name {
                    "select" => Tool::Select,
                    "move" => Tool::Move,
                    "rotate" => Tool::Rotate,
                    "scale" => Tool::Scale,
                    "pan" => Tool::Pan,
                    _ => return Err("unknown tool".into()),
                };
                self.drag = None;
                self.state();
            }
            "apply" => {
                let patch =
                    serde_json::from_value(v["patch"].clone()).map_err(|e| e.to_string())?;
                self.apply(patch, id("select"))?;
            }
            "undo" | "redo" => return self.undo_redo(v["type"] == "redo"),
            "invoke" => {
                let args = &v["args"];
                let data = match name {
                    "campaign" => self
                        .campaign
                        .as_ref()
                        .map(Campaign::status)
                        .ok_or("No game is open")?,
                    "frame_limit" => json!({"fps":self.frame_limit}),
                    "verify_scene" => {
                        let p = Project::from_json(&args["scene"].to_string())
                            .map_err(|e| e.to_string())?;
                        p.playtest().map_err(|e| e.to_string())?.0
                    }
                    "checkpoint" => json!(
                        self.campaign
                            .as_ref()
                            .ok_or("No game is open")?
                            .checkpoint()
                    ),
                    "check_game" => GameFile::from_value(args["game"].clone())
                        .map_err(|e| e.to_string())?
                        .summary(),
                    "read_sample" => {
                        let (_, src) = SAMPLES
                            .iter()
                            .find(|(k, _)| Some(*k) == args["key"].as_str())
                            .ok_or("Unknown sample")?;
                        serde_json::from_str(src).map_err(|e| e.to_string())?
                    }
                    "step" | "reset" => {
                        if self.mode == Mode::Play
                            || self.cursor.is_some()
                            || self.recorder.is_some()
                            || self.playback.is_some()
                            || self.scrubbing
                        {
                            return Err("Pause the game and exit timeline preview, recording or playback before stepping".into());
                        }
                        let result = self.project.invoke(name, args).map_err(|e| e.to_string())?;
                        if self
                            .campaign
                            .as_mut()
                            .is_some_and(|c| c.finish(&self.project.simulation))
                        {
                            self.save_progress();
                        }
                        self.reset_actions();
                        self.mode = if name == "reset" && self.editor {
                            Mode::Edit
                        } else {
                            Mode::Pause
                        };
                        self.state();
                        result
                    }
                    "apply" => {
                        let patch = serde_json::from_value(args["patch"].clone())
                            .map_err(|e| e.to_string())?;
                        let revision = self.apply(patch, id("select"))?;
                        json!({"revision":revision,"next_id":self.project.scene().next_id(),"nodes":self.project.scene().len()})
                    }
                    "undo" | "redo" => {
                        if args["base_revision"].as_u64() != Some(self.project.scene().revision()) {
                            return Err("expected the current base_revision".into());
                        }
                        self.undo_redo(name == "redo")?;
                        json!({"revision":self.project.scene().revision()})
                    }
                    _ => self.project.invoke(name, args).map_err(|e| e.to_string())?,
                };
                bridge::send(
                    json!({"type":"result","name":name,"request":v["request"],"value":data}),
                );
            }
            "impulse" => {
                if self.recorder.is_some() || self.playback.is_some() {
                    return Err(
                        "Cannot apply external impulses during a controller recording or replay"
                            .into(),
                    );
                }
                let delta =
                    serde_json::from_value(v["delta"].clone()).map_err(|e| e.to_string())?;
                self.project
                    .simulation
                    .impulse(id("id").ok_or("select a body")?, delta)
                    .map_err(|e| e.to_string())?;
            }
            "autoplay" if v["all"] == true => self.start_autoplay()?,
            "autoplay" => self.plan_route()?,
            _ => return Err("unknown player command".into()),
        }
        Ok(())
    }

    pub fn edit_input(&mut self, e: &Engine) -> Result<(), String> {
        let i = &e.input;
        let ctrl = i.down(Key::LeftControl)
            || i.down(Key::RightControl)
            || i.down(Key::LeftSuper)
            || i.down(Key::RightSuper);
        #[cfg(not(target_arch = "wasm32"))]
        if ctrl && i.pressed(Key::S) && self.editor {
            return self.desktop_save(i.down(Key::LeftShift) || i.down(Key::RightShift));
        }
        if ctrl && i.pressed(Key::Z) {
            return self.undo_redo(i.down(Key::LeftShift));
        }
        if ctrl && i.pressed(Key::Y) {
            return self.undo_redo(true);
        }
        if i.pressed(Key::Delete)
            && let Some(id) = self.selection
        {
            self.selection = None;
            return self.change(vec![Edit::Remove { id }], None);
        }
        if i.pressed(Key::F) {
            self.command(json!({"type":"focus"}))?;
        }
        if i.pressed(Key::Home) {
            self.command(json!({"type":"camera","name":"home"}))?;
        }
        for (key, name) in [
            (Key::Key1, "select"),
            (Key::Key2, "move"),
            (Key::Key3, "rotate"),
            (Key::Key4, "scale"),
        ] {
            if i.pressed(key) {
                self.command(json!({"type":"tool","name":name}))?;
            }
        }
        if i.pressed(Key::G) {
            self.command(json!({"type":"toggle","name":"grid"}))?;
        }
        if !i.focused() || i.pressed(Key::Escape) {
            self.drag = None;
            return Ok(());
        }
        let mouse = i.mouse_position();
        if self.sculpt.is_some() {
            return self.sculpt_input(e);
        }
        if self.brush.is_some() {
            return self.brush_input(e);
        }
        if self.view.tool == Tool::Pan && i.down(MouseButton::Left) {
            self.view.pan(i.mouse_delta());
            return Ok(());
        }
        if let Some(t) = View::touch(e) {
            self.select(self.painter.pick(&self.project.simulation, self.view, t));
        }
        if i.pressed(MouseButton::Left) && !i.down(Key::LeftAlt) {
            let axis = self.axis_at(mouse);
            if axis.is_none() {
                let clicked = self
                    .painter
                    .pick(&self.project.simulation, self.view, mouse);
                if clicked != self.selection {
                    self.select(clicked);
                }
            }
            if self.mode == Mode::Edit
                && self.view.tool != Tool::Select
                && let Some(id) = self.selection
                && let Some(n) = self.project.scene().node(id)
                && (!n.components.contains_key("tiles") || axis.is_some())
                && (!n.components.contains_key("terrain") || axis.is_some())
            {
                let parent = n
                    .parent
                    .and_then(|p| self.project.simulation.object(p).map(|o| o.model))
                    .unwrap_or(Mat4::IDENTITY);
                let mut original = n.clone();
                if self.cursor.is_some()
                    && let Some(o) = self.project.simulation.object(id)
                {
                    original.translation = o.position;
                    original.rotation = o.rotation;
                    original.scale = o.scale;
                }
                self.drag = Some(Drag {
                    start: mouse,
                    axis,
                    original,
                    parent,
                    models: HashMap::new(),
                    edit: None,
                });
            }
        }
        if let Some(d) = &mut self.drag {
            d.preview(mouse, self.view, &self.project);
        }
        if i.released(MouseButton::Left)
            && let Some(mut d) = self.drag.take()
            && let Some(edit) = d.edit.take()
        {
            if self.cursor.is_some() && d.original.components.contains_key("animation") {
                self.record(d.original.id, Some(edit))?;
            } else {
                self.change(vec![edit], None)?;
            }
        }
        Ok(())
    }

    fn axis_at(&self, mouse: Vec2) -> Option<Vec3> {
        if !self.view.gizmos || !matches!(self.view.tool, Tool::Move | Tool::Scale) {
            return None;
        }
        let pos = self.project.simulation.object(self.selection?)?.center();
        let d = mouse - self.view.screen(pos)?;
        if d.length() < 8. {
            return Some(Vec3::ZERO);
        }
        for (axis, _, _) in AXES
            .iter()
            .copied()
            .take(if self.view.flat { 2 } else { 3 })
        {
            if let Some((u, _)) = self.view.screen_axis(pos, axis)
                && (6.0..82.).contains(&d.dot(u))
                && d.perp_dot(u).abs() <= 8.
            {
                return Some(axis);
            }
        }
        None
    }
    pub fn gizmo(&self, l: &mut DrawList, p: Vec3) {
        let Some(pixel) = self.view.screen(p) else {
            return;
        };
        let dark = vec4(0.016, 0.021, 0.035, 0.7);
        if matches!(self.view.tool, Tool::Move | Tool::Scale) {
            for (axis, color, label) in
                AXES.iter()
                    .copied()
                    .take(if self.view.flat { 2 } else { 3 })
            {
                if let Some((u, _)) = self.view.screen_axis(p, axis) {
                    let v = u.perp();
                    let tip = pixel + u * 68.;
                    l.line(pixel, tip, 5., dark);
                    l.line(pixel, tip, 2.7, color);
                    if self.view.tool == Tool::Move {
                        l.triangle(
                            tip + u * 8.,
                            tip - u * 5. + v * 5.,
                            tip - u * 5. - v * 5.,
                            color,
                        );
                    } else {
                        l.rect(Rect::new(tip.x - 5., tip.y - 5., 10., 10.), color);
                    }
                    let center = (pixel + u * 87.).round();
                    l.circle(center, 8.5, dark);
                    l.text(label, center - vec2(3., 4.), 1., color);
                }
            }
        } else if self.view.tool == Tool::Rotate {
            l.circle_outline(pixel, 59., 4., dark);
            l.circle_outline(pixel, 59., 2.1, vec4(1., 0.79, 0.26, 1.));
        }
        l.circle(pixel, 6., dark);
        l.circle(pixel, 3.7, Vec4::ONE);
    }
}

impl Drag {
    fn preview(&mut self, mouse: Vec2, view: View, project: &Project) {
        let d = mouse - self.start;
        if d.length() < 2. {
            self.edit = None;
            self.models.clear();
            return;
        }
        let n = &self.original;
        let ground = project.simulation.object(n.id).and_then(|o| o.ground);
        let snap_surface = |model| match (&project.simulation.terrain, ground) {
            (Some(t), Some(g)) => t.snap(model, g),
            _ => model,
        };
        let world = snap_surface(self.parent * n.local_transform());
        let center = world.w_axis.truncate();
        let Some(pixel) = view.screen(center) else {
            return;
        };
        let mut t = n.translation;
        let mut q = n.rotation;
        let mut s = n.scale;
        let axis = self.axis.filter(|v| *v != Vec3::ZERO);
        match view.tool {
            Tool::Move => {
                let offset = if let Some(axis) = axis {
                    let Some((dir, unit)) = view.screen_axis(center, axis) else {
                        return;
                    };
                    axis * d.dot(dir) * unit
                } else if let (Some(a), Some(b)) = (
                    view.plane(self.start, center.y),
                    view.plane(mouse, center.y),
                ) {
                    let delta = b - a;
                    if view.flat {
                        delta.extend(0.)
                    } else {
                        vec3(delta.x, 0., delta.y)
                    }
                } else {
                    let cam = view.camera3d();
                    let Some(z) = cam
                        .world_to_screen(center, view.size)
                        .map(|screen| screen.z)
                    else {
                        return;
                    };
                    let Some(a) = cam.screen_to_world(self.start.extend(z), view.size) else {
                        return;
                    };
                    let Some(b) = cam.screen_to_world(mouse.extend(z), view.size) else {
                        return;
                    };
                    b - a
                };
                t += self.parent.inverse().transform_vector3(offset);
                if view.snap {
                    t = n.translation + ((t - n.translation) * 4.).round() * 0.25;
                }
            }
            Tool::Rotate => {
                let mut delta = if (self.start - pixel).length() < 5. {
                    d.x * 0.018
                } else {
                    (self.start - pixel).angle_to(mouse - pixel)
                };
                if view.snap {
                    delta = snap(delta, 15f32.to_radians());
                }
                q = Quat::from_axis_angle(
                    if view.flat { Vec3::Z } else { Vec3::Y },
                    if view.flat { delta } else { -delta },
                ) * q;
            }
            Tool::Scale => {
                let distance = axis
                    .and_then(|a| view.screen_axis(center, a))
                    .map_or(d.x - d.y, |(dir, _)| dir.dot(d));
                let mut factor = (distance * 0.012).exp().clamp(0.02, 100.);
                if view.snap {
                    factor = snap(factor, 0.1).max(0.1);
                }
                s *= Vec3::ONE + axis.unwrap_or(Vec3::ONE) * (factor - 1.);
            }
            _ => return,
        }
        let next = snap_surface(self.parent * Mat4::from_scale_rotation_translation(s, q, t));
        if !next.is_finite() {
            return;
        }
        let delta = next * world.inverse();
        self.models.insert(n.id, next);
        for descendant in project.scene().descendants(n.id) {
            self.models.insert(
                descendant.id,
                delta * project.simulation.object(descendant.id).unwrap().model,
            );
        }
        self.edit = Some(Edit::SetTransform {
            id: n.id,
            translation: Some(t),
            rotation: Some(q),
            scale: Some(s),
        });
    }
}

mod interactions;
mod sense;
pub use sense::{Contact, HitKind, Perception, RangeRay, SenseConfig, SenseHit};
mod walk;
use crate::{
    clip::Channel,
    gameplay::{Writes, ZoneState},
    logic::{Brain, Logic, Signals},
    physics::{Link, Physics},
    *,
};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use kestrel_ecs::{Entity, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub use walk::{WalkCamera, WalkState};

pub const HZ: u32 = 60;
pub const DT: f32 = 1. / HZ as f32;

/// Read-only Rust script diagnostics. Values describe the last committed
/// state, even when an invocation failed. No guest memory or binary is exposed.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ScriptSnapshot<'a> {
    pub id: NodeId,
    pub last_tick: Option<u32>,
    pub params: &'a [f32; 8],
    pub state: &'a [f32; 32],
    pub fuel_used: Option<u64>,
    pub fuel_budget: u64,
    pub fault: Option<&'a str>,
}

/// World-space X/Y for 2D and X/Z for 3D. A held action boosts movement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    pub axis: Vec2,
    pub action: bool,
    pub target: Option<Vec2>,
    /// Camera deltas in degrees. Positive values turn right and down.
    #[serde(skip_serializing_if = "no_look")]
    pub look: Vec2,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub jump: bool,
}
fn no_look(v: &Vec2) -> bool {
    *v == Vec2::ZERO
}
impl Controls {
    pub(crate) fn valid(self) -> bool {
        self.axis.is_finite()
            && self.target.is_none_or(|v| v.is_finite())
            && self.look.is_finite()
            && self.look.abs().max_element() <= 3600.
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cue {
    Pickup(Vec3),
    Hurt(Vec3),
    Complete,
    Failed,
    Enter(Vec3),
    Leave(Vec3),
    Activate(Vec3),
    Ping(Vec3),
}

#[derive(Clone, Debug)]
pub struct Object {
    pub id: NodeId,
    pub parent: Option<Entity>,
    pub origin: Vec3,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub model: Mat4,
    pub previous: Mat4,
    pub mesh: Option<MeshStyle>,
    pub sprite: Option<SpriteStyle>,
    pub light: Option<Lamp>,
    pub ground: Option<Ground>,
    pub asset: Option<std::sync::Arc<Asset>>,
    pub material: Option<std::sync::Arc<crate::Surface>>,
    pub animator: Option<Animator>,
    pub sheet: Option<SpriteSheet>,
    pub visible: bool,
    pub tint: Vec3,
    pub collected: bool,
    pub trigger: Option<Trigger>,
    pub receiver: Option<Receiver>,
    zone: ZoneState,
    enabled: bool,
    animated: bool,
}
impl Object {
    /// Interpolate translation without distorting the object's orthogonal axes.
    pub fn interpolated(&self, alpha: f32) -> Mat4 {
        let mut m = self.model;
        m.w_axis = self.previous.w_axis.lerp(m.w_axis, alpha.clamp(0., 1.));
        m
    }
    pub fn center(&self) -> Vec3 {
        self.model.w_axis.truncate()
    }
}

pub struct Simulation {
    pub environment: Environment,
    pub tick: u64,
    pub score: u32,
    pub total: u32,
    pub collected: u32,
    pub hits: u32,
    pub objective: Objective,
    pub labels: Vec<(NodeId, Label)>,
    end: Option<(u64, bool)>,
    zones: Vec<Entity>,
    receivers: bool,
    latched: u32,
    held: u32,
    pub cues: Vec<Cue>,
    cue_sources: Vec<Option<NodeId>>,
    pub sounds: Vec<(NodeId, SoundSource)>,
    pub board: Option<Board>,
    pub terrain: Option<TerrainLayer>,
    /// Authoring instructions only. Headless planners need no visual particles.
    pub emitters: Vec<(NodeId, ParticleStyle)>,
    physics: Physics,
    ecs: World,
    lookup: BTreeMap<NodeId, Entity>,
    entities: Vec<Entity>,
    animated_entities: Vec<Entity>,
    player: Option<Entity>,
    pub platform: Option<PlatformState>,
    pub walk: Option<WalkState>,
    blockers: crate::obstacles::Obstacles,
    immunity: u32,
}
impl Simulation {
    /// Materialize typed components once. Ticking does not parse JSON or traverse
    /// editor history. Preorder ensures parents are resolved before children.
    pub fn new(scene: &Scene) -> Result<Self> {
        Self::instantiate(scene, &Prepared::compile(scene, None)?)
    }
    pub(crate) fn instantiate(scene: &Scene, prepared: &Prepared) -> Result<Self> {
        let mut environments = scene.with_component("world");
        let env = if let Some(n) = environments.next() {
            read::<Environment>(n, "world")?.unwrap()
        } else {
            Environment::default()
        };
        require(
            environments.next().is_none(),
            "only one world component is allowed",
        )?;
        env.validate()?;
        let mut objectives = scene.with_component("objective");
        let objective = match objectives.next() {
            Some(n) => read::<Objective>(n, "objective")?.unwrap(),
            None => Objective::default(),
        };
        require(objectives.next().is_none(), "only one objective is allowed")?;
        objective.validate()?;
        let mut sim = Self {
            environment: env,
            tick: 0,
            score: 0,
            total: 0,
            collected: 0,
            hits: 0,
            objective,
            labels: Vec::new(),
            end: None,
            zones: Vec::new(),
            receivers: false,
            latched: 0,
            held: 0,
            cues: Vec::new(),
            cue_sources: Vec::new(),
            sounds: Vec::new(),
            board: None,
            terrain: None,
            emitters: Vec::new(),
            physics: Physics::new(env),
            ecs: World::new(),
            lookup: BTreeMap::new(),
            entities: Vec::with_capacity(scene.len()),
            animated_entities: Vec::new(),
            player: None,
            platform: None,
            walk: None,
            blockers: crate::obstacles::Obstacles::new(),
            immunity: 0,
        };
        sim.ecs.reserve_entities(scene.len());
        sim.ecs.reserve::<Object>(scene.len());
        let mut stack: Vec<_> = scene.roots().rev().map(|n| (n, 0)).collect();
        while let Some((n, depth)) = stack.pop() {
            require(depth < 128, "project hierarchy exceeds 128 levels")?;
            sim.spawn(scene, n, prepared)
                .map_err(|e| Error(format!("node {} ({}): {}", n.id, n.name, e)))?;
            stack.extend(scene.children(n.id).rev().map(|v| (v, depth + 1)));
        }
        if sim.receivers {
            sim.refresh_visibility();
        }
        if sim.objects().any(|o| o.ground.is_some()) {
            require(
                sim.terrain.is_some(),
                "ground components require a terrain node",
            )?;
            sim.update_transforms();
            sim.reset_interpolation();
        }
        if let Some(config) = sim.controller().copied()
            && config.movement == Movement::Platform
        {
            require(
                env.is_2d() && env.gravity > 0.,
                "platform movement needs a 2D world with positive gravity",
            )?;
            require(
                sim.blockers.empty(),
                "platform movement collides with tiles. Remove blockers",
            )?;
            let pos = sim.player().unwrap().center().truncate();
            let b = config.bounds;
            require(
                pos.x >= b.x && pos.x <= b.z && pos.y >= b.y && pos.y <= b.w,
                "platform player starts outside its bounds",
            )?;
            sim.platform = Some(PlatformState::start(pos, config, sim.board.as_ref())?);
        }
        if let Some(config) = sim.controller().copied()
            && config.movement == Movement::Walk
        {
            sim.start_walking(config)?;
        }
        if let Some(board) = &sim.board
            && board.visible
        {
            if let (Some(p), Some(controller)) = (sim.player(), sim.controller()) {
                require(
                    !board.overlaps(env.planar(p.center()), controller.radius),
                    "the player starts inside a solid tile",
                )?;
            }
            sim.physics.add_tiles(board)?;
            sim.blockers.add_tiles(board)?;
        }
        Ok(sim)
    }

    fn spawn(&mut self, scene: &Scene, n: &Node, prepared: &Prepared) -> Result<()> {
        let env = self.environment;
        let mesh = read::<MeshStyle>(n, "mesh")?;
        let sprite = read::<SpriteStyle>(n, "sprite")?;
        let light = read::<Lamp>(n, "light")?;
        if let Some(sound) = read::<SoundSource>(n, "audio")? {
            sound.validate(n)?;
            require(self.sounds.len() < 64, "maximum 64 audio sources")?;
            self.sounds.push((n.id, sound));
        }
        if let Some(style) = read::<ParticleStyle>(n, "particles")? {
            require(self.emitters.len() < 64, "maximum 64 particle emitters")?;
            let allocated = self
                .emitters
                .iter()
                .map(|(_, e)| e.capacity())
                .sum::<usize>();
            require(
                allocated + style.capacity() <= 16384,
                "project exceeds 16384 particle slots",
            )?;
            self.emitters.push((n.id, style));
        }
        let trigger = read::<Trigger>(n, "trigger")?;
        if let Some(t) = trigger {
            require(self.zones.len() < 256, "maximum 256 triggers")?;
            t.validate()?;
        }
        let receiver = read::<Receiver>(n, "receiver")?;
        if let Some(r) = receiver {
            require(
                (1..=32).contains(&r.channel),
                "receiver channel must be 1..32",
            )?;
            require(
                !["terrain", "tiles", "player", "body"]
                    .iter()
                    .any(|key| n.components.contains_key(*key)),
                "receivers cannot control terrain, tiles, players or rigid bodies",
            )?;
            self.receivers = true;
        }
        if let Some(label) = read::<Label>(n, "label")? {
            require(self.labels.len() < 64, "maximum 64 labels")?;
            label.validate()?;
            self.labels.push((n.id, label));
        }
        let ground = read::<Ground>(n, "ground")?;
        let asset = prepared.assets.get(&n.id).cloned();
        let material = prepared.materials.get(&n.id).cloned();
        if material.is_some() {
            require(
                !env.is_2d()
                    && (mesh.is_some()
                        || asset
                            .as_ref()
                            .is_some_and(|a| matches!(a.format.as_str(), "obj" | "gltf" | "glb"))),
                "a material requires a 3D mesh or model",
            )?;
        }
        let animator = read::<Animator>(n, "animator")?;
        let sheet = read::<SpriteSheet>(n, "sheet")?;
        if let Some(a) = animator {
            require(
                asset
                    .as_ref()
                    .is_some_and(|a| matches!(a.format.as_str(), "gltf" | "glb")),
                "an animator requires a glTF model",
            )?;
            a.validate()?;
        }
        if let Some(s) = sheet {
            require(
                env.is_2d() && asset.is_some() && sprite.is_some(),
                "a sprite sheet requires an imported image",
            )?;
            s.validate()?;
        }
        let motion = read::<Motion>(n, "motion")?;
        let animation = read::<Animation>(n, "animation")?;
        let script = prepared.scripts.get(&n.id);
        let player = read::<Player>(n, "player")?;
        let agent = read::<Agent>(n, "agent")?;
        let body = read::<RigidBody>(n, "body")?;
        let pickup = read::<Pickup>(n, "pickup")?;
        let hazard = read::<Hazard>(n, "hazard")?;
        let blocker = read::<Blocker>(n, "blocker")?;
        let model = scene.world_transform(n.id).unwrap();
        let visible = scene.is_visible(n.id);
        let parent = n.parent.map(|p| self.lookup[&p]);
        let animated = ground.is_some()
            || motion.is_some()
            || animation.is_some()
            || script.is_some()
            || player.is_some()
            || agent.is_some()
            || body.is_some()
            || parent.is_some_and(|p| self.ecs.get::<Object>(p).unwrap().animated);
        require(n.name.len() <= 512, "name exceeds 512 bytes")?;
        if ground.is_some() {
            require(
                !env.is_2d() && n.parent.is_none() && body.is_none(),
                "ground alignment requires a 3D root without a rigid body",
            )?;
        }
        if let Some(layer) = prepared.terrain.as_ref().filter(|l| l.id == n.id) {
            require(
                !env.is_2d() && self.terrain.is_none(),
                "a 3D scene supports one editable terrain",
            )?;
            require(
                n.parent.is_none()
                    && !animated
                    && n.scale == Vec3::ONE
                    && n.rotation == Quat::IDENTITY
                    && mesh.is_none()
                    && asset.is_none(),
                "terrain needs a static root with unit scale, no rotation or other mesh",
            )?;
            self.terrain = Some(layer.clone());
        }
        if let Some(layer) = read::<TileLayer>(n, "tiles")? {
            require(
                env.is_2d() && self.board.is_none(),
                "a 2D scene supports one editable tile layer",
            )?;
            require(
                n.parent.is_none()
                    && !animated
                    && n.scale == Vec3::ONE
                    && n.rotation == Quat::IDENTITY,
                "tile layers need a static root at unit scale. Change tile_size to resize",
            )?;
            self.board = Some(Board::new(n, layer)?);
        }
        require(
            n.scale.abs().min_element() >= 0.0001
                && n.scale.abs().max_element() <= 1e4
                && n.translation.abs().max_element() <= 1e5
                && model.inverse().is_finite()
                && model.determinant().is_finite()
                && model.determinant().abs() >= 1e-12,
            "invalid transform or extreme scale",
        )?;
        if let Some(style) = mesh {
            style.validate()?;
        }
        if let Some(style) = sprite {
            require(
                (0.0..=1.).contains(&style.opacity),
                "opacity must be in 0..1",
            )?;
        }
        if let Some(l) = light {
            require(
                (0.001..=1e4).contains(&l.range) && (0.0..=1e5).contains(&l.intensity),
                "invalid light",
            )?;
        }
        if let Some(a) = &asset {
            let image = matches!(a.format.as_str(), "png" | "jpg" | "jpeg");
            require(
                image == env.is_2d() && (!image || sprite.is_some()),
                "image assets require a 2D sprite and model assets require a 3D scene",
            )?;
            require(
                matches!(
                    a.format.as_str(),
                    "obj" | "glb" | "gltf" | "png" | "jpg" | "jpeg"
                ) && !a.data.is_empty()
                    && a.data.len() <= 12 * 1024 * 1024,
                "unsupported or empty asset",
            )?;
        }
        require(
            [player.is_some(), agent.is_some(), body.is_some()]
                .iter()
                .filter(|&&b| b)
                .count()
                <= 1,
            "choose one of player, agent or body",
        )?;
        if body.is_some() || player.is_some() || agent.is_some() {
            require(
                n.parent.is_none() && motion.is_none() && script.is_none() && animation.is_none(),
                "controlled nodes require a root transform without motion, animation or script",
            )?;
        }
        let id = self.ecs.spawn();
        self.entities.push(id);
        if trigger.is_some() {
            self.zones.push(id);
        }
        if animated {
            self.animated_entities.push(id);
        }
        self.lookup.insert(n.id, id);
        self.ecs
            .insert(
                id,
                Object {
                    id: n.id,
                    parent,
                    origin: n.translation,
                    position: n.translation,
                    rotation: n.rotation,
                    scale: n.scale,
                    model,
                    previous: model,
                    mesh,
                    sprite,
                    light,
                    ground,
                    asset,
                    material,
                    animator,
                    sheet,
                    visible,
                    tint: Vec3::ONE,
                    collected: false,
                    trigger,
                    receiver,
                    zone: ZoneState::default(),
                    enabled: n.visible,
                    animated,
                },
            )
            .unwrap();
        if let Some(clip) = animation {
            require(
                motion.is_none() && script.is_none(),
                "a transform clip cannot share a node with motion or script",
            )?;
            self.ecs.insert(id, clip.compile(n)?).unwrap();
        }
        if let Some(m) = motion {
            require(
                m.spin.is_finite()
                    && m.spin.abs().max_element() <= 1e4
                    && m.bob.abs() <= 1e4
                    && m.rate.abs() <= 1e4
                    && m.phase.abs() <= 1e6,
                "motion out of range",
            )?;
            self.ecs.insert(id, m).unwrap();
        }
        if let Some(s) = script {
            self.ecs.insert(id, Logic::new(s)?).unwrap();
        }
        if let Some(p) = player {
            require(self.player.is_none(), "only one player is allowed")?;
            require(
                (0.0..=1000.).contains(&p.speed)
                    && (0.01..=1000.).contains(&p.jump_speed)
                    && (0.01..=10000.).contains(&p.acceleration)
                    && (0.01..=1000.).contains(&p.fall_speed)
                    && valid_radius(p.radius)
                    && p.bounds.is_finite()
                    && p.bounds.x < p.bounds.z
                    && p.bounds.y < p.bounds.w
                    && p.bounds.abs().max_element() <= 1e5,
                "invalid player bounds or speed",
            )?;
            self.player = Some(id);
            self.ecs.insert(id, p).unwrap();
        }
        if let Some(a) = agent {
            require(
                (0.0..=1000.).contains(&a.speed)
                    && valid_radius(a.radius)
                    && (0.0..=1e4).contains(&a.distance),
                "invalid agent settings",
            )?;
            self.ecs.insert(id, Brain::new(a)).unwrap();
        }
        if let Some(p) = pickup {
            require(valid_radius(p.radius), "invalid pickup radius")?;
            self.ecs.insert(id, p).unwrap();
            if visible {
                self.total += 1;
            }
        }
        if let Some(h) = hazard {
            require(valid_radius(h.radius), "invalid hazard radius")?;
            self.ecs.insert(id, h).unwrap();
        }
        if let Some(b) = blocker {
            require(
                !animated && valid_radius(b.radius),
                "blockers must be static and have a positive radius",
            )?;
            self.blockers
                .insert(id, n.id, env.planar(model.w_axis.truncate()), b, visible)?;
        }
        if let Some(b) = body {
            let link = self.physics.insert(n, b)?;
            if visible {
                self.ecs.insert(id, link).unwrap();
            } else {
                self.physics.hide(link);
            }
        }
        Ok(())
    }

    pub fn objects(&self) -> impl ExactSizeIterator<Item = &Object> {
        self.ecs.query::<Object>().map(|(_, o)| o)
    }
    pub fn pickups(&self) -> impl Iterator<Item = &Object> {
        self.ecs
            .query2::<Object, Pickup>()
            .filter_map(|(_, o, _)| o.visible.then_some(o))
    }
    pub(crate) fn pickup_targets(&self) -> impl Iterator<Item = (NodeId, Vec2, f32)> {
        self.ecs.query2::<Object, Pickup>().filter_map(|(_, o, p)| {
            o.visible
                .then_some((o.id, self.environment.planar(o.center()), p.radius))
        })
    }
    pub(crate) fn probe_scripts(&mut self) -> Result<()> {
        let signals = self.script_inputs(Controls::default(), DT);
        self.ecs
            .for_each_mut_mut::<Object, Logic>(|_, o, script| {
                script.run(o, &signals, &mut Writes::default());
            })
            .unwrap();
        if let Some((id, msg)) = self.faults().next() {
            return Err(Error(format!("node {id}: {msg}")));
        }
        Ok(())
    }
    pub fn object(&self, id: NodeId) -> Option<&Object> {
        self.ecs.get(*self.lookup.get(&id)?)
    }
    pub fn player(&self) -> Option<&Object> {
        self.ecs.get(self.player?)
    }
    pub fn controller(&self) -> Option<&Player> {
        self.ecs.get(self.player?)
    }
    pub fn blockers(&self) -> &[Obstacle] {
        &self.blockers.active
    }
    /// The node responsible for each cue this tick. Scene completion is global.
    pub fn events(&self) -> impl Iterator<Item = (Option<NodeId>, Cue)> + '_ {
        self.cue_sources
            .iter()
            .copied()
            .zip(self.cues.iter().copied())
    }
    pub fn decisions(&self) -> impl Iterator<Item = (NodeId, &'static str)> {
        self.ecs
            .query2::<Object, Brain>()
            .map(|(_, o, b)| (o.id, b.decision))
    }
    pub fn physics_stats(&self) -> crate::PhysicsStats {
        self.physics.stats()
    }
    pub fn faults(&self) -> impl Iterator<Item = (NodeId, &str)> {
        self.ecs
            .query2::<Object, Logic>()
            .filter_map(|(_, o, l)| Some((o.id, l.fault.as_deref()?)))
    }
    /// Inspect a script without stepping or executing guest code.
    pub fn script_snapshot(&self, id: NodeId) -> Option<ScriptSnapshot<'_>> {
        let logic = self.ecs.get::<Logic>(*self.lookup.get(&id)?)?;
        Some(ScriptSnapshot {
            id,
            last_tick: logic.last_tick,
            params: &logic.params,
            state: logic.vm.state(),
            fuel_used: logic.last_tick.map(|_| logic.vm.consumed_fuel()),
            fuel_budget: kestrel_script::FUEL,
            fault: logic.fault.as_deref(),
        })
    }
    /// Read a persistent Rust script state slot. Slots are numbered 0 through 31.
    pub fn script_state(&self, id: NodeId, slot: usize) -> Option<f32> {
        self.ecs
            .get::<Logic>(*self.lookup.get(&id)?)?
            .vm
            .state()
            .get(slot)
            .copied()
    }
    pub fn impulse(&mut self, id: NodeId, impulse: Vec3) -> Result<()> {
        let link = self
            .lookup
            .get(&id)
            .and_then(|e| self.ecs.get::<Link>(*e))
            .ok_or_else(|| Error("node has no active body".into()))?;
        self.physics.impulse(*link, impulse)
    }
    pub(crate) fn migrate_scripts(&mut self, old: &Self) {
        for (_, script, o) in self.ecs.query2_mut::<Logic, Object>().unwrap() {
            if let Some(previous) = old.lookup.get(&o.id).and_then(|e| old.ecs.get::<Logic>(*e)) {
                script.vm.inherit(&previous.vm);
            }
        }
    }
    pub(crate) fn install_scripts(&mut self, mut other: Self) {
        for (id, e) in &self.lookup {
            let new = other.lookup[id];
            self.ecs.get_mut::<Object>(*e).unwrap().animated =
                other.ecs.get::<Object>(new).unwrap().animated;
            if let Some(script) = other.ecs.remove::<Logic>(new) {
                self.ecs.insert(*e, script).unwrap();
            }
        }
        self.animated_entities.clear();
        self.animated_entities.extend(
            self.entities
                .iter()
                .copied()
                .filter(|e| self.ecs.get::<Object>(*e).unwrap().animated),
        );
    }

    /// Preview authored animation tracks at a frame without advancing physics,
    /// gameplay, time or scripts. None restores the authored rest pose.
    pub fn seek_animation(&mut self, frame: Option<u32>) {
        for (_, o, channel) in self.ecs.query2_mut::<Object, Channel>().unwrap() {
            let t = channel.sample(frame);
            (o.position, o.rotation, o.scale) = (t.translation, t.rotation, t.scale);
        }
        self.update_transforms();
        self.reset_interpolation();
    }

    fn reset_interpolation(&mut self) {
        for &e in &self.animated_entities {
            let o = self.ecs.get_mut::<Object>(e).unwrap();
            o.previous = o.model;
        }
    }

    /// Advance one 60 Hz tick. Script faults disable that script alone.
    pub fn step(&mut self, controls: Controls) -> Result<()> {
        require(controls.valid(), "invalid input or look delta")?;
        self.cues.clear();
        self.cue_sources.clear();
        self.physics.step()?;
        self.tick = self.tick.saturating_add(1);
        let time = self.tick as f32 * DT;
        let env = self.environment;
        for (_, o, link) in self.ecs.query2_mut::<Object, Link>().unwrap() {
            self.physics.sync(*link, &mut o.position, &mut o.rotation);
        }
        for (_, o, channel) in self.ecs.query2_mut::<Object, Channel>().unwrap() {
            let t = channel.at(self.tick);
            (o.position, o.rotation, o.scale) = (t.translation, t.rotation, t.scale);
        }
        for (_, o, m) in self.ecs.query2_mut::<Object, Motion>().unwrap() {
            if !o.visible {
                continue;
            }
            let angles = m.spin * DT;
            o.rotation = (o.rotation
                * Quat::from_euler(EulerRot::XYZ, angles.x, angles.y, angles.z))
            .normalize();
            if m.bob != 0. {
                o.position.y = o.origin.y + m.bob * (time * m.rate + m.phase).sin();
            }
        }
        let signals = self.script_inputs(controls, time);
        let mut writes = Writes::default();
        let cues = &mut self.cues;
        let sources = &mut self.cue_sources;
        self.ecs
            .for_each_mut_mut::<Object, Logic>(|_, o, script| {
                if o.visible && script.run(o, &signals, &mut writes) {
                    cues.push(Cue::Ping(o.center()));
                    sources.push(Some(o.id));
                }
            })
            .unwrap();
        let player = if let Some(entity) = self.player
            && self.walk.is_some()
        {
            self.walk_tick(entity, *self.controller().unwrap(), controls)?
        } else {
            self.move_player(controls)
        };
        self.ecs
            .for_each_mut_mut::<Object, Brain>(|_, o, b| {
                if !o.visible {
                    return;
                }
                let v = b.velocity(
                    env.planar(o.position),
                    env.planar(o.origin),
                    player.map(|p| p.0),
                    time,
                );
                o.position += env.lift(v) * DT;
                if v.length_squared() > 1e-6 {
                    o.rotation = facing(env, v);
                }
            })
            .unwrap();
        self.update_transforms();
        if !self.ended() {
            let previous_count = self.collected;
            if let Some((p, r)) = player {
                self.interact(p, r);
            }
            self.process_zones(
                player,
                controls.action,
                writes,
                previous_count != self.collected,
            );
            self.resolve_objective();
        }
        Ok(())
    }
    fn move_player(&mut self, controls: Controls) -> Option<(Vec2, f32)> {
        let entity = self.player?;
        let config = *self.ecs.get::<Player>(entity)?;
        let env = self.environment;
        let o = self.ecs.get_mut::<Object>(entity)?;
        if !o.visible {
            return None;
        }
        let p = env.planar(o.position);
        if let Some(state) = &mut self.platform {
            let next = state.advance(p, controls, config, env.gravity, self.board.as_ref());
            o.position = next.extend(o.position.z);
            if config.face_direction && state.velocity.x.abs() > 0.1 {
                o.scale.x = o.scale.x.abs().copysign(state.velocity.x);
            }
            return Some((next, config.radius));
        }
        let speed = config.speed * if controls.action { 1.65 } else { 1. };
        let mut delta = controls.axis.clamp_length_max(1.) * speed * DT;
        if let Some(target) = controls.target
            && controls.axis.length_squared() < 1e-5
        {
            delta = (target - p).clamp_length_max(speed * DT);
        }
        let b = config.bounds;
        let clamp = |pos: Vec2| pos.clamp(Vec2::new(b.x, b.y), Vec2::new(b.z, b.w));
        let delta = clamp(p + delta) - p;
        let next = if !self.blockers.empty() {
            self.blockers.slide(p, delta, config.radius)
        } else if let Some(map) = &self.board
            && map.visible
        {
            map.slide(p, delta, config.radius)
        } else {
            p + delta
        };
        let next = clamp(next);
        o.position += env.lift(next - p);
        if config.face_direction && delta.length_squared() > 1e-8 {
            o.rotation = facing(env, delta);
        }
        Some((next, config.radius))
    }
    fn update_transforms(&mut self) {
        for &e in &self.animated_entities {
            let o = self.ecs.get::<Object>(e).unwrap();
            let parent = o.parent.map(|id| self.ecs.get::<Object>(id).unwrap());
            let visible = o.enabled
                && !o.collected
                && parent.is_none_or(|v| v.visible)
                && o.receiver.is_none_or(|r| r.enabled(self.active()));
            let parent_model = parent.map_or(Mat4::IDENTITY, |p| p.model);
            let o = self.ecs.get_mut::<Object>(e).unwrap();
            o.visible = visible;
            o.previous = o.model;
            o.model = parent_model
                * Mat4::from_scale_rotation_translation(o.scale, o.rotation, o.position);
            if let (Some(terrain), Some(ground)) = (&self.terrain, o.ground) {
                o.model = terrain.snap(o.model, ground);
            }
        }
    }
    fn interact(&mut self, p: Vec2, r: f32) {
        let env = self.environment;
        let span = self.walk_span();
        for (_, o, item) in self.ecs.query2_mut::<Object, Pickup>().unwrap() {
            if o.visible && walk::overlap(span, env, p, r, o.center(), item.radius) {
                o.collected = true;
                self.score = self.score.saturating_add(item.value);
                self.collected += 1;
                self.cues.push(Cue::Pickup(o.center()));
                self.cue_sources.push(Some(o.id));
            }
        }
        self.immunity = self.immunity.saturating_sub(1);
        if self.immunity > 0 {
            return;
        }
        for (_, o, h) in self.ecs.query2::<Object, Hazard>() {
            if o.visible && walk::overlap(span, env, p, r, o.center(), h.radius) {
                self.score = self.score.saturating_sub(h.penalty);
                self.hits = self.hits.saturating_add(1);
                self.immunity = HZ;
                self.cues.push(Cue::Hurt(o.center()));
                self.cue_sources.push(Some(o.id));
                break;
            }
        }
    }
}
fn valid_radius(r: f32) -> bool {
    (0.0001..=1e4).contains(&r)
}
fn facing(env: Environment, d: Vec2) -> Quat {
    if env.is_2d() {
        Quat::from_rotation_z(d.y.atan2(d.x))
    } else {
        Quat::from_rotation_y(d.x.atan2(d.y))
    }
}

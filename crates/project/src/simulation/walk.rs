//! Walking and view state belong to the fixed-step simulation so headless
//! rollouts and human recordings agree, including respawns and jumps.
use super::*;
use glam::{Vec3Swizzles, vec2, vec3};
use kestrel_physics3d::{CharacterController, QueryFilter};

#[derive(Debug, Clone, Copy)]
pub struct WalkState {
    pub velocity: Vec3,
    pub grounded: bool,
    /// Rightward and downward camera angles in degrees.
    pub yaw: f32,
    pub pitch: f32,
    coyote: u8,
    buffered: u8,
    held: bool,
    spawn: Vec3,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct WalkCamera {
    pub eye: Vec3,
    pub forward: Vec3,
    pub fov: f32,
    pub first_person: bool,
}

fn filter() -> QueryFilter {
    QueryFilter {
        include_sensors: false,
        ..Default::default()
    }
}

impl Player {
    pub fn character(self) -> CharacterController {
        CharacterController {
            radius: self.radius,
            height: self.height,
            step_height: self.step_height,
            snap: self.ground_snap,
            max_slope: self.max_slope.to_radians(),
        }
    }
}

impl WalkState {
    pub fn forward(self) -> Vec3 {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        vec3(sy * cp, -sp, -cy * cp)
    }
    fn turn(&mut self, input: Controls, at: Vec2) {
        self.yaw += input.look.x;
        self.pitch = (self.pitch + input.look.y).clamp(-87., 87.);
        if let Some(target) = input.target
            && input.look == Vec2::ZERO
            && input.axis == Vec2::ZERO
        {
            let d = target - at;
            if d.length_squared() > 1e-5 {
                let target = d.x.atan2(-d.y).to_degrees();
                let angle = (target - self.yaw + 180.).rem_euclid(360.) - 180.;
                self.yaw += angle.clamp(-6., 6.);
            }
        }
        self.yaw = (self.yaw + 180.).rem_euclid(360.) - 180.;
    }

    fn desired(&mut self, p: Player, input: Controls, at: Vec2, gravity: f32) -> Vec3 {
        self.turn(input, at);
        if self.grounded {
            self.coyote = 6;
        } else {
            self.coyote = self.coyote.saturating_sub(1);
        }
        if input.jump && !self.held {
            self.buffered = 6;
        } else {
            self.buffered = self.buffered.saturating_sub(1);
        }
        if self.coyote > 0 && self.buffered > 0 {
            self.velocity.y = p.jump_speed;
            self.coyote = 0;
            self.buffered = 0;
            self.grounded = false;
        } else if !input.jump && self.held && self.velocity.y > 0. {
            self.velocity.y *= 0.52;
        }
        self.held = input.jump;
        self.velocity.y = (self.velocity.y - gravity * DT).max(-p.fall_speed);
        let speed = p.speed * if input.action { 1.55 } else { 1. };
        let xz = if let Some(target) = input.target
            && input.axis.length_squared() < 1e-6
        {
            // Waypoints are positions, so the final fractional step must land
            // exactly on them even when only a single tick remains.
            (target - at).clamp_length_max(speed * DT)
        } else {
            let v = self.velocity.xz();
            let desired = input.axis.clamp_length_max(1.) * speed;
            let accel = p.acceleration * if self.grounded { 1. } else { 0.46 };
            (v + (desired - v).clamp_length_max(accel * DT)) * DT
        };
        let b = p.bounds;
        let xz = (at + xz).clamp(vec2(b.x, b.y), vec2(b.z, b.w)) - at;
        vec3(xz.x, self.velocity.y * DT, xz.y)
    }
}

pub(super) fn overlap(
    span: Option<(f32, f32)>,
    env: Environment,
    p: Vec2,
    r: f32,
    at: Vec3,
    other: f32,
) -> bool {
    let dy = span.map_or(0., |(lo, hi)| at.y - at.y.clamp(lo, hi.max(lo)));
    p.distance_squared(env.planar(at)) + dy * dy <= (r + other).powi(2)
}

impl Simulation {
    /// Single-layer navigation. Probe fixed geometry near the spawn floor,
    /// check clearance above an allowed riser and forbid crossing ledges.
    /// Dynamic obstacles remain live during execution.
    pub(crate) fn bake_walk(
        &self,
        grid: &mut kestrel_nav::Grid,
        min: Vec2,
        unit: f32,
    ) -> Result<()> {
        let state = self.walk.unwrap();
        let p = *self.controller().unwrap();
        let size = grid.size();
        let index = self.physics.three.static_index(filter());
        let terrain = self.terrain.as_ref().filter(|t| t.visible);
        let mut heights = Vec::with_capacity((size.x * size.y) as usize);
        let limit = p.max_slope.to_radians().cos();
        let mut walkable = 0;
        let floor_at = |xz: Vec2| -> Option<f32> {
            let ground = terrain.and_then(|t| {
                t.field
                    .sample(xz - t.translation.xz())
                    .map(|s| (s.height + t.translation.y, s.normal))
            });
            let reference = ground.map_or(state.spawn.y, |(y, _)| y);
            let origin = vec3(xz.x, reference + p.height * 0.96, xz.y);
            let surface = index.raycast(origin, Vec3::NEG_Y, p.height * 3.);
            let (y, normal) = match (surface, ground) {
                (Some(h), Some(g)) if h.point.y < g.0 => g,
                (Some(h), _) if h.distance <= 0.0001 => return None,
                (Some(h), _) => (h.point.y, h.normal),
                (None, g) => g?,
            };
            if normal.y < limit || y <= p.respawn_y {
                return None;
            }
            let bottom = (p.step_height + 0.012).min(p.height * 0.55);
            let half = (p.height - bottom) * 0.5;
            let radius = (p.radius + unit * 0.72).min(half);
            let capsule = kestrel_physics3d::Capsule {
                center: vec3(xz.x, y + bottom + half, xz.y),
                arm: Vec3::Y * (half - radius),
                radius,
            };
            (!index.overlaps_capsule(capsule)).then_some(y)
        };
        for y in 0..size.y {
            for x in 0..size.x {
                let cell = glam::uvec2(x, y);
                let point = min + cell.as_vec2() * unit;
                if let Some(h) = floor_at(point) {
                    heights.push(h);
                    walkable += 1;
                } else {
                    heights.push(0.);
                    grid.set_blocked(cell, true)
                        .map_err(|e| Error(e.to_string()))?;
                }
            }
        }
        require(
            walkable > 0,
            "walking navigation needs a floor or terrain within reach of spawn",
        )?;
        grid.set_heights(
            &heights,
            p.step_height
                .max(unit * p.max_slope.to_radians().tan().min(2.))
                + 0.001,
        )
        .map_err(|e| Error(e.to_string()))
    }

    pub(super) fn walk_span(&self) -> Option<(f32, f32)> {
        self.walk?;
        let p = self.controller()?;
        let y = self.player()?.center().y;
        Some((y + p.radius, y + p.height - p.radius))
    }
    pub(super) fn start_walking(&mut self, p: Player) -> Result<()> {
        let env = self.environment;
        require(
            !env.is_2d() && env.gravity > 0.,
            "walk movement needs positive gravity in a 3D world",
        )?;
        let player = self.player().unwrap();
        require(
            player.ground.is_none(),
            "walking follows terrain directly. Remove ground from the player",
        )?;
        let at = player.center();
        let b = p.bounds;
        require(
            at.x >= b.x && at.x <= b.z && at.z >= b.y && at.z <= b.w,
            "walking player starts outside its bounds",
        )?;
        let controller = p.character();
        require(
            controller.validate().is_ok()
                && p.height <= 100.
                && (0.01..=p.height).contains(&p.eye_height)
                && (25.0..=120.).contains(&p.view_fov)
                && (0.0..=80.).contains(&p.view_distance)
                && (-87.0..=87.).contains(&p.view_pitch)
                && p.view_yaw.abs() <= 36000.
                && p.respawn_y.abs() <= 1e5
                && at.y > p.respawn_y,
            "invalid walking capsule, camera or respawn height",
        )?;
        let mut spawn = at;
        if let Some(t) = self.terrain.as_ref().filter(|t| t.visible)
            && let Some(floor) = t.height_at(at.xz())
        {
            spawn.y = spawn.y.max(floor);
        }
        let motion = controller
            .slide(&self.physics.three, spawn, Vec3::ZERO, false, filter())
            .map_err(|e| Error(e.to_string()))?;
        require(
            motion.correction.length() < 0.01,
            "walking player intersects a solid body at spawn",
        )?;
        require(
            !self
                .blockers
                .active
                .iter()
                .any(|o| o.overlaps(at.xz(), p.radius)),
            "walking player starts inside a blocker",
        )?;
        let ground = motion.ground.is_some()
            || self
                .terrain
                .as_ref()
                .filter(|t| t.visible)
                .and_then(|t| t.height_at(spawn.xz()))
                .is_some_and(|y| y + 0.001 >= spawn.y);
        self.walk = Some(WalkState {
            velocity: Vec3::ZERO,
            grounded: ground,
            yaw: p.view_yaw,
            pitch: p.view_pitch,
            coyote: 0,
            buffered: 0,
            held: false,
            spawn,
        });
        let obj = self.ecs.get_mut::<Object>(self.player.unwrap()).unwrap();
        obj.position = spawn;
        if p.face_direction {
            obj.rotation = Quat::from_rotation_y(std::f32::consts::PI - p.view_yaw.to_radians());
        }
        self.update_transforms();
        self.reset_interpolation();
        Ok(())
    }

    /// Camera computed from the same character pose used by gameplay.
    /// A sphere cast retracts a trailing camera in front of nearby walls.
    pub fn walk_camera(&self) -> Option<WalkCamera> {
        let state = self.walk?;
        let p = self.controller()?;
        let forward = state.forward();
        let pivot = self.player()?.center() + Vec3::Y * p.eye_height;
        let mut distance = p.view_distance;
        if distance > 0.
            && let Some(h) =
                self.physics
                    .three
                    .sweep_sphere(pivot, 0.11, -forward, distance, filter())
        {
            distance = (h.distance - 0.035).max(0.);
        }
        if distance > 0.
            && let Some(terrain) = self.terrain.as_ref().filter(|t| t.visible)
            && let Some(hit) =
                terrain
                    .field
                    .raycast(pivot - terrain.translation, -forward, distance)
        {
            distance = (pivot.distance(hit.position + terrain.translation) - 0.15).max(0.);
        }
        if distance < p.radius + 0.12 {
            distance = 0.;
        }
        Some(WalkCamera {
            eye: pivot - forward * distance,
            forward,
            fov: p.view_fov,
            first_person: distance == 0.,
        })
    }

    pub(super) fn walk_tick(
        &mut self,
        id: Entity,
        p: Player,
        input: Controls,
    ) -> Result<Option<(Vec2, f32)>> {
        let mut state = self.walk.unwrap();
        let obj = self.ecs.get::<Object>(id).unwrap();
        if !obj.visible {
            return Ok(None);
        }
        let at = obj.position;
        let mut delta = state.desired(p, input, at.xz(), self.environment.gravity);
        if !self.blockers.empty() {
            let d = self.blockers.slide(at.xz(), delta.xz(), p.radius) - at.xz();
            delta.x = d.x;
            delta.z = d.y;
        }
        let terrain = self.terrain.as_ref().filter(|t| t.visible);
        if let Some(t) = terrain {
            let dest = (at + delta).xz();
            if let Some(sample) = t.field.sample(dest - t.translation.xz())
                && sample.normal.y < p.max_slope.to_radians().cos()
                && sample.height + t.translation.y > at.y + 0.0001
            {
                let flat = sample.normal.xz().normalize_or_zero();
                let d = delta.xz() - flat * delta.xz().dot(flat).min(0.);
                delta.x = d.x;
                delta.z = d.y;
            }
        }
        let motion = p
            .character()
            .slide(&self.physics.three, at, delta, state.grounded, filter())
            .map_err(|e| Error(e.to_string()))?;
        let mut next = motion.feet;
        let mut ground = motion.ground.is_some();
        if let Some(t) = terrain
            && let Some(y) = t.height_at(next.xz())
        {
            let snap = if state.grounded && delta.y <= 0. {
                p.ground_snap
            } else {
                0.
            };
            if y > next.y || !ground && next.y <= y + snap {
                next.y = y;
                ground = true;
            }
        }
        state.grounded = ground;
        if ground && state.velocity.y <= 0. || motion.ceiling.is_some() && state.velocity.y > 0. {
            state.velocity.y = 0.;
        }
        state.velocity.x = (next.x - at.x) / DT;
        state.velocity.z = (next.z - at.z) / DT;
        if next.y < p.respawn_y {
            next = state.spawn;
            state.velocity = Vec3::ZERO;
            state.coyote = 0;
            state.buffered = 0;
            state.yaw = p.view_yaw;
            state.pitch = p.view_pitch;
            if !self.ended() {
                self.hits = self.hits.saturating_add(1);
                self.immunity = HZ;
                self.cues.push(Cue::Hurt(next));
                self.cue_sources.push(Some(obj.id));
            }
        }
        self.walk = Some(state);
        let o = self.ecs.get_mut::<Object>(id).unwrap();
        o.position = next;
        if next == state.spawn && (next - at).length_squared() > 1. {
            o.model.w_axis = next.extend(1.);
        }
        if p.face_direction {
            o.rotation = Quat::from_rotation_y(std::f32::consts::PI - state.yaw.to_radians());
        }
        Ok(Some((next.xz(), p.radius)))
    }
}

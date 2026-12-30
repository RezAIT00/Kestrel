//! Bounded, read-only player perception. Gameplay colliders, solid tiles,
//! rigid bodies and terrain provide visibility. Render meshes are irrelevant.
use super::*;
use glam::{IVec2, vec2, vec3};

/// Heading is clockwise from -Y in 2D and -Z in 3D. Positive pitch looks down.
/// A full circle starts at heading. A partial arc includes both endpoints.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SenseConfig {
    pub range: f32,
    pub rays: u16,
    pub fov: f32,
    pub heading: Option<f32>,
    pub pitch: Option<f32>,
    pub origin: Option<Vec3>,
    pub contacts: u8,
    pub visible_only: bool,
}
impl Default for SenseConfig {
    fn default() -> Self {
        Self {
            range: 16.,
            rays: 24,
            fov: 360.,
            heading: None,
            pitch: None,
            origin: None,
            contacts: 12,
            visible_only: false,
        }
    }
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HitKind {
    Blocker,
    Tile,
    Body,
    Terrain,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SenseHit {
    pub id: NodeId,
    pub kind: HitKind,
    pub point: Vec3,
    pub normal: Vec3,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct RangeRay {
    pub heading: f32,
    pub direction: Vec3,
    pub distance: f32,
    pub hit: Option<SenseHit>,
}
/// A contact can be several things at once, such as a moving agent with a
/// hazard component. Bearing is relative to heading in [-180, 180) degrees.
#[derive(Debug, Clone, Serialize)]
pub struct Contact {
    pub id: NodeId,
    pub position: Vec3,
    pub velocity: Vec3,
    pub distance: f32,
    pub bearing: f32,
    pub elevation: f32,
    pub visible: bool,
    pub occluded_by: Option<NodeId>,
    pub pickup: bool,
    pub hazard: bool,
    pub decision: Option<&'static str>,
    pub channel: Option<u8>,
    pub ready: bool,
    pub action: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct Perception {
    pub tick: u64,
    pub plane: &'static str,
    pub origin: Vec3,
    pub heading: f32,
    pub pitch: f32,
    pub range: f32,
    pub fov: f32,
    pub rays: Vec<RangeRay>,
    pub contacts: Vec<Contact>,
    pub truncated: bool,
}

fn wrap(a: f32) -> f32 {
    (a + 180.).rem_euclid(360.) - 180.
}

/// Traverse at most one row or column on each iteration. Clip the ray to the
/// board first so a distant origin never requires walking through empty space.
fn tile_ray(board: &Board, at: Vec2, dir: Vec2, limit: f32) -> Option<(f32, Vec2)> {
    let grid = board.map.grid;
    let base = grid.tile_to_world(board.bounds.min);
    let far = grid.tile_to_world(board.bounds.max + IVec2::ONE);
    let mut start = 0.0_f32;
    let mut end = limit;
    let mut normal = -dir;
    for axis in 0..2 {
        if dir[axis].abs() < 1e-7 {
            if at[axis] < base[axis] || at[axis] >= far[axis] {
                return None;
            }
            continue;
        }
        let a = (base[axis] - at[axis]) / dir[axis];
        let b = (far[axis] - at[axis]) / dir[axis];
        if start < a.min(b) {
            start = a.min(b);
            normal = Vec2::ZERO;
            normal[axis] = -dir[axis].signum();
        }
        end = end.min(a.max(b));
    }
    if start > end {
        return None;
    }
    let point = at + dir * start;
    let mut cell = grid
        .world_to_tile(point)?
        .clamp(board.bounds.min, board.bounds.max);
    let mut step = IVec2::ZERO;
    let mut next = Vec2::splat(f32::INFINITY);
    let mut delta = next;
    for a in 0..2 {
        if dir[a].abs() < 1e-7 {
            continue;
        }
        step[a] = if dir[a] > 0. { 1 } else { -1 };
        let edge = grid.tile_to_world(cell)[a] + if dir[a] > 0. { board.size } else { 0. };
        next[a] = ((edge - at[a]) / dir[a]).max(start);
        delta[a] = board.size / dir[a].abs();
    }
    let mut distance = start;
    while board.bounds.contains(cell) && distance <= end {
        if board.map.layers[0].get(cell).is_some_and(|tile| tile.solid) {
            return Some((distance, normal));
        }
        let axis = usize::from(next.x > next.y);
        distance = next[axis];
        if !distance.is_finite() {
            break;
        }
        normal = Vec2::ZERO;
        normal[axis] = -(step[axis] as f32);
        for i in 0..2 {
            if next[i] <= distance {
                cell[i] += step[i];
                next[i] += delta[i];
            }
        }
    }
    None
}

struct Vision<'a> {
    sim: &'a Simulation,
    origin: Vec3,
    bodies: Option<kestrel_physics3d::QueryIndex>,
    ids: BTreeMap<kestrel_physics3d::BodyId, NodeId>,
}
impl<'a> Vision<'a> {
    fn new(sim: &'a Simulation, origin: Vec3) -> Self {
        let mut ids = BTreeMap::new();
        let bodies = (!sim.environment.is_2d() && sim.physics.stats().bodies > 0).then(|| {
            for (_, o, link) in sim.ecs.query2::<Object, Link>() {
                if let Link::Three(id) = link {
                    ids.insert(*id, o.id);
                }
            }
            sim.physics
                .three
                .query_index(kestrel_physics3d::QueryFilter {
                    include_sensors: false,
                    ..Default::default()
                })
        });
        Self {
            sim,
            origin,
            bodies,
            ids,
        }
    }

    fn trace(&self, dir: Vec3, limit: f32) -> Result<(f32, Option<SenseHit>)> {
        let mut best = limit;
        let mut hit = None;
        let env = self.sim.environment;
        let at = env.planar(self.origin);
        let flat = env.planar(dir);
        let scale = flat.length();
        if scale > 1e-6 {
            let d = flat / scale;
            let board = self.sim.board.as_ref().filter(|b| b.visible);
            for (world, kind) in [
                (Some(self.sim.blockers.world()), HitKind::Blocker),
                (env.is_2d().then_some(&self.sim.physics.two), HitKind::Body),
            ] {
                let Some(world) = world else { continue };
                if world.bodies().len() == 0 || best == 0. {
                    continue;
                }
                if let Some(h) = world
                    .raycast(at, d, best * scale, Default::default())
                    .map_err(|e| Error(e.to_string()))?
                {
                    let id = world.body(h.body).unwrap().user_data as NodeId;
                    let kind = if board.is_some_and(|b| b.id == id) {
                        HitKind::Tile
                    } else {
                        kind
                    };
                    best = h.distance / scale;
                    hit = Some(SenseHit {
                        id,
                        kind,
                        point: self.origin + dir * best,
                        normal: env.lift(h.normal),
                    });
                }
            }
            if best > 0.
                && self.sim.blockers.empty()
                && let Some(b) = board
                && let Some((t, n)) = tile_ray(b, at, d, best * scale)
            {
                best = t / scale;
                hit = Some(SenseHit {
                    id: b.id,
                    kind: HitKind::Tile,
                    point: self.origin + dir * best,
                    normal: env.lift(n),
                });
            }
        }
        if best > 0.
            && let Some(index) = &self.bodies
            && let Some(h) = index.raycast(self.origin, dir, best)
            && let Some(&id) = self.ids.get(&h.body)
        {
            best = h.distance;
            hit = Some(SenseHit {
                id,
                kind: HitKind::Body,
                point: h.point,
                normal: h.normal,
            });
        }
        if best > 0.
            && let Some(t) = self.sim.terrain.as_ref().filter(|t| t.visible)
            && let Some(h) = t.field.raycast(self.origin - t.translation, dir, best)
        {
            best = h.distance;
            hit = Some(SenseHit {
                id: t.id,
                kind: HitKind::Terrain,
                point: h.position + t.translation,
                normal: h.normal,
            });
        }
        Ok((best, hit))
    }
}

impl Simulation {
    /// Scan a snapshot of this tick. No physics step, animation advance, RNG
    /// consumption or writes to script state occur. Up to 64 contacts are tested.
    pub fn sense(&self, config: SenseConfig) -> Result<Perception> {
        let SenseConfig {
            range,
            rays,
            fov,
            heading,
            pitch,
            origin,
            contacts,
            visible_only,
        } = config;
        require(
            (0.01..=512.).contains(&range),
            "sense range must be 0.01..512",
        )?;
        require(
            (1..=128).contains(&rays) && contacts <= 64,
            "sense expects 1..128 rays and 0..64 contacts",
        )?;
        require(
            (0.01..=360.).contains(&fov),
            "horizontal field of view must be 0.01..360 degrees",
        )?;
        let env = self.environment;
        let origin = origin
            .or_else(|| {
                let p = self.player()?.center();
                Some(if self.walk.is_some() {
                    p + Vec3::Y * self.controller()?.eye_height
                } else {
                    p
                })
            })
            .unwrap_or(env.target);
        let heading = heading.unwrap_or_else(|| self.walk.map_or(0., |w| w.yaw));
        let pitch = pitch.unwrap_or_else(|| self.walk.map_or(0., |w| w.pitch));
        require(
            origin.is_finite() && origin.abs().max_element() <= 1e6 && heading.abs() <= 36000.,
            "invalid sensor origin or heading",
        )?;
        require(
            (-90.0..=90.).contains(&pitch) && (!env.is_2d() || pitch == 0.),
            "pitch must be -90..90 degrees and zero for 2D",
        )?;
        let heading = wrap(heading);
        let vis = Vision::new(self, origin);
        let mut scan = Perception {
            tick: self.tick,
            plane: if env.is_2d() { "xy" } else { "xz" },
            origin,
            heading,
            pitch,
            range,
            fov,
            rays: Vec::with_capacity(rays.into()),
            contacts: Vec::new(),
            truncated: false,
        };
        let (sp, cp) = pitch.to_radians().sin_cos();
        for i in 0..rays {
            let offset = if rays == 1 {
                0.
            } else if fov == 360. {
                360. * f32::from(i) / f32::from(rays)
            } else {
                fov * (f32::from(i) / f32::from(rays - 1) - 0.5)
            };
            let yaw = wrap(heading + offset);
            let (s, c) = yaw.to_radians().sin_cos();
            let direction = if env.is_2d() {
                vec2(s, -c).extend(0.)
            } else {
                vec3(s * cp, -sp, -c * cp)
            };
            let (distance, hit) = vis.trace(direction, range)?;
            scan.rays.push(RangeRay {
                heading: yaw,
                direction,
                distance,
                hit,
            });
        }
        if contacts == 0 {
            return Ok(scan);
        }
        let mut candidates = Vec::new();
        for (e, o) in self.ecs.query::<Object>() {
            if !o.visible || self.player == Some(e) {
                continue;
            }
            let mut delta = o.center() - origin;
            if env.is_2d() {
                delta.z = 0.;
            }
            let distance = delta.length();
            if distance > range {
                continue;
            }
            let planar = env.planar(delta);
            let bearing = if planar.length_squared() < 1e-12 {
                0.
            } else {
                wrap(planar.x.atan2(-planar.y).to_degrees() - heading)
            };
            if bearing.abs() > fov * 0.5 {
                continue;
            }
            let pickup = self.ecs.get::<Pickup>(e).is_some();
            let hazard = self.ecs.get::<Hazard>(e).is_some();
            let decision = self.ecs.get::<Brain>(e).map(|b| b.decision);
            if !pickup && !hazard && decision.is_none() && o.trigger.is_none() {
                continue;
            }
            candidates.push((distance, o, delta, bearing, pickup, hazard, decision));
        }
        candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
        scan.truncated = candidates.len() > 64;
        for (distance, o, delta, bearing, pickup, hazard, decision) in
            candidates.into_iter().take(64)
        {
            let mut occluded_by = None;
            if distance > 1e-5 {
                let (depth, hit) = vis.trace(delta / distance, distance)?;
                if depth < distance - 1e-4 {
                    occluded_by = hit.filter(|h| h.id != o.id).map(|h| h.id);
                }
            }
            let visible = occluded_by.is_none();
            if visible_only && !visible {
                continue;
            }
            if scan.contacts.len() >= usize::from(contacts) {
                scan.truncated = true;
                break;
            }
            scan.contacts.push(Contact {
                id: o.id,
                position: o.center(),
                velocity: (o.center() - o.previous.w_axis.truncate()) * HZ as f32,
                distance,
                bearing,
                elevation: if env.is_2d() {
                    0.
                } else {
                    delta.y.atan2(env.planar(delta).length()).to_degrees()
                },
                visible,
                occluded_by,
                pickup,
                hazard,
                decision,
                channel: o.trigger.map(|t| t.channel),
                ready: o
                    .trigger
                    .is_some_and(|t| t.ready(self.active(), self.collected)),
                action: o.trigger.is_some_and(|t| t.action),
            });
        }
        Ok(scan)
    }
}

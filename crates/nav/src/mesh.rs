use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::Arc,
};

use glam::{DVec2, DVec3};

use crate::{NavError, Vec3};

const SNAP: f32 = 0.001;

/// A shared full edge, ordered as seen when travelling out of its owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portal {
    pub to: usize,
    pub left: Vec3,
    pub right: Vec3,
}

/// Explicit traversal between surfaces. Cost replaces the distance travelled
/// in the air and may be zero, e.g. for an instantaneous teleporter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffMeshLink {
    pub start: Vec3,
    pub end: Vec3,
    pub cost: f32,
    pub bidirectional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePoint {
    pub polygon: usize,
    pub position: Vec3,
}

/// The segment `points[takeoff] -> points[landing]` requires game-specific
/// traversal such as jumping or opening a door.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkTraversal {
    pub link: usize,
    pub takeoff: usize,
    pub landing: usize,
    pub reversed: bool,
}

#[derive(Clone, Debug)]
pub struct NavPath {
    /// Surface waypoints and both endpoints of every off-mesh traversal.
    pub points: Vec<Vec3>,
    /// Polygon indices in traversal order.
    pub polygons: Vec<usize>,
    pub links: Vec<LinkTraversal>,
    token: Arc<()>,
}

impl NavPath {
    pub fn is_current(&self, mesh: &NavMesh) -> bool {
        Arc::ptr_eq(&self.token, &mesh.token)
    }
}

#[derive(Clone, Debug)]
struct Face {
    vertices: Vec<Vec3>,
    center: DVec3,
    normal: DVec3,
    min: DVec3,
    max: DVec3,
    portals: Vec<Portal>,
    links: Vec<usize>,
    enabled: bool,
}

fn flat(v: Vec3) -> DVec2 {
    DVec2::new(v.x as f64, v.z as f64)
}

fn turn(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    (flat(b) - flat(a)).perp_dot(flat(c) - flat(a))
}

fn edges(vertices: &[Vec3]) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    vertices
        .iter()
        .copied()
        .zip(vertices.iter().copied().cycle().skip(1))
}

impl Face {
    fn new(mut vertices: Vec<Vec3>, id: usize) -> Result<Self, NavError> {
        let invalid = NavError::InvalidPolygon(id);
        if vertices.len() < 3 || vertices.iter().any(|p| !p.is_finite()) {
            return Err(invalid);
        }
        if turn(vertices[0], vertices[1], vertices[2]) < 0.0 {
            vertices.reverse();
        }
        // Every other vertex must be strictly inside every oriented edge.
        // Checking consecutive triples alone would admit star polygons.
        for (i, (a, b)) in edges(&vertices).enumerate() {
            for (j, &v) in vertices.iter().enumerate() {
                if i != j && (i + 1) % vertices.len() != j && turn(a, b, v) <= 0.0 {
                    return Err(invalid);
                }
            }
        }
        let origin = vertices[0].as_dvec3();
        let normal = (vertices[2].as_dvec3() - origin)
            .cross(vertices[1].as_dvec3() - origin)
            .normalize();
        let mut center = DVec3::ZERO;
        let (mut min, mut max) = (origin, origin);
        for &v in &vertices {
            let delta = v.as_dvec3() - origin;
            if delta.dot(normal).abs() > 1e-5 * delta.length().max(1.0) {
                return Err(invalid);
            }
            center += v.as_dvec3();
            min = min.min(v.as_dvec3());
            max = max.max(v.as_dvec3());
        }
        center /= vertices.len() as f64;
        Ok(Self {
            vertices,
            normal,
            min,
            max,
            center,
            portals: vec![],
            links: vec![],
            enabled: true,
        })
    }

    fn closest(&self, p: DVec3) -> DVec3 {
        let projection = p - self.normal * self.normal.dot(p - self.vertices[0].as_dvec3());
        let xz = DVec2::new(projection.x, projection.z);
        if edges(&self.vertices).all(|(a, b)| (flat(b) - flat(a)).perp_dot(xz - flat(a)) >= 0.0) {
            return projection;
        }
        let mut best = self.vertices[0].as_dvec3();
        let mut distance = best.distance_squared(p);
        for (a, b) in edges(&self.vertices) {
            let a = a.as_dvec3();
            let ab = b.as_dvec3() - a;
            let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
            let candidate = a + ab * t;
            let d = candidate.distance_squared(p);
            if d < distance {
                distance = d;
                best = candidate;
            }
        }
        best
    }
}

#[derive(Clone, Debug)]
struct Connection {
    from: SurfacePoint,
    to: SurfacePoint,
    cost: f64,
    enabled: bool,
}

#[derive(Clone, Copy)]
enum Crossing {
    Edge(Portal),
    Link(usize, bool),
}

/// A set of convex planar walkable faces. Polygon IDs are zero-based input
/// indices. Shared edges are matched exactly in 3D, including elevation.
#[derive(Clone, Debug)]
pub struct NavMesh {
    faces: Vec<Face>,
    links: Vec<Connection>,
    revision: u64,
    token: Arc<()>,
}

fn vertex_key(v: Vec3) -> [u32; 3] {
    v.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() })
}

impl NavMesh {
    /// Accepts either winding. Crossing, vertical, non-planar, and non-convex
    /// individual faces are rejected. Distinct faces must not overlap.
    pub fn new(polygons: Vec<Vec<Vec3>>) -> Result<Self, NavError> {
        let mut faces: Vec<Face> = polygons
            .into_iter()
            .enumerate()
            .map(|(id, p)| Face::new(p, id))
            .collect::<Result<_, _>>()?;
        let mut owners = HashMap::new();
        for id in 0..faces.len() {
            let len = faces[id].vertices.len();
            for i in 0..len {
                let a = faces[id].vertices[i];
                let b = faces[id].vertices[(i + 1) % len];
                let (ka, kb) = (vertex_key(a), vertex_key(b));
                let key = if ka < kb { (ka, kb) } else { (kb, ka) };
                let forward = ka < kb;
                let owner = owners.entry(key).or_insert(Some((id, forward)));
                let Some((other, direction)) = *owner else {
                    return Err(NavError::NonManifold(id));
                };
                if other == id {
                    continue;
                }
                if direction == forward {
                    return Err(NavError::NonManifold(id));
                }
                *owner = None;
                faces[id].portals.push(Portal {
                    to: other,
                    left: b,
                    right: a,
                });
                faces[other].portals.push(Portal {
                    to: id,
                    left: a,
                    right: b,
                });
            }
        }
        Ok(Self {
            faces,
            links: vec![],
            revision: 0,
            token: Arc::new(()),
        })
    }

    /// Build from triangles, quads, or variable-length index lists.
    pub fn from_indexed(
        vertices: &[Vec3],
        polygons: &[impl AsRef<[u32]>],
    ) -> Result<Self, NavError> {
        let faces = polygons
            .iter()
            .enumerate()
            .map(|(id, polygon)| {
                polygon
                    .as_ref()
                    .iter()
                    .map(|&i| {
                        vertices
                            .get(i as usize)
                            .copied()
                            .ok_or(NavError::InvalidPolygon(id))
                    })
                    .collect()
            })
            .collect::<Result<_, _>>()?;
        Self::new(faces)
    }

    pub fn polygon_count(&self) -> usize {
        self.faces.len()
    }

    pub fn polygon(&self, id: usize) -> Option<&[Vec3]> {
        self.faces.get(id).map(|f| f.vertices.as_slice())
    }

    /// Includes portals to currently disabled faces.
    pub fn portals(&self, id: usize) -> Option<&[Portal]> {
        self.faces.get(id).map(|f| f.portals.as_slice())
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        Arc::make_mut(&mut self.token);
    }

    pub fn set_polygon_enabled(&mut self, id: usize, enabled: bool) -> Result<bool, NavError> {
        let face = self.faces.get_mut(id).ok_or(NavError::UnknownPolygon(id))?;
        if face.enabled == enabled {
            return Ok(false);
        }
        face.enabled = enabled;
        self.changed();
        Ok(true)
    }

    /// Find the nearest point on an enabled surface in 3D, breaking ties by
    /// smaller face ID. A linear scan supports stacked floors and overhangs.
    pub fn sample(&self, position: Vec3, max_distance: f32) -> Result<SurfacePoint, NavError> {
        if !position.is_finite() || !max_distance.is_finite() || max_distance < 0.0 {
            return Err(NavError::InvalidPoint);
        }
        let position = position.as_dvec3();
        let mut best = None;
        let mut limit = (max_distance as f64).powi(2);
        for (polygon, face) in self.faces.iter().enumerate() {
            if !face.enabled
                || position
                    .clamp(face.min, face.max)
                    .distance_squared(position)
                    > limit
            {
                continue;
            }
            let p = face.closest(position);
            let d = p.distance_squared(position);
            if d < limit || (best.is_none() && d == limit) {
                best = Some(SurfacePoint {
                    polygon,
                    position: p.as_vec3(),
                });
                limit = d;
                if d == 0.0 {
                    break;
                }
            }
        }
        best.ok_or(NavError::OutsideMesh)
    }

    /// Snap endpoints to enabled surfaces within 1 mm. IDs stay stable when
    /// links or faces are temporarily disabled.
    pub fn add_link(&mut self, link: OffMeshLink) -> Result<usize, NavError> {
        if !link.cost.is_finite() || link.cost < 0.0 {
            return Err(NavError::InvalidLink);
        }
        let from = self.sample(link.start, SNAP)?;
        let to = self.sample(link.end, SNAP)?;
        if from.polygon == to.polygon {
            return Err(NavError::InvalidLink);
        }
        let id = self.links.len();
        self.faces[from.polygon].links.push(id);
        if link.bidirectional {
            self.faces[to.polygon].links.push(id);
        }
        self.links.push(Connection {
            from,
            to,
            cost: link.cost.into(),
            enabled: true,
        });
        self.changed();
        Ok(id)
    }

    pub fn set_link_enabled(&mut self, id: usize, enabled: bool) -> Result<bool, NavError> {
        let link = self.links.get_mut(id).ok_or(NavError::UnknownLink(id))?;
        if link.enabled == enabled {
            return Ok(false);
        }
        link.enabled = enabled;
        self.changed();
        Ok(true)
    }

    /// Find a route with a 1 mm endpoint snap tolerance.
    pub fn find_path(&self, start: Vec3, goal: Vec3) -> Result<NavPath, NavError> {
        self.find_path_with_snap(start, goal, SNAP)
    }

    /// Search the face graph using centre-to-portal distances and explicit
    /// link costs, then pull a taut XZ path within the chosen corridor.
    pub fn find_path_with_snap(
        &self,
        start: Vec3,
        goal: Vec3,
        max_distance: f32,
    ) -> Result<NavPath, NavError> {
        let start = self.sample(start, max_distance)?;
        let goal = self.sample(goal, max_distance)?;
        if self.links.is_empty()
            && start.polygon != goal.polygon
            && let Some(polygons) = self.straight_corridor(start, goal)
        {
            return Ok(NavPath {
                points: vec![start.position, goal.position],
                polygons,
                links: vec![],
                token: self.token.clone(),
            });
        }
        let (polygons, transitions) = self.corridor(start, goal)?;
        let mut path = NavPath {
            polygons,
            points: vec![start.position],
            links: vec![],
            token: self.token.clone(),
        };
        let mut portals = Vec::new();
        for (i, crossing) in transitions.into_iter().enumerate() {
            match crossing {
                Crossing::Edge(portal) => {
                    let before = self.faces[path.polygons[i]].normal;
                    let after = self.faces[portal.to].normal;
                    portals.push(Gate {
                        left: portal.left,
                        right: portal.right,
                        crease: before.distance_squared(after) > 1e-16,
                    });
                }
                Crossing::Link(link, reversed) => {
                    let c = &self.links[link];
                    let (a, b) = if reversed {
                        (c.to, c.from)
                    } else {
                        (c.from, c.to)
                    };
                    pull(&mut path.points, &mut portals, a.position);
                    portals.clear();
                    let landing = path.points.len();
                    path.links.push(LinkTraversal {
                        link,
                        reversed,
                        takeoff: landing - 1,
                        landing,
                    });
                    path.points.push(b.position);
                }
            }
        }
        pull(&mut path.points, &mut portals, goal.position);
        Ok(path)
    }

    // Face-centre distances can choose a long L-shaped detour through a
    // completely open tiled floor. Walk only the portals actually crossed
    // by the segment first. Convexity orders the entry and exit crossings.
    // Branch at vertices, where more than one exit edge may be possible.
    fn straight_corridor(&self, start: SurfacePoint, goal: SurfacePoint) -> Option<Vec<usize>> {
        let (a, b) = (start.position, goal.position);
        let plane = &self.faces[start.polygon];
        let mut parent = vec![usize::MAX; self.faces.len()];
        parent[start.polygon] = start.polygon;
        let mut stack = vec![start.polygon];
        while let Some(id) = stack.pop() {
            for portal in &self.faces[id].portals {
                let to = portal.to;
                let face = &self.faces[to];
                if parent[to] != usize::MAX
                    || !face.enabled
                    || face.normal.distance_squared(plane.normal) > 1e-24
                    || plane.normal.dot(face.center - plane.center).abs() > 1e-8
                {
                    continue;
                }
                let (l, r) = (portal.left, portal.right);
                let before = turn(r, l, a);
                let after = turn(r, l, b);
                if before < 0.0
                    || after > 0.0
                    || before == after
                    || turn(a, b, l) < 0.0
                    || turn(a, b, r) > 0.0
                {
                    continue;
                }
                parent[to] = id;
                if to == goal.polygon {
                    let mut result = vec![to];
                    let mut cursor = to;
                    while cursor != start.polygon {
                        cursor = parent[cursor];
                        result.push(cursor);
                    }
                    result.reverse();
                    return Some(result);
                }
                stack.push(to);
            }
        }
        None
    }

    fn corridor(
        &self,
        start: SurfacePoint,
        goal: SurfacePoint,
    ) -> Result<(Vec<usize>, Vec<Crossing>), NavError> {
        if start.polygon == goal.polygon {
            return Ok((vec![start.polygon], vec![]));
        }
        let mut distance = vec![f64::INFINITY; self.faces.len()];
        let mut parent = vec![None; self.faces.len()];
        let mut queue = BinaryHeap::new();
        distance[start.polygon] = 0.0;
        // Non-negative finite f64 costs have the same order as their bits.
        // Dijkstra remains valid even with zero-cost teleports.
        queue.push(Reverse((0u64, start.polygon)));
        while let Some(Reverse((bits, id))) = queue.pop() {
            let g = f64::from_bits(bits);
            if distance[id] != g {
                continue;
            }
            if id == goal.polygon {
                let mut polygons = vec![id];
                let mut crossings = Vec::new();
                let mut cursor = id;
                while let Some((prev, crossing)) = parent[cursor] {
                    polygons.push(prev);
                    crossings.push(crossing);
                    cursor = prev;
                }
                polygons.reverse();
                crossings.reverse();
                return Ok((polygons, crossings));
            }
            let face = &self.faces[id];
            let p = if id == start.polygon {
                start.position.as_dvec3()
            } else {
                face.center
            };
            let mut relax = |to: usize, a: DVec3, b: DVec3, cost: f64, crossing| {
                if !self.faces[to].enabled {
                    return;
                }
                let q = if to == goal.polygon {
                    goal.position.as_dvec3()
                } else {
                    self.faces[to].center
                };
                let next = g + p.distance(a) + cost + b.distance(q);
                if next < distance[to] {
                    distance[to] = next;
                    parent[to] = Some((id, crossing));
                    queue.push(Reverse((next.to_bits(), to)));
                }
            };
            for &portal in &face.portals {
                let mid = (portal.left.as_dvec3() + portal.right.as_dvec3()) * 0.5;
                relax(portal.to, mid, mid, 0.0, Crossing::Edge(portal));
            }
            for &link in &face.links {
                let c = &self.links[link];
                if !c.enabled {
                    continue;
                }
                let reversed = c.from.polygon != id;
                let (a, b) = if reversed {
                    (c.to, c.from)
                } else {
                    (c.from, c.to)
                };
                relax(
                    b.polygon,
                    a.position.as_dvec3(),
                    b.position.as_dvec3(),
                    c.cost,
                    Crossing::Link(link, reversed),
                );
            }
        }
        Err(NavError::Unreachable)
    }
}

#[derive(Clone, Copy)]
struct Gate {
    left: Vec3,
    right: Vec3,
    crease: bool,
}

// Split a straight XZ segment where it crosses non-coplanar faces. Interpolate
// on the shared 3D edge so each piece lies on its own walkable surface.
fn emit(points: &mut Vec<Vec3>, gates: &[Gate], end: Vec3) {
    let start = points[points.len() - 1];
    let ray = flat(end) - flat(start);
    for gate in gates.iter().filter(|g| g.crease) {
        let span = flat(gate.right) - flat(gate.left);
        let denom = ray.perp_dot(span);
        if denom == 0.0 {
            continue;
        }
        let offset = flat(gate.left) - flat(start);
        let t = offset.perp_dot(span) / denom;
        if t <= 0.0 || t >= 1.0 {
            continue;
        }
        let u = (offset.perp_dot(ray) / denom).clamp(0.0, 1.0);
        let p = gate
            .left
            .as_dvec3()
            .lerp(gate.right.as_dvec3(), u)
            .as_vec3();
        if points.last() != Some(&p) {
            points.push(p);
        }
    }
    if points.last() != Some(&end) {
        points.push(end);
    }
}

// Tighten the two sides of the funnel. When one side crosses the other,
// commit that opposite corner and restart just beyond its gate.
fn pull(points: &mut Vec<Vec3>, gates: &mut Vec<Gate>, goal: Vec3) {
    gates.push(Gate {
        left: goal,
        right: goal,
        crease: false,
    });
    let mut apex = points[points.len() - 1];
    let (mut left, mut right) = ((apex, 0), (apex, 0));
    let (mut base, mut i) = (0, 0);
    while i < gates.len() {
        let gate = gates[i];
        let mut corner = None;
        if turn(apex, right.0, gate.right) >= 0.0 {
            if apex == right.0 || turn(apex, left.0, gate.right) < 0.0 {
                right = (gate.right, i);
            } else {
                corner = Some(left);
            }
        }
        if corner.is_none() && turn(apex, left.0, gate.left) <= 0.0 {
            if apex == left.0 || turn(apex, right.0, gate.left) > 0.0 {
                left = (gate.left, i);
            } else {
                corner = Some(right);
            }
        }
        if let Some((point, index)) = corner {
            emit(points, &gates[base..index], point);
            apex = point;
            base = index + 1;
            i = base;
            left = (apex, base);
            right = (apex, base);
        } else {
            i += 1;
        }
    }
    emit(points, &gates[base..], goal);
}

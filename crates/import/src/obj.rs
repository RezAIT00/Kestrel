use std::collections::{HashMap, HashSet};

use crate::{
    AlphaMode, Budget, ImportError as Error, ImportedMesh, MAX_BYTES, MAX_ITEMS, MAX_VERTICES,
    Material, Mesh, Node, Primitive, Resolver, Result, Scene, Vertex, generate_normals, image,
    resolve, spend,
};
use glam::{DVec2, DVec3, Vec2, Vec3, Vec4};

/// Import OBJ geometry, preserving material names. This skips external libraries.
/// Use [`import_obj_with`] to load MTL parameters and textures too.
pub fn import_obj(bytes: &[u8]) -> Result<Scene> {
    parse(bytes, None)
}

/// Resolve MTL files relative to the OBJ and texture paths relative to the MTL.
/// Paths are untrusted input. The caller controls access and path normalization.
pub fn import_obj_with(
    bytes: &[u8],
    mut resolver: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Scene> {
    parse(bytes, Some(&mut resolver))
}

fn text(bytes: &[u8]) -> Result<&str> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit("OBJ/MTL bytes"));
    }
    std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .map_err(|_| Error::Invalid("OBJ/MTL UTF-8"))
}

fn lines(src: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    src.lines().enumerate().filter_map(|(i, s)| {
        let s = s.split('#').next()?.trim();
        if s.is_empty() {
            return None;
        }
        let (cmd, args) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
        Some((i + 1, cmd, args.trim()))
    })
}

fn bad(line: usize, message: &'static str) -> Error {
    Error::Obj { line, message }
}

fn numbers<const N: usize>(args: &str, min: usize, line: usize) -> Result<([f32; N], usize)> {
    let mut count = 0;
    let mut values = [0.; N];
    for token in args.split_ascii_whitespace() {
        let dst = values
            .get_mut(count)
            .ok_or_else(|| bad(line, "too many components"))?;
        *dst = token
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| bad(line, "expected finite number"))?;
        count += 1;
    }
    if count < min {
        return Err(bad(line, "missing components"));
    }
    Ok((values, count))
}

#[derive(Default)]
struct Source {
    points: Vec<(Vec3, Vec4)>,
    uv: Vec<Vec2>,
    normals: Vec<Vec3>,
}

impl Source {
    fn push(&mut self, cmd: &str, args: &str, line: usize) -> Result<()> {
        match cmd {
            "v" => {
                let ([x, y, z, r, g, b, a], count) = numbers(args, 3, line)?;
                let mut position = Vec3::new(x, y, z);
                let color = match count {
                    3 => Vec4::ONE,
                    4 if r != 0. => {
                        position /= r;
                        Vec4::ONE
                    }
                    6 | 7 => Vec4::new(r, g, b, if count == 7 { a } else { 1. }),
                    _ => return Err(bad(line, "invalid point components")),
                };
                if !position.is_finite() || color.min_element() < 0. || color.max_element() > 1. {
                    return Err(bad(line, "invalid position or color"));
                }
                self.points.push((position, color));
            }
            "vt" => {
                let ([u, v, _], _) = numbers(args, 1, line)?;
                self.uv.push(Vec2::new(u, 1. - v));
            }
            _ => {
                let (normal, _) = numbers(args, 3, line)?;
                self.normals.push(
                    Vec3::from_array(normal)
                        .try_normalize()
                        .ok_or_else(|| bad(line, "invalid normal"))?,
                );
            }
        }
        if self.points.len().max(self.uv.len()).max(self.normals.len()) > MAX_VERTICES {
            return Err(Error::Limit("OBJ vertex attributes"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Corner {
    position: u32,
    uv: u32,
    normal: u32,
    smoothing: u32,
}

fn index(token: &str, len: usize, line: usize) -> Result<usize> {
    let raw = token
        .parse::<i64>()
        .map_err(|_| bad(line, "invalid face index"))?;
    let value = if raw < 0 { len as i64 + raw } else { raw - 1 };
    if !(0..len as i64).contains(&value) {
        return Err(bad(line, "face index out of range"));
    }
    Ok(value as usize)
}

#[derive(Default)]
struct Batch {
    mesh: Mesh,
    lookup: HashMap<Corner, u32>,
    material: Option<usize>,
    needs_normals: bool,
    has_uv: bool,
}

impl Batch {
    fn corner(
        &mut self,
        src: &Source,
        token: &str,
        line: usize,
        group: u32,
        budget: &mut Budget,
    ) -> Result<u32> {
        let mut parts = token.split('/');
        let position = index(parts.next().unwrap_or(""), src.points.len(), line)?;
        let uv = parts
            .next()
            .filter(|s| !s.is_empty())
            .map(|s| index(s, src.uv.len(), line))
            .transpose()?;
        let normal = parts
            .next()
            .map(|s| index(s, src.normals.len(), line))
            .transpose()?;
        if parts.next().is_some() || token.ends_with('/') {
            return Err(bad(line, "invalid face index tuple"));
        }
        // Flat faces without authored normals cannot reuse vertices across
        // faces. Keep those out of the hash table. All indices fit in u32.
        let share = normal.is_some() || group != 0;
        let corner = Corner {
            position: position as u32,
            uv: uv.map_or(u32::MAX, |id| id as u32),
            normal: normal.map_or(u32::MAX, |id| id as u32),
            smoothing: if normal.is_some() { 0 } else { group },
        };
        if share && let Some(&id) = self.lookup.get(&corner) {
            return Ok(id);
        }
        spend(&mut budget.vertices, 1, "OBJ vertices")?;
        let (point, color) = src.points[position];
        self.needs_normals |= normal.is_none();
        self.has_uv |= uv.is_some();
        let mut vertex = Vertex::new(
            point,
            normal.map_or(Vec3::ZERO, |i| src.normals[i]),
            uv.map_or(Vec2::ZERO, |i| src.uv[i]),
        );
        vertex.color = color;
        let id = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(vertex);
        if share {
            self.lookup.insert(corner, id);
        }
        Ok(id)
    }

    fn flush(&mut self, object: &mut ImportedMesh, remaining: &mut usize) -> Result<()> {
        if !self.mesh.indices.is_empty() {
            spend(remaining, 1, "OBJ batches")?;
            self.lookup = HashMap::new();
            if self.needs_normals {
                generate_normals(&mut self.mesh);
            }
            if self.has_uv {
                self.mesh
                    .recalculate_tangents()
                    .map_err(|_| Error::Invalid("OBJ mesh attributes"))?;
            }
            object.primitives.push(Primitive {
                mesh: std::mem::take(&mut self.mesh),
                material: self.material,
                influences: Vec::new(),
            });
            self.needs_normals = false;
            self.has_uv = false;
        }
        Ok(())
    }
}

fn push_object(scene: &mut Scene, object: ImportedMesh) {
    if object.primitives.is_empty() {
        return;
    }
    scene.roots.push(scene.nodes.len());
    scene.nodes.push(Node {
        name: object.name.clone(),
        mesh: Some(scene.meshes.len()),
        ..Default::default()
    });
    scene.meshes.push(object);
}

fn parse(bytes: &[u8], mut resolver: Option<&mut Resolver<'_>>) -> Result<Scene> {
    let mut src = Source::default();
    let mut scene = Scene::default();
    let mut libraries = Libraries::default();
    let mut object = ImportedMesh::default();
    let mut batch = Batch::default();
    let mut budget = Budget::default();
    let mut group = 0;
    let mut remaining = MAX_ITEMS;
    let mut work = 32_000_000;
    let mut face = Vec::with_capacity(4);
    for (line, cmd, args) in lines(text(bytes)?) {
        if args.len() > 128 * 1024 {
            return Err(Error::Limit("OBJ line length"));
        }
        match cmd {
            "v" | "vt" | "vn" => src.push(cmd, args, line)?,
            "s" => {
                group = match args {
                    "off" => 0,
                    "on" => 1,
                    _ => args
                        .parse()
                        .map_err(|_| bad(line, "invalid smoothing group"))?,
                };
            }
            "o" | "g" => {
                batch.flush(&mut object, &mut remaining)?;
                push_object(&mut scene, std::mem::take(&mut object));
                object.name = args.into();
            }
            "usemtl" => {
                let id = libraries.id(&mut scene, args, line)?;
                if batch.material != Some(id) {
                    batch.flush(&mut object, &mut remaining)?;
                    batch.material = Some(id);
                }
            }
            "mtllib" => {
                if let Some(resolver) = resolver.as_deref_mut() {
                    for uri in args.split_ascii_whitespace() {
                        libraries.load(uri, &mut scene, resolver, &mut budget)?;
                    }
                }
            }
            "f" => {
                face.clear();
                for token in args.split_ascii_whitespace() {
                    if face.len() >= 1024 {
                        return Err(Error::Limit("OBJ face corners"));
                    }
                    face.push(batch.corner(&src, token, line, group, &mut budget)?);
                }
                if face.len() < 3 {
                    return Err(bad(line, "face needs at least three corners"));
                }
                spend(&mut budget.indices, (face.len() - 2) * 3, "OBJ indices")?;
                triangulate(&mut batch.mesh, &mut face, line, &mut work)?;
            }
            _ => (),
        }
    }
    batch.flush(&mut object, &mut remaining)?;
    push_object(&mut scene, object);
    if scene.meshes.is_empty() {
        return Err(Error::Invalid("OBJ without faces"));
    }
    Ok(scene)
}

// Project onto the dominant plane. Convex polygons use a fan; concave ones
// use ear clipping with a work budget for adversarial polygons.
fn triangulate(mesh: &mut Mesh, face: &mut Vec<u32>, line: usize, work: &mut usize) -> Result<()> {
    if face.len() == 3 {
        mesh.indices.extend_from_slice(face);
        return Ok(());
    }
    let point = |i: u32| mesh.vertices[i as usize].position.as_dvec3();
    let origin = point(face[0]);
    let mut normal = DVec3::ZERO;
    for pair in face[1..].windows(2) {
        normal += (point(pair[0]) - origin).cross(point(pair[1]) - origin);
    }
    let axis = normal.abs().max_element();
    if axis == 0. {
        return Err(bad(line, "degenerate polygon"));
    }
    let project = |i| {
        let p = point(i) - origin;
        if axis == normal.x.abs() {
            DVec2::new(p.y, p.z)
        } else if axis == normal.y.abs() {
            DVec2::new(p.z, p.x)
        } else {
            DVec2::new(p.x, p.y)
        }
    };
    let sign = if axis == normal.x.abs() {
        normal.x.signum()
    } else if axis == normal.y.abs() {
        normal.y.signum()
    } else {
        normal.z.signum()
    };
    let side = |a, b, c| (project(b) - project(a)).perp_dot(project(c) - project(a)) * sign;
    let n = face.len();
    if (0..n).all(|i| side(face[i], face[(i + 1) % n], face[(i + 2) % n]) > 0.) {
        for pair in face[1..].windows(2) {
            mesh.indices.extend([face[0], pair[0], pair[1]]);
        }
        return Ok(());
    }
    while face.len() > 3 {
        let n = face.len();
        let mut ear = None;
        for i in 0..n {
            let a = face[(i + n - 1) % n];
            let b = face[i];
            let c = face[(i + 1) % n];
            spend(work, 1, "OBJ polygon work")?;
            if side(a, b, c) <= 0. {
                continue;
            }
            spend(work, n, "OBJ polygon work")?;
            if face.iter().any(|&p| {
                p != a
                    && p != b
                    && p != c
                    && side(a, b, p) >= 0.
                    && side(b, c, p) >= 0.
                    && side(c, a, p) >= 0.
            }) {
                continue;
            }
            ear = Some(i);
            mesh.indices.extend([a, b, c]);
            break;
        }
        face.remove(ear.ok_or_else(|| bad(line, "cannot triangulate polygon"))?);
    }
    mesh.indices.extend_from_slice(face);
    Ok(())
}

#[derive(Default)]
struct Libraries {
    materials: HashMap<String, usize>,
    loaded: HashSet<String>,
    images: HashMap<String, usize>,
}

impl Libraries {
    fn id(&mut self, scene: &mut Scene, name: &str, line: usize) -> Result<usize> {
        if name.is_empty() {
            return Err(bad(line, "missing material name"));
        }
        if let Some(&id) = self.materials.get(name) {
            return Ok(id);
        }
        if scene.materials.len() >= MAX_ITEMS {
            return Err(Error::Limit("OBJ materials"));
        }
        let id = scene.materials.len();
        self.materials.insert(name.into(), id);
        scene.materials.push(Material {
            name: name.into(),
            metallic: 0.,
            ..Default::default()
        });
        Ok(id)
    }

    fn load(
        &mut self,
        uri: &str,
        scene: &mut Scene,
        resolver: &mut Resolver<'_>,
        budget: &mut Budget,
    ) -> Result<()> {
        if !self.loaded.insert(uri.into()) {
            return Ok(());
        }
        if self.loaded.len() > MAX_ITEMS {
            return Err(Error::Limit("OBJ material libraries"));
        }
        let bytes = resolve(uri, resolver, budget)?;
        let dir = uri.rfind(['/', '\\']).map_or("", |i| &uri[..=i]);
        let mut current = None;
        for (line, cmd, args) in lines(text(&bytes)?) {
            if args.len() > 8192 {
                return Err(Error::Limit("MTL line length"));
            }
            if cmd == "newmtl" {
                current = Some(self.id(scene, args, line)?);
                continue;
            }
            let Some(id) = current else { continue };
            let m = &mut scene.materials[id];
            match cmd {
                "Kd" | "Ke" => {
                    let (rgb, _) = numbers(args, 3, line)?;
                    let rgb = Vec3::from_array(rgb).clamp(Vec3::ZERO, Vec3::ONE);
                    if cmd == "Kd" {
                        m.base_color = rgb.extend(m.base_color.w);
                    } else {
                        m.emissive = rgb;
                    }
                }
                "d" | "Tr" | "Pr" | "Pm" => {
                    let ([v], _) = numbers(args, 1, line)?;
                    let v = v.clamp(0., 1.);
                    match cmd {
                        "Pm" => m.metallic = v,
                        "Pr" => m.roughness = v,
                        _ => {
                            m.base_color.w = if cmd == "Tr" { 1. - v } else { v };
                            m.alpha_mode = if m.base_color.w < 1. {
                                AlphaMode::Blend
                            } else {
                                AlphaMode::Opaque
                            };
                        }
                    }
                }
                "map_Kd" | "map_Ke" | "norm" => {
                    if args.is_empty() {
                        return Err(bad(line, "missing texture path"));
                    }
                    if args.starts_with('-') {
                        return Err(Error::Unsupported("MTL texture options"));
                    }
                    let path = format!("{dir}{args}");
                    let image_id = if let Some(&id) = self.images.get(&path) {
                        id
                    } else {
                        let encoded = resolve(&path, resolver, budget)?;
                        let id = scene.images.len();
                        scene.images.push(image::decode(&encoded, budget)?);
                        self.images.insert(path, id);
                        id
                    };
                    match cmd {
                        "map_Kd" => m.base_color_texture = Some(image_id),
                        "map_Ke" => m.emissive_texture = Some(image_id),
                        _ => m.normal_texture = Some(image_id),
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }
}

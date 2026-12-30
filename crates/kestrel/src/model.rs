//! Turn an imported glTF/OBJ scene into a reusable GPU model. Animation
//! sampling and skinning are CPU-side, which also works with WebGL 1.
use crate::{
    Graphics,
    draw3d::{self, Material, MeshId, TextureId},
    geometry::{Aabb, Vertex},
    import::{self, Channel, Interpolation, Property},
};
use glam::{Mat4, Quat, Vec3, Vec4};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn quaternion(v: Vec4) -> Quat {
    if v.length_squared() > 1e-14 && v.length_squared().is_finite() {
        Quat::from_array(v.normalize().to_array())
    } else {
        Quat::IDENTITY
    }
}
fn sample(c: &Channel, time: f32) -> Vec4 {
    let count = c.times.len();
    let next = c.times.partition_point(|&x| x <= time);
    let cubic = c.interpolation == Interpolation::CubicSpline;
    let value = |i: usize| c.values[if cubic { i * 3 + 1 } else { i }];
    if next == 0 {
        return value(0);
    }
    if next == count || c.interpolation == Interpolation::Step {
        return value(next - 1);
    }
    let prev = next - 1;
    let len = c.times[next] - c.times[prev];
    let t = ((time - c.times[prev]) / len).clamp(0., 1.);
    let a = value(prev);
    let b = value(next);
    if cubic {
        let d0 = c.values[prev * 3 + 2] * len;
        let d1 = c.values[next * 3] * len;
        let t2 = t * t;
        let t3 = t2 * t;
        return (2. * t3 - 3. * t2 + 1.) * a
            + (t3 - 2. * t2 + t) * d0
            + (-2. * t3 + 3. * t2) * b
            + (t3 - t2) * d1;
    }
    if c.property == Property::Rotation {
        Vec4::from_array(quaternion(a).slerp(quaternion(b), t).to_array())
    } else {
        a.lerp(b, t)
    }
}

/// One imported animation sampled in seconds. Values outside the clip are
/// clamped to the endpoints, including the final key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipSample {
    pub index: usize,
    pub time: f32,
}
impl ClipSample {
    pub fn new(index: usize, time: f32) -> Self {
        Self { index, time }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct PoseKey {
    from: Option<ClipSample>,
    to: Option<ClipSample>,
    weight: f32,
}

type Local = (Vec3, Quat, Vec3);

fn rest_transform(local: Mat4) -> Local {
    // A collapsed axis can appear on a rig at rest. Decomposing a singular
    // matrix directly would divide by zero, so recover a finite basis.
    if local.determinant().abs() <= 1e-15 {
        let (x, y, z) = (
            local.x_axis.truncate(),
            local.y_axis.truncate(),
            local.z_axis.truncate(),
        );
        let right = x
            .try_normalize()
            .or_else(|| y.cross(z).try_normalize())
            .unwrap_or(Vec3::X);
        let normal = right
            .cross(y)
            .try_normalize()
            .or_else(|| z.try_normalize())
            .unwrap_or_else(|| right.any_orthonormal_vector());
        let up = normal
            .cross(right)
            .try_normalize()
            .unwrap_or_else(|| right.any_orthonormal_vector());
        let rot = Quat::from_mat3(&glam::Mat3::from_cols(right, up, right.cross(up))).normalize();
        return (
            Vec3::new(x.length(), y.length(), z.length()),
            rot,
            local.w_axis.truncate(),
        );
    }
    local.to_scale_rotation_translation()
}

#[derive(Default)]
struct Pose {
    order: Vec<(usize, Option<usize>)>,
    world: Vec<Mat4>,
    transforms: Vec<Option<Local>>,
    second: Vec<Option<Local>>,
}
impl Pose {
    fn new(scene: &import::Scene) -> Result<Self> {
        let n = scene.nodes.len();
        let mut parents = vec![None; n];
        for (i, node) in scene.nodes.iter().enumerate() {
            for &child in &node.children {
                if child >= n || parents[child].replace(i).is_some() {
                    return Err("invalid node hierarchy".into());
                }
            }
        }
        let mut order: Vec<_> = parents
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.is_none().then_some((i, None)))
            .collect();
        let mut j = 0;
        while j < order.len() {
            let (i, _) = order[j];
            order.extend(scene.nodes[i].children.iter().map(|&c| (c, Some(i))));
            j += 1;
        }
        if order.len() != n {
            return Err("cycle in model hierarchy".into());
        }
        for clip in &scene.animations {
            if !clip.duration.is_finite() || clip.duration < 0. {
                return Err("invalid animation length".into());
            }
            for c in &clip.channels {
                if c.node >= n
                    || c.times.is_empty()
                    || c.values.len()
                        != c.times.len()
                            * if c.interpolation == Interpolation::CubicSpline {
                                3
                            } else {
                                1
                            }
                    || c.times.windows(2).any(|t| t[0] >= t[1])
                    || !c.times.iter().all(|t| t.is_finite())
                    || c.values.iter().any(|v| !v.is_finite())
                {
                    return Err("invalid animation samples".into());
                }
            }
        }
        let mut pose = Self {
            order,
            world: vec![Mat4::IDENTITY; n],
            transforms: vec![None; n],
            second: vec![None; n],
        };
        pose.blend(scene, PoseKey::default())?;
        Ok(pose)
    }
    fn sample_layer(
        scene: &import::Scene,
        out: &mut [Option<Local>],
        clip: Option<ClipSample>,
    ) -> Result<()> {
        out.fill(None);
        if let Some(key) = clip {
            let animation = scene
                .animations
                .get(key.index)
                .ok_or("missing model animation")?;
            if !key.time.is_finite() {
                return Err("non-finite sample time".into());
            }
            let t = key.time.clamp(0., animation.duration);
            for c in &animation.channels {
                let tr = out[c.node]
                    .get_or_insert_with(|| rest_transform(scene.nodes[c.node].local_transform));
                let v = sample(c, t);
                match c.property {
                    Property::Translation => tr.2 = v.truncate(),
                    Property::Scale => tr.0 = v.truncate(),
                    Property::Rotation => tr.1 = quaternion(v),
                }
            }
        }
        Ok(())
    }
    fn blend(&mut self, scene: &import::Scene, key: PoseKey) -> Result<()> {
        if !(0. ..=1.).contains(&key.weight) {
            return Err("blend weight must be in 0..1".into());
        }
        Self::sample_layer(scene, &mut self.transforms, key.from)?;
        if key.weight > 0. {
            Self::sample_layer(scene, &mut self.second, key.to)?;
            for (i, (a, b)) in self.transforms.iter_mut().zip(&self.second).enumerate() {
                if a.is_none() && b.is_none() {
                    continue;
                }
                let rest = || rest_transform(scene.nodes[i].local_transform);
                let (sa, ra, ta) = a.unwrap_or_else(rest);
                let (sb, rb, tb) = b.unwrap_or_else(rest);
                *a = Some((
                    sa.lerp(sb, key.weight),
                    ra.slerp(rb, key.weight).normalize(),
                    ta.lerp(tb, key.weight),
                ));
            }
        }
        for &(i, parent) in &self.order {
            let local = if let Some((s, q, t)) = self.transforms[i] {
                Mat4::from_scale_rotation_translation(s, q, t)
            } else {
                scene.nodes[i].local_transform
            };
            let m = parent.map_or(local, |p| self.world[p] * local);
            if !m.is_finite() || m.row(3) != Vec4::W {
                return Err("invalid model transform".into());
            }
            self.world[i] = m;
        }
        Ok(())
    }
}

struct Part {
    node: usize,
    mesh: usize,
    primitive: usize,
    id: MeshId,
    material: Material,
    skin: Option<usize>,
    bounds: Aabb,
}

/// One animation pose, reusable for any number of instances with that pose.
/// Release it with [Model::destroy] before unloading a level.
pub struct Model {
    source: import::Scene,
    pose: Pose,
    parts: Vec<Part>,
    images: Vec<TextureId>,
    palette: Vec<Mat4>,
    deformed: Vec<Vertex>,
    bounds: Aabb,
    last: Option<PoseKey>,
}
impl Model {
    pub fn upload(g: &mut Graphics, mut source: import::Scene) -> Result<Self> {
        let pose = Pose::new(&source)?;
        let images = std::mem::take(&mut source.images);
        let mut model = Self {
            source,
            pose,
            parts: Vec::new(),
            images: Vec::new(),
            palette: Vec::new(),
            deformed: Vec::new(),
            bounds: Aabb {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
            },
            last: None,
        };
        if let Err(error) = model.initialize(g, images) {
            model.destroy(g);
            return Err(error);
        }
        Ok(model)
    }
    fn initialize(&mut self, g: &mut Graphics, images: Vec<import::Image>) -> Result<()> {
        for image in images {
            self.images
                .push(g.scene.upload_texture(&mut *g.backend, &image)?);
        }
        let mut stack = self.source.roots.clone();
        let mut visited = vec![false; self.source.nodes.len()];
        let mut total = 0usize;
        while let Some(node) = stack.pop() {
            let n = self.source.nodes.get(node).ok_or("missing model root")?;
            if std::mem::replace(&mut visited[node], true) {
                return Err("duplicate model root".into());
            }
            stack.extend_from_slice(&n.children);
            let Some(mesh) = n.mesh else {
                continue;
            };
            let src = self.source.meshes.get(mesh).ok_or("missing model mesh")?;
            for (primitive, p) in src.primitives.iter().enumerate() {
                total = total.saturating_add(p.mesh.vertices.len());
                if total > 4_000_000 || self.parts.len() >= 8192 {
                    return Err("model instance budget exceeded".into());
                }
                let material = if let Some(i) = p.material {
                    material(
                        self.source.materials.get(i).ok_or("missing material")?,
                        &self.images,
                    )?
                } else {
                    Material::default()
                };
                let skin = n.skin.filter(|_| !p.influences.is_empty());
                if let Some(index) = skin {
                    let s = self.source.skins.get(index).ok_or("missing skin")?;
                    if s.joints.len() != s.inverse_bind_matrices.len()
                        || s.joints.iter().any(|&i| i >= self.pose.world.len())
                        || p.influences.len() != p.mesh.vertices.len()
                        || p.influences.iter().any(|v| {
                            v.joints
                                .iter()
                                .zip(v.weights.to_array())
                                .any(|(&j, w)| w != 0. && j as usize >= s.joints.len())
                        })
                    {
                        return Err("invalid skin palette".into());
                    }
                }
                let bounds = p.mesh.bounds().ok_or("empty model primitive")?;
                let id = if skin.is_some() {
                    g.upload_dynamic_mesh(&p.mesh)?
                } else {
                    g.upload_mesh(&p.mesh)?
                };
                self.parts.push(Part {
                    node,
                    mesh,
                    primitive,
                    id,
                    material,
                    skin,
                    bounds,
                });
            }
        }
        if self.parts.is_empty() {
            return Err("scene has no visible mesh primitives".into());
        }
        self.pose(g, None, 0.)?;
        Ok(())
    }
    pub fn bounds(&self) -> Aabb {
        self.bounds
    }
    pub fn clips(&self) -> &[import::Animation] {
        &self.source.animations
    }
    /// Sample an animation at a wrapping time, or restore the bind pose with None.
    pub fn pose(&mut self, g: &mut Graphics, clip: Option<usize>, time: f32) -> Result<()> {
        if !time.is_finite() {
            return Err("non-finite sample time".into());
        }
        let sample = match clip {
            Some(i) => {
                let duration = self
                    .clips()
                    .get(i)
                    .ok_or("missing model animation")?
                    .duration;
                Some(ClipSample::new(
                    i,
                    if duration > 0. {
                        time.rem_euclid(duration)
                    } else {
                        0.
                    },
                ))
            }
            None => None,
        };
        self.sample_clips(g, sample, None, 0.)
    }

    /// Blend two clamped local poses before resolving the hierarchy or skinning.
    /// None represents the bind pose. Missing channels use the node's rest TRS.
    pub fn sample_clips(
        &mut self,
        g: &mut Graphics,
        from: Option<ClipSample>,
        to: Option<ClipSample>,
        weight: f32,
    ) -> Result<()> {
        let key = PoseKey { from, to, weight };
        if self.last == Some(key) {
            return Ok(());
        }
        self.last = None;
        self.pose.blend(&self.source, key)?;
        let mut bounds: Option<Aabb> = None;
        let mut last_skin = None;
        for part in &self.parts {
            let b = if let Some(index) = part.skin {
                let skin = &self.source.skins[index];
                let src = &self.source.meshes[part.mesh].primitives[part.primitive];
                if last_skin != Some(index) {
                    last_skin = Some(index);
                    self.palette.clear();
                    self.palette.extend(
                        skin.joints
                            .iter()
                            .zip(&skin.inverse_bind_matrices)
                            .map(|(&j, &bind)| self.pose.world[j] * bind),
                    );
                }
                deform(&mut self.deformed, src, &self.palette);
                g.update_vertices(part.id, &self.deformed)?
            } else {
                part.bounds.transformed(self.pose.world[part.node])
            };
            bounds = Some(bounds.map_or(b, |a| a.union(b)));
        }
        self.bounds = bounds.ok_or("empty model")?;
        self.last = Some(key);
        Ok(())
    }
    pub fn draw(&self, g: &mut Graphics, base: Mat4, tint: Vec4, unlit: bool) {
        self.draw_with_material(g, base, tint, unlit, None);
    }
    /// Replace all primitive materials for this submission only. Animation,
    /// geometry, skinning and the original material library stay intact.
    pub fn draw_with_material(
        &self,
        g: &mut Graphics,
        base: Mat4,
        tint: Vec4,
        unlit: bool,
        override_material: Option<draw3d::Material>,
    ) {
        for p in &self.parts {
            let transform = if p.skin.is_some() {
                base
            } else {
                base * self.pose.world[p.node]
            };
            if transform.determinant() == 0. {
                continue;
            }
            let mut mat = override_material.unwrap_or(p.material);
            mat.base_color *= tint;
            if tint.w < 1. {
                mat.alpha_mode = draw3d::AlphaMode::Blend;
            }
            mat.unlit |= unlit;
            g.scene.draw(p.id, transform, mat);
        }
    }
    pub fn destroy(self, g: &mut Graphics) {
        for p in self.parts {
            g.scene.remove_mesh(&mut *g.backend, p.id);
        }
        for t in self.images {
            g.scene.remove_texture(&mut *g.backend, t);
        }
    }
}
fn deform(dst: &mut Vec<Vertex>, src: &import::Primitive, palette: &[Mat4]) {
    dst.clear();
    dst.extend(src.mesh.vertices.iter().zip(&src.influences).map(|(v, i)| {
        let mut m = Mat4::ZERO;
        for (&j, w) in i.joints.iter().zip(i.weights.to_array()) {
            if w != 0. {
                m += palette[j as usize] * w;
            }
        }
        if m.w_axis.w.abs() < 1e-6 {
            return *v;
        }
        let position = m.transform_point3(v.position) / m.w_axis.w;
        let basis = glam::Mat3::from_mat4(m);
        // The cofactor columns transform normals. Normalization cancels the
        // magnitude of the determinant, preserving its sign for reflections.
        let (a, b, c) = (basis.x_axis, basis.y_axis, basis.z_axis);
        let first = b.cross(c);
        let det = a.dot(first);
        let mirrored = if det < 0. { -1. } else { 1. };
        let normal = if det.abs() > 1e-8 {
            let n = v.normal;
            ((first * n.x + c.cross(a) * n.y + a.cross(b) * n.z) * mirrored).normalize_or(v.normal)
        } else {
            v.normal
        };
        let tangent = (basis * v.tangent.truncate())
            .normalize_or_zero()
            .extend(v.tangent.w * mirrored);
        Vertex {
            position,
            normal,
            tangent,
            ..*v
        }
    }));
}
fn material(m: &import::Material, textures: &[TextureId]) -> Result<Material> {
    let image = |index: Option<usize>| {
        index
            .map(|id| textures.get(id).copied().ok_or("invalid material image"))
            .transpose()
    };
    Ok(Material {
        base_color: m
            .base_color
            .truncate()
            .max(Vec3::ZERO)
            .powf(1. / 2.2)
            .extend(m.base_color.w),
        base_color_map: image(m.base_color_texture)?,
        metallic: m.metallic,
        roughness: m.roughness,
        metallic_roughness_map: image(m.metallic_roughness_texture)?,
        normal_map: image(m.normal_texture)?,
        emissive: m.emissive,
        emissive_map: image(m.emissive_texture)?,
        occlusion_map: image(m.occlusion_texture)?,
        double_sided: m.double_sided,
        alpha_mode: match m.alpha_mode {
            import::AlphaMode::Opaque => draw3d::AlphaMode::Opaque,
            import::AlphaMode::Mask { cutoff } => draw3d::AlphaMode::Mask(cutoff),
            import::AlphaMode::Blend => draw3d::AlphaMode::Blend,
        },
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Mesh;
    #[test]
    fn sample_hermite_and_world_chain() {
        let mut scene = import::Scene::default();
        let mut n = import::Node::default();
        n.children.push(1);
        scene.nodes = vec![
            n,
            import::Node {
                local_transform: Mat4::from_translation(Vec3::Y),
                ..Default::default()
            },
        ];
        let c = Channel {
            node: 0,
            property: Property::Translation,
            interpolation: Interpolation::CubicSpline,
            times: vec![0., 2.],
            values: vec![
                Vec4::ZERO,
                Vec4::ZERO,
                Vec4::X,
                Vec4::X,
                Vec4::X * 2.,
                Vec4::ZERO,
            ],
        };
        scene.animations.push(import::Animation {
            name: "slide".into(),
            duration: 2.,
            channels: vec![c],
        });
        let mut pose = Pose::new(&scene).unwrap();
        pose.blend(
            &scene,
            PoseKey {
                from: Some(ClipSample::new(0, 1.)),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(pose.world[1].w_axis.truncate(), Vec3::new(1., 1., 0.));
        pose.blend(
            &scene,
            PoseKey {
                from: Some(ClipSample::new(0, 3.)),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(pose.world[1].w_axis.truncate(), Vec3::new(2., 1., 0.));
        pose.blend(
            &scene,
            PoseKey {
                from: Some(ClipSample::new(0, 2.)),
                to: None,
                weight: 0.25,
            },
        )
        .unwrap();
        assert_eq!(pose.world[1].w_axis.truncate(), Vec3::new(1.5, 1., 0.));
        assert!(
            pose.blend(
                &scene,
                PoseKey {
                    weight: 1.1,
                    ..Default::default()
                }
            )
            .is_err()
        );
        pose.blend(&scene, PoseKey::default()).unwrap();
        assert_eq!(pose.world[1].w_axis.truncate(), Vec3::Y);
    }
    #[test]
    fn skinning_reuses_storage_and_preserves_reflections_and_attributes() {
        let mut mesh = Mesh::cube(2.);
        mesh.vertices[0].normal = Vec3::new(1., 2., 3.).normalize();
        let src = import::Primitive {
            influences: vec![
                import::Influence {
                    joints: [0; 4],
                    weights: Vec4::X
                };
                mesh.vertices.len()
            ],
            mesh,
            material: None,
        };
        let mut out = Vec::new();
        let m = Mat4::from_scale_rotation_translation(
            Vec3::new(-1., 3., 0.4),
            Quat::from_rotation_y(1.2),
            Vec3::Y,
        );
        deform(&mut out, &src, &[m]);
        let ptr = out.as_ptr();
        for (a, b) in src.mesh.vertices.iter().zip(&out) {
            assert!(
                b.normal.abs_diff_eq(
                    m.inverse()
                        .transpose()
                        .transform_vector3(a.normal)
                        .normalize(),
                    1e-5
                )
            );
            assert_eq!(b.tangent.w, -a.tangent.w);
            assert_eq!(b.uv, a.uv);
            assert_eq!(b.color, a.color);
        }
        deform(&mut out, &src, &[Mat4::IDENTITY]);
        assert_eq!(ptr, out.as_ptr());
    }

    #[test]
    fn weighted_joint_deformation() {
        let src = import::Primitive {
            mesh: Mesh::new(vec![Vertex::default()], vec![]),
            material: None,
            influences: vec![import::Influence {
                joints: [0, 1, 0, 0],
                weights: Vec4::new(0.25, 0.75, 0., 0.),
            }],
        };
        let mut dst = Vec::new();
        deform(
            &mut dst,
            &src,
            &[Mat4::IDENTITY, Mat4::from_translation(Vec3::X * 2.)],
        );
        assert_eq!(dst[0].position, Vec3::X * 1.5);
        assert_eq!(dst[0].normal, Vec3::Y);
    }
}

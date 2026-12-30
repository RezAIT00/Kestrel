use crate::assets::Assets;
use crate::gpu::{
    self, BLEND, DOUBLE_SIDED, Instance, LitUniforms, MIRROR, Program, ShadowMap, ShadowUniforms,
};
use crate::{AlphaMode, Frustum, Material, MeshId, RenderError};
use glam::{Mat3, Mat4, Vec4};
use kestrel_geometry::Aabb;
use miniquad::{self as mq, RenderingBackend};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub calls: usize,
    pub triangles: u64,
    pub instanced: usize,
    pub visible: usize,
}

pub(crate) enum Pass<'a> {
    Shadow(Mat4),
    Color(&'a mut LitUniforms, Option<&'a ShadowMap>),
}

#[derive(Clone, Copy)]
pub(crate) struct Draw {
    pub mesh: MeshId,
    pub model: Mat4,
    pub material: Material,
}

#[derive(Clone, Copy)]
struct Item {
    source: usize,
    pipeline: usize,
    depth: f32,
}

impl Item {
    fn new(
        source: usize,
        draw: &Draw,
        bounds: Aabb,
        frustum: &Frustum,
        view_depth: Option<Vec4>,
    ) -> Result<Option<Self>, RenderError> {
        let m = draw.material;
        let blend = m.alpha_mode == AlphaMode::Blend;
        if view_depth.is_none() && (blend || !m.cast_shadows) {
            return Ok(None);
        }
        let det = Mat3::from_mat4(draw.model).determinant();
        if !draw.model.is_finite() || draw.model.row(3) != Vec4::W || !det.is_finite() || det == 0.
        {
            return Err(RenderError::InvalidTransform);
        }
        if !m.is_valid() {
            return Err(RenderError::InvalidMaterial);
        }
        let world = bounds.transformed(draw.model);
        if !world.min.is_finite() || !world.max.is_finite() {
            return Err(RenderError::InvalidTransform);
        }
        if !frustum.intersects_aabb(world.min, world.max) {
            return Ok(None);
        }
        let mut pipeline = 0;
        if det < 0. {
            pipeline |= MIRROR;
        }
        if m.double_sided {
            pipeline |= DOUBLE_SIDED;
        }
        if blend {
            pipeline |= BLEND;
        }
        let depth = view_depth.map_or(0., |axis| axis.dot(world.center().extend(1.)));
        Ok(Some(Self {
            source,
            pipeline,
            depth,
        }))
    }
}

fn order(items: &mut [Item], draws: &[Draw], shadow: bool) {
    items.sort_unstable_by(|a, b| {
        if a.pipeline & b.pipeline & BLEND != 0 {
            // Transparent draws always follow opaque draws. Preserve input
            // order for genuinely coincident transparent surfaces.
            return b.depth.total_cmp(&a.depth).then(a.source.cmp(&b.source));
        }
        let x = &draws[a.source];
        let y = &draws[b.source];
        a.pipeline
            .cmp(&b.pipeline)
            .then(x.mesh.cmp(&y.mesh))
            .then_with(|| {
                if x.material == y.material {
                    return std::cmp::Ordering::Equal;
                }
                x.material
                    .batch_material(shadow)
                    .compare(&y.material.batch_material(shadow))
            })
    });
}

fn batch_len(items: &[Item], draws: &[Draw], shadow: bool, instanced: bool) -> usize {
    let first = items[0];
    if !instanced || first.pipeline & BLEND != 0 {
        return 1;
    }
    let draw = &draws[first.source];
    let material = |d: &Draw| d.material.batch_material(shadow);
    let key = material(draw);
    1 + items[1..]
        .iter()
        .take(gpu::INSTANCE_LIMIT - 1)
        .take_while(|item| {
            let other = &draws[item.source];
            item.pipeline == first.pipeline && other.mesh == draw.mesh && material(other) == key
        })
        .count()
}

pub(crate) struct Queue {
    pub draws: Vec<Draw>,
    items: Vec<Item>,
    staging: Vec<Instance>,
    instances: Option<mq::BufferId>,
}

impl Queue {
    pub fn new(ctx: &mut dyn RenderingBackend, instanced: bool) -> Self {
        Self {
            draws: Vec::new(),
            items: Vec::new(),
            staging: Vec::new(),
            instances: instanced.then(|| {
                ctx.new_buffer(
                    mq::BufferType::VertexBuffer,
                    mq::BufferUsage::Stream,
                    mq::BufferSource::empty::<Instance>(gpu::INSTANCE_LIMIT),
                )
            }),
        }
    }

    pub fn instanced(&self) -> bool {
        self.instances.is_some()
    }

    /// Validate before starting a pass. No fallible resource lookups or
    /// camera inversions occur while an offscreen pass is open.
    pub fn prepare(
        &mut self,
        assets: &Assets,
        frustum: &Frustum,
        view_depth: Option<Vec4>,
    ) -> Result<(), RenderError> {
        self.items.clear();
        for (i, draw) in self.draws.iter().enumerate() {
            let mesh = assets
                .meshes
                .get(&draw.mesh)
                .ok_or(RenderError::MissingMesh(draw.mesh))?;
            if let Some(item) = Item::new(i, draw, mesh.bounds, frustum, view_depth)? {
                for id in draw.material.maps().into_iter().flatten() {
                    if !assets.textures.contains_key(&id) {
                        return Err(RenderError::MissingTexture(id));
                    }
                }
                self.items.push(item);
            }
        }
        order(&mut self.items, &self.draws, view_depth.is_none());
        Ok(())
    }

    pub fn execute(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        assets: &Assets,
        program: &Program,
        mut pass: Pass<'_>,
    ) -> Counts {
        let shadow = matches!(pass, Pass::Shadow(_));
        let mut counts = Counts {
            visible: self.items.len(),
            ..Default::default()
        };
        let mut previous = None;
        let mut items = self.items.as_slice();
        while let Some(first) = items.first() {
            let len = batch_len(items, &self.draws, shadow, self.instances.is_some());
            let batch = &items[..len];
            items = &items[len..];
            let draw = &self.draws[first.source];
            let mesh = &assets.meshes[&draw.mesh];
            if previous != Some(first.pipeline) {
                ctx.apply_pipeline(&program.pipelines[first.pipeline]);
                previous = Some(first.pipeline);
            }
            if let Some(buffer) = self.instances {
                self.staging.clear();
                self.staging.extend(batch.iter().map(|item| {
                    let d = &self.draws[item.source];
                    gpu::instance(d.model, d.material.base_color)
                }));
                ctx.buffer_update(buffer, mq::BufferSource::slice(&self.staging));
            }
            let model = gpu::instance(draw.model, draw.material.base_color);
            let mat = &draw.material;
            let mut textures = [assets.white; 6];
            let images = match &mut pass {
                Pass::Shadow(matrix) => {
                    let uniforms = ShadowUniforms::new(*matrix, mat, model);
                    ctx.apply_uniforms(mq::UniformsSource::table(&uniforms));
                    if let AlphaMode::Mask(_) = mat.alpha_mode {
                        textures[0] = assets.resolve(mat.base_color_map);
                    }
                    &textures[..1]
                }
                Pass::Color(uniforms, map) => {
                    let texel = map.map_or(0., |s| 1. / s.resolution as f32);
                    uniforms.set_material(mat, model, texel);
                    ctx.apply_uniforms(mq::UniformsSource::table(*uniforms));
                    for (slot, id) in textures.iter_mut().zip(mat.maps()) {
                        *slot = assets.resolve(id);
                    }
                    if let Some(s) = map {
                        textures[5] = s.color;
                    }
                    &textures[..]
                }
            };
            for part in &mesh.parts {
                let buffers = [part.vertices, self.instances.unwrap_or(part.vertices)];
                let num_buffers = if self.instances.is_some() { 2 } else { 1 };
                ctx.apply_bindings_from_slice(&buffers[..num_buffers], part.indices, images);
                ctx.draw(0, part.count, len as i32);
                counts.calls += 1;
                counts.instanced += usize::from(len > 1);
                counts.triangles += (part.count / 3) as u64 * len as u64;
            }
        }
        counts
    }

    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        if let Some(buffer) = self.instances {
            ctx.delete_buffer(buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera3D, assets::test_mesh_id};
    use glam::Vec3;

    fn draw() -> Draw {
        Draw {
            mesh: test_mesh_id(),
            material: Material::default(),
            model: Mat4::IDENTITY,
        }
    }

    fn prepare(draws: &[Draw], shadow: bool) -> Result<Vec<Item>, RenderError> {
        let camera = Camera3D::default();
        let frustum = camera.frustum().unwrap();
        let axis = (!shadow).then(|| -camera.view().row(2));
        let bounds = Aabb {
            min: -Vec3::ONE,
            max: Vec3::ONE,
        };
        let mut items = Vec::new();
        for (i, draw) in draws.iter().enumerate() {
            if let Some(item) = Item::new(i, draw, bounds, &frustum, axis)? {
                items.push(item);
            }
        }
        order(&mut items, draws, shadow);
        Ok(items)
    }

    #[test]
    fn blend_sort_is_back_to_front_with_stable_ties_after_opaque() {
        let d = draw();
        let translucent = |z, both| Draw {
            material: Material {
                alpha_mode: AlphaMode::Blend,
                double_sided: both,
                ..d.material
            },
            model: Mat4::from_translation(Vec3::Z * z),
            ..d
        };
        let draws = [
            translucent(2., false),
            translucent(-3., true),
            d,
            translucent(-3., false),
            translucent(1., true),
        ];
        let items = prepare(&draws, false).unwrap();
        assert_eq!(
            items.iter().map(|item| item.source).collect::<Vec<_>>(),
            [2, 1, 3, 4, 0]
        );
        assert_eq!(batch_len(&items[1..], &draws, false, true), 1);
        assert_eq!(prepare(&draws, true).unwrap().len(), 1);
    }

    #[test]
    fn batches_respect_material_winding_and_instance_limits() {
        let d = draw();
        let mirrored = Draw {
            model: Mat4::from_scale(Vec3::new(-1., 2., 1.)),
            ..d
        };
        let tinted = Draw {
            material: Material::color(Vec4::W),
            ..d
        };
        let metal = Draw {
            material: Material {
                metallic: 1.,
                ..d.material
            },
            ..d
        };
        let draws = [d, metal, mirrored, tinted, metal, d];
        let items = prepare(&draws, false).unwrap();
        assert_eq!(items.last().unwrap().pipeline, MIRROR);
        let a = batch_len(&items, &draws, false, true);
        let b = batch_len(&items[a..], &draws, false, true);
        assert_eq!((a.min(b), a.max(b)), (2, 3));
        assert_eq!(batch_len(&items, &draws, false, false), 1);
        let casters = prepare(&draws, true).unwrap();
        assert_eq!(batch_len(&casters, &draws, true, true), 5);
        let draws = vec![d; gpu::INSTANCE_LIMIT + 7];
        let items = prepare(&draws, false).unwrap();
        assert_eq!(batch_len(&items, &draws, false, true), gpu::INSTANCE_LIMIT);
        assert_eq!(
            batch_len(&items[gpu::INSTANCE_LIMIT..], &draws, false, true),
            7
        );
    }

    #[test]
    fn culling_and_shadow_relevance() {
        let d = draw();
        let draws = [
            Draw {
                model: Mat4::from_translation(Vec3::X * 100.),
                ..d
            },
            Draw {
                material: Material {
                    cast_shadows: false,
                    ..d.material
                },
                ..d
            },
            Draw {
                material: Material {
                    alpha_mode: AlphaMode::Mask(0.5),
                    ..d.material
                },
                ..d
            },
            d,
        ];
        assert_eq!(prepare(&draws, false).unwrap().len(), 3);
        let casters = prepare(&draws, true).unwrap();
        assert_eq!(casters.len(), 2);
        assert_eq!(batch_len(&casters, &draws, true, true), 1);
    }

    #[test]
    fn non_affine_singular_and_bad_materials_are_rejected() {
        let d = draw();
        for model in [
            Mat4::NAN,
            Mat4::from_scale(Vec3::new(1., 0., 1.)),
            Camera3D::default().view_projection(),
        ] {
            assert!(matches!(
                prepare(&[Draw { model, ..d }], false),
                Err(RenderError::InvalidTransform)
            ));
        }
        for alpha_mode in [
            AlphaMode::Mask(f32::NAN),
            AlphaMode::Mask(-1.),
            AlphaMode::Mask(1.5),
        ] {
            let bad = Draw {
                material: Material {
                    alpha_mode,
                    ..d.material
                },
                ..d
            };
            assert!(matches!(
                prepare(&[bad], false),
                Err(RenderError::InvalidMaterial)
            ));
        }
    }
}

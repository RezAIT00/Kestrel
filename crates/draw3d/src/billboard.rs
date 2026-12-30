//! Streamed sprites. All corners share the same view depth, so a stable
//! back-to-front ordering is sufficient even with depth writes enabled.
use crate::{Camera3D, Frustum, RenderError, TextureId, assets::Assets, gpu, queue::Counts};
use glam::{Vec2, Vec3, Vec4};
use miniquad::{self as mq, RenderingBackend};

// Fits 16-bit indices on WebGL 1. Consecutive batches reuse both GPU buffers.
const QUADS: usize = 4096;
type Vertex = [f32; 12];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BillboardBlend {
    #[default]
    Alpha,
    Additive,
}

/// Unlit camera-facing quad in world units. UV origin is the top left.
/// Softness 0 draws the entire rectangle, (0, 1] produces a disc with a
/// fractional feathered edge. Color is straight-alpha RGBA.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Billboard {
    pub position: Vec3,
    pub size: Vec2,
    pub rotation: f32,
    pub color: Vec4,
    pub texture: Option<TextureId>,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
    pub softness: f32,
    pub blend: BillboardBlend,
}

impl Default for Billboard {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            size: Vec2::ONE,
            rotation: 0.,
            color: Vec4::ONE,
            texture: None,
            uv_min: Vec2::ZERO,
            uv_max: Vec2::ONE,
            softness: 0.,
            blend: BillboardBlend::Alpha,
        }
    }
}

impl Billboard {
    fn valid(self) -> bool {
        self.position.is_finite()
            && self.size.min_element() >= 0.
            && self.size.length().is_finite()
            && self.rotation.is_finite()
            && self.color.is_finite()
            && self.uv_min.is_finite()
            && self.uv_max.is_finite()
            && (0. ..=1.).contains(&self.softness)
    }
    fn state(self) -> (Option<TextureId>, BillboardBlend) {
        (self.texture, self.blend)
    }
    fn vertices(self, right: Vec3, up: Vec3) -> [Vertex; 4] {
        let (sin, cos) = self.rotation.sin_cos();
        let r = (right * cos + up * sin) * (self.size.x * 0.5);
        let u = (up * cos - right * sin) * (self.size.y * 0.5);
        let base = self.position;
        let tint = self.color;
        let v = |p: Vec3, uv: Vec2, x: f32, y: f32| {
            [
                p.x,
                p.y,
                p.z,
                tint.x,
                tint.y,
                tint.z,
                tint.w,
                uv.x,
                uv.y,
                x,
                y,
                self.softness,
            ]
        };
        [
            v(base - r + u, self.uv_min, -1., 1.),
            v(
                base - r - u,
                Vec2::new(self.uv_min.x, self.uv_max.y),
                -1.,
                -1.,
            ),
            v(base + r - u, self.uv_max, 1., -1.),
            v(
                base + r + u,
                Vec2::new(self.uv_max.x, self.uv_min.y),
                1.,
                1.,
            ),
        ]
    }
}

#[derive(Default)]
pub(crate) struct Batch {
    pub draws: Vec<Billboard>,
    order: Vec<(f32, usize)>,
    staging: Vec<Vertex>,
    resources: Option<Buffers>,
}

impl Batch {
    fn sort(
        &mut self,
        camera: &Camera3D,
        frustum: &Frustum,
        valid_texture: impl Fn(TextureId) -> bool,
    ) -> Result<(), RenderError> {
        self.order.clear();
        let view_z = camera.view().row(2);
        for (i, quad) in self.draws.iter().enumerate() {
            if !quad.valid() {
                return Err(RenderError::InvalidBillboard);
            }
            if let Some(id) = quad.texture
                && !valid_texture(id)
            {
                return Err(RenderError::MissingTexture(id));
            }
            if quad.color.w <= 0.
                || quad.size.min_element() == 0.
                || !frustum.intersects_sphere(quad.position, quad.size.length() * 0.5)
            {
                continue;
            }
            self.order.push((view_z.dot(quad.position.extend(1.)), i));
        }
        // -Z faces the viewer's forward direction. Explicit ties avoid a
        // stable sort's allocation and preserve the author's submission order.
        self.order
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        Ok(())
    }

    pub fn prepare(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        assets: &Assets,
        camera: &Camera3D,
        frustum: &Frustum,
    ) -> Result<(), RenderError> {
        self.sort(camera, frustum, |id| assets.textures.contains_key(&id))?;
        if !self.order.is_empty() && self.resources.is_none() {
            self.resources = Some(Buffers::new(ctx)?);
        }
        Ok(())
    }

    pub fn execute(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        assets: &Assets,
        camera: &Camera3D,
    ) -> Counts {
        let Some(gpu) = self.resources.as_ref() else {
            return Counts::default();
        };
        if self.order.is_empty() {
            return Counts::default();
        }
        let mut stats = Counts {
            visible: self.order.len(),
            triangles: 2 * self.order.len() as u64,
            ..Counts::default()
        };
        let view = camera.view();
        let (right, up) = (view.row(0).truncate(), view.row(1).truncate());
        let vp = camera.view_projection().to_cols_array();
        for batch in self.order.chunks(QUADS) {
            self.staging.clear();
            for &(_, i) in batch {
                self.staging.extend(self.draws[i].vertices(right, up));
            }
            ctx.buffer_update(gpu.vertices, mq::BufferSource::slice(&self.staging));
            let mut first = 0;
            while first < batch.len() {
                let state = self.draws[batch[first].1].state();
                let mut end = first + 1;
                while end < batch.len() && self.draws[batch[end].1].state() == state {
                    end += 1;
                }
                let index = usize::from(state.1 == BillboardBlend::Additive);
                ctx.apply_pipeline(&gpu.pipelines[index]);
                ctx.apply_uniforms(mq::UniformsSource::table(&vp));
                ctx.apply_bindings_from_slice(
                    &[gpu.vertices],
                    gpu.indices,
                    &[assets.resolve(state.0)],
                );
                ctx.draw((6 * first) as i32, (6 * (end - first)) as i32, 1);
                stats.calls += 1;
                first = end;
            }
        }
        stats
    }
    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        if let Some(gpu) = self.resources {
            ctx.delete_buffer(gpu.vertices);
            ctx.delete_buffer(gpu.indices);
            for pipeline in gpu.pipelines {
                ctx.delete_pipeline(pipeline);
            }
            ctx.delete_shader(gpu.shader);
        }
    }
}

struct Buffers {
    vertices: mq::BufferId,
    indices: mq::BufferId,
    shader: mq::ShaderId,
    pipelines: [mq::Pipeline; 2],
}

impl Buffers {
    fn new(ctx: &mut dyn RenderingBackend) -> Result<Self, RenderError> {
        use mq::{
            BlendFactor, BlendState, BlendValue::SourceAlpha, Equation, VertexAttribute,
            VertexFormat::*,
        };
        let gl = gpu::shader_version(ctx)?;
        let source = mq::ShaderSource::Glsl {
            vertex: &format!("{gl}{}", include_str!("billboard.vert")),
            fragment: &format!(
                "{gl}{}\n{}",
                include_str!("fragment.glsl"),
                include_str!("billboard.frag")
            ),
        };
        let metadata = mq::ShaderMeta {
            uniforms: mq::UniformBlockLayout {
                uniforms: vec![mq::UniformDesc::new("u_vp", mq::UniformType::Mat4)],
            },
            images: vec!["u_texture".into()],
        };
        let shader = ctx
            .new_shader(source, metadata)
            .map_err(RenderError::Shader)?;
        let attributes = [
            VertexAttribute::new("a_position", Float3),
            VertexAttribute::new("a_color", Float4),
            VertexAttribute::new("a_uv", Float2),
            VertexAttribute::new("a_mask", Float3),
        ];
        let over = BlendFactor::OneMinusValue(SourceAlpha);
        let pipelines = [over, BlendFactor::One].map(|dst| {
            ctx.new_pipeline(
                &[mq::BufferLayout::default()],
                &attributes,
                shader,
                mq::PipelineParams {
                    depth_test: mq::Comparison::LessOrEqual,
                    depth_write: true,
                    color_blend: Some(BlendState::new(
                        Equation::Add,
                        BlendFactor::Value(SourceAlpha),
                        dst,
                    )),
                    alpha_blend: Some(BlendState::new(Equation::Add, BlendFactor::One, over)),
                    ..Default::default()
                },
            )
        });
        let vertices = ctx.new_buffer(
            mq::BufferType::VertexBuffer,
            mq::BufferUsage::Stream,
            mq::BufferSource::empty::<Vertex>(QUADS * 4),
        );
        let indices: Vec<u16> = (0..QUADS as u16)
            .flat_map(|i| {
                let a = i * 4;
                [a, a + 1, a + 2, a, a + 2, a + 3]
            })
            .collect();
        let indices = ctx.new_buffer(
            mq::BufferType::IndexBuffer,
            mq::BufferUsage::Immutable,
            mq::BufferSource::slice(&indices),
        );
        Ok(Self {
            vertices,
            indices,
            shader,
            pipelines,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorts_visible_quads_and_filters_empty_ones() {
        let mut b = Batch::default();
        let cam = Camera3D::default();
        for z in [1., 0., 7., -0.5, 1.] {
            b.draws.push(Billboard {
                position: Vec3::Z * z,
                ..Billboard::default()
            });
        }
        b.draws.push(Billboard {
            size: Vec2::ZERO,
            ..Billboard::default()
        });
        b.sort(&cam, &cam.frustum().unwrap(), |_| true).unwrap();
        assert_eq!(
            b.order.iter().map(|k| k.1).collect::<Vec<_>>(),
            [3, 1, 0, 4]
        );
        b.draws[0].softness = 1.1;
        assert!(matches!(
            b.sort(&cam, &cam.frustum().unwrap(), |_| true),
            Err(RenderError::InvalidBillboard)
        ));
    }
    #[test]
    fn rotated_quad_faces_camera_and_preserves_uv() {
        let q = Billboard {
            position: Vec3::new(1., 2., 3.),
            size: Vec2::new(4., 2.),
            rotation: std::f32::consts::FRAC_PI_2,
            ..Billboard::default()
        };
        let vertices = q.vertices(Vec3::X, Vec3::Z);
        let p = |v: Vertex| Vec3::from_slice(&v[..3]);
        assert!(p(vertices[0]).abs_diff_eq(Vec3::new(0., 2., 1.), 1e-5));
        assert_eq!(&vertices[0][7..9], &[0., 0.]);
        assert_eq!(&vertices[2][7..9], &[1., 1.]);
        for v in vertices {
            assert_eq!(v[1], 2.);
        }
    }
}

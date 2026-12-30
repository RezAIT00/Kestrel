use crate::{
    Camera3D, Lighting, MAX_POINT_LIGHTS, Material, Projection, RenderError, ShadowSettings,
};
use glam::{Mat4, Vec3, Vec4};
use miniquad::{
    self as mq, RenderingBackend, UniformDesc, UniformType, VertexAttribute, VertexFormat,
};

pub(crate) const INSTANCE_LIMIT: usize = 1024;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Instance {
    rows: [[f32; 4]; 3],
    tint: [f32; 4],
}

pub(crate) fn instance(model: Mat4, tint: Vec4) -> Instance {
    Instance {
        rows: [
            model.row(0).to_array(),
            model.row(1).to_array(),
            model.row(2).to_array(),
        ],
        tint: tint.to_array(),
    }
}

const ATTRIBUTES: [VertexAttribute; 8] = [
    VertexAttribute::new("a_position_u", VertexFormat::Float4),
    VertexAttribute::new("a_normal_v", VertexFormat::Float4),
    VertexAttribute::new("a_color", VertexFormat::Float4),
    VertexAttribute::new("a_tangent", VertexFormat::Float4),
    VertexAttribute::with_buffer("a_row0", VertexFormat::Float4, 1),
    VertexAttribute::with_buffer("a_row1", VertexFormat::Float4, 1),
    VertexAttribute::with_buffer("a_row2", VertexFormat::Float4, 1),
    VertexAttribute::with_buffer("a_tint", VertexFormat::Float4, 1),
];

fn metadata(shadow: bool, instanced: bool) -> mq::ShaderMeta {
    let vector = |name| UniformDesc::new(name, UniformType::Float4);
    let matrix = |name| UniformDesc::new(name, UniformType::Mat4);
    let mut uniforms = vec![matrix("u_view_proj"), vector("u_uv")];
    let mut images = vec!["t_base".to_owned()];
    if shadow {
        uniforms.push(UniformDesc::new("u_cutoff", UniformType::Float1));
    } else {
        uniforms.extend([
            matrix("u_light_proj"),
            vector("u_eye"),
            vector("u_to_eye"),
            vector("u_surface"),
            vector("u_emission"),
            vector("u_sun"),
            vector("u_light"),
            vector("u_ambient"),
            vector("u_fog"),
            vector("u_lamps[0]").array(MAX_POINT_LIGHTS),
            vector("u_powers[0]").array(MAX_POINT_LIGHTS),
        ]);
        images.extend(
            ["t_normal", "t_mr", "t_emissive", "t_occlusion", "t_shadow"].map(String::from),
        );
    }
    if !instanced {
        uniforms.extend(["a_row0", "a_row1", "a_row2", "a_tint"].map(vector));
    }
    mq::ShaderMeta {
        uniforms: mq::UniformBlockLayout { uniforms },
        images,
    }
}

pub(crate) struct Program {
    pub pipelines: Vec<mq::Pipeline>,
    shader: mq::ShaderId,
}

pub(crate) fn shader_version(ctx: &dyn RenderingBackend) -> Result<&'static str, RenderError> {
    let info = ctx.info();
    if info.backend != mq::Backend::OpenGl {
        return Err(RenderError::UnsupportedBackend);
    }
    Ok(
        if cfg!(target_arch = "wasm32") || info.gl_version_string.contains("OpenGL ES") {
            "#version 100\n"
        } else if info.glsl_support.v330 || info.glsl_support.v150 {
            "#version 150\n"
        } else {
            "#version 120\n"
        },
    )
}

impl Program {
    pub fn new(
        ctx: &mut dyn RenderingBackend,
        shadow: bool,
        instanced: bool,
    ) -> Result<Self, RenderError> {
        let version = shader_version(ctx)?;
        let mut vertex = version.to_owned();
        if instanced {
            vertex.push_str("#define INSTANCED\n");
        }
        if shadow {
            vertex.push_str("#define SHADOW_PASS\n");
        }
        vertex.push_str(include_str!("mesh.vert"));
        let fragment = format!(
            "{version}{}\n{}",
            include_str!("fragment.glsl"),
            if shadow {
                include_str!("shadow.frag")
            } else {
                include_str!("lit.frag")
            }
        );
        let shader = ctx
            .new_shader(
                mq::ShaderSource::Glsl {
                    vertex: &vertex,
                    fragment: &fragment,
                },
                metadata(shadow, instanced),
            )
            .map_err(RenderError::Shader)?;
        let layouts = [
            mq::BufferLayout::default(),
            mq::BufferLayout {
                step_func: mq::VertexStep::PerInstance,
                ..Default::default()
            },
        ];
        let pipelines = (0..if shadow { 4 } else { 8 })
            .map(|key| {
                ctx.new_pipeline(
                    &layouts[..if instanced { 2 } else { 1 }],
                    &ATTRIBUTES[..if instanced { 8 } else { 4 }],
                    shader,
                    pipeline_params(key),
                )
            })
            .collect();
        Ok(Self { shader, pipelines })
    }

    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        for pipeline in self.pipelines {
            ctx.delete_pipeline(pipeline);
        }
        ctx.delete_shader(self.shader);
    }
}

pub(crate) const MIRROR: usize = 1;
pub(crate) const DOUBLE_SIDED: usize = 2;
pub(crate) const BLEND: usize = 4;

fn pipeline_params(key: usize) -> mq::PipelineParams {
    use mq::{BlendFactor, BlendState, BlendValue::SourceAlpha, Equation};
    let blend = key & BLEND != 0;
    let dst = BlendFactor::OneMinusValue(SourceAlpha);
    mq::PipelineParams {
        cull_face: if key & DOUBLE_SIDED != 0 {
            mq::CullFace::Nothing
        } else {
            mq::CullFace::Back
        },
        front_face_order: if key & MIRROR != 0 {
            mq::FrontFaceOrder::Clockwise
        } else {
            mq::FrontFaceOrder::CounterClockwise
        },
        depth_test: mq::Comparison::LessOrEqual,
        // On miniquad GL, turning this off disables depth testing as well.
        depth_write: true,
        color_blend: blend
            .then(|| BlendState::new(Equation::Add, BlendFactor::Value(SourceAlpha), dst)),
        alpha_blend: blend.then(|| BlendState::new(Equation::Add, BlendFactor::One, dst)),
        ..Default::default()
    }
}

pub(crate) struct ShadowMap {
    pub pass: mq::RenderPass,
    pub color: mq::TextureId,
    pub resolution: u32,
}

impl ShadowMap {
    pub fn new(ctx: &mut dyn RenderingBackend, resolution: u32) -> Self {
        let params = mq::TextureParams {
            width: resolution,
            height: resolution,
            min_filter: mq::FilterMode::Nearest,
            mag_filter: mq::FilterMode::Nearest,
            ..Default::default()
        };
        let color = ctx.new_render_texture(params);
        let depth = ctx.new_render_texture(mq::TextureParams {
            format: mq::TextureFormat::Depth,
            ..params
        });
        let pass = ctx.new_render_pass(color, Some(depth));
        Self {
            pass,
            color,
            resolution,
        }
    }

    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        // miniquad's GL backend also deletes both attachments.
        ctx.delete_render_pass(self.pass);
    }
}

fn uv(m: &Material) -> [f32; 4] {
    [m.uv_scale.x, m.uv_scale.y, m.uv_offset.x, m.uv_offset.y]
}

// Match metadata order exactly. The final model rows are read only by the
// non-instanced program. Arrays guarantee no alignment gaps between fields.
#[repr(C)]
pub(crate) struct ShadowUniforms {
    view_proj: [f32; 16],
    uv: [f32; 4],
    cutoff: f32,
    model: Instance,
}

impl ShadowUniforms {
    pub fn new(view_proj: Mat4, mat: &Material, model: Instance) -> Self {
        Self {
            view_proj: view_proj.to_cols_array(),
            uv: uv(mat),
            cutoff: mat.alpha_mode.cutoff(),
            model,
        }
    }
}

#[repr(C)]
pub(crate) struct LitUniforms {
    view_proj: [f32; 16],
    uv: [f32; 4],
    light_proj: [f32; 16],
    eye: [f32; 4],
    to_eye: [f32; 4],
    surface: [f32; 4],
    emission: [f32; 4],
    sun: [f32; 4],
    light: [f32; 4],
    ambient: [f32; 4],
    fog: [f32; 4],
    lamps: [[f32; 4]; MAX_POINT_LIGHTS],
    powers: [[f32; 4]; MAX_POINT_LIGHTS],
    model: Instance,
}

impl LitUniforms {
    pub fn new(
        camera: &Camera3D,
        lights: &Lighting,
        shadow: Option<(Mat4, ShadowSettings)>,
    ) -> Self {
        let mut lamps = [[0.; 4]; MAX_POINT_LIGHTS];
        let mut powers = [[0.; 4]; MAX_POINT_LIGHTS];
        for (i, p) in lights.points.iter().take(MAX_POINT_LIGHTS).enumerate() {
            lamps[i] = p.position.extend(p.range.recip()).to_array();
            powers[i] = (p.color * p.intensity)
                .max(Vec3::ZERO)
                .extend(0.)
                .to_array();
        }
        let ortho = matches!(camera.projection, Projection::Orthographic { .. });
        let bias = shadow.map_or(0., |(_, s)| s.bias);
        let sun = lights.sun;
        Self {
            view_proj: camera.view_projection().to_cols_array(),
            uv: [0.; 4],
            light_proj: shadow.map_or(Mat4::IDENTITY, |(m, _)| m).to_cols_array(),
            eye: camera.eye.extend(ortho as u8 as f32).to_array(),
            to_eye: (camera.eye - camera.target)
                .normalize()
                .extend(0.)
                .to_array(),
            surface: [0.; 4],
            emission: [0.; 4],
            sun: (-sun.direction.normalize()).extend(bias).to_array(),
            light: (sun.color * sun.intensity)
                .max(Vec3::ZERO)
                .extend(0.)
                .to_array(),
            ambient: lights
                .ambient
                .max(Vec3::ZERO)
                .extend(lights.exposure)
                .to_array(),
            fog: lights
                .fog
                .map_or([0.; 4], |fog| fog.color.extend(fog.density).to_array()),
            lamps,
            powers,
            model: Instance::default(),
        }
    }

    pub fn set_material(&mut self, mat: &Material, model: Instance, texel: f32) {
        self.uv = uv(mat);
        self.surface = [
            mat.metallic,
            mat.roughness,
            if mat.normal_map.is_some() {
                mat.normal_scale
            } else {
                0.
            },
            mat.alpha_mode.cutoff(),
        ];
        self.emission = mat
            .emissive
            .max(Vec3::ZERO)
            .extend(mat.unlit as u8 as f32)
            .to_array();
        self.light[3] = if mat.receive_shadows { texel } else { 0. };
        self.model = model;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlphaMode, PointLight};
    use glam::{Quat, Vec3, Vec4};

    #[test]
    fn attribute_and_uniform_layouts_match_the_gpu() {
        for shadow in [true, false] {
            for instanced in [true, false] {
                let meta = metadata(shadow, instanced);
                let bytes: usize = meta
                    .uniforms
                    .uniforms
                    .iter()
                    .map(|u| u.uniform_type.size() * u.array_count)
                    .sum();
                let layout = if shadow {
                    size_of::<ShadowUniforms>()
                } else {
                    size_of::<LitUniforms>()
                };
                assert_eq!(
                    bytes + if instanced { size_of::<Instance>() } else { 0 },
                    layout
                );
                assert_eq!(meta.images.len(), if shadow { 1 } else { 6 });
            }
        }
        assert_eq!(ATTRIBUTES.len(), 8);
        assert_eq!(
            ATTRIBUTES[..4]
                .iter()
                .map(|a| a.format.size_bytes())
                .sum::<i32>(),
            64
        );
        assert_eq!(
            ATTRIBUTES[4..]
                .iter()
                .map(|a| a.format.size_bytes())
                .sum::<i32>(),
            64
        );
        assert_eq!(size_of::<Instance>(), 64);
    }

    #[test]
    fn affine_rows_keep_translation_and_nonuniform_scale() {
        let m = Mat4::from_scale_rotation_translation(
            Vec3::new(1., -2., 4.),
            Quat::from_rotation_y(1.),
            Vec3::new(3., 0., -1.),
        );
        let point = Vec3::new(2., 1., -2.);
        let transformed = instance(m, Vec4::ONE)
            .rows
            .map(|row| Vec4::from_array(row).dot(point.extend(1.)));
        assert!(Vec3::from_array(transformed).abs_diff_eq(m.transform_point3(point), 1e-5));
    }

    #[test]
    fn uniform_packing_selects_four_lights_and_resets_material_state() {
        let lights = Lighting {
            points: (1..=6)
                .map(|i| PointLight {
                    intensity: i as f32,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut uniforms = LitUniforms::new(&Camera3D::default(), &lights, None);
        assert_eq!(uniforms.powers[3], [4., 4., 4., 0.]);
        let mat = Material {
            alpha_mode: AlphaMode::Mask(0.33),
            unlit: true,
            receive_shadows: false,
            ..Default::default()
        };
        let model = instance(Mat4::IDENTITY, Vec4::ONE);
        uniforms.set_material(&mat, model, 0.01);
        assert_eq!(uniforms.surface[3], 0.33);
        assert_eq!(uniforms.light[3], 0.);
        assert_eq!(uniforms.emission[3], 1.);
        uniforms.set_material(&Material::default(), model, 0.01);
        assert_eq!(uniforms.surface[3], -1.);
        assert_eq!(uniforms.light[3], 0.01);
        assert_eq!(uniforms.emission[3], 0.);
        assert_eq!(uniforms.surface[2], 0.);
    }

    #[test]
    fn pipeline_keys_control_winding_culling_and_transparency() {
        let blend = pipeline_params(MIRROR | DOUBLE_SIDED | BLEND);
        assert_eq!(blend.front_face_order, mq::FrontFaceOrder::Clockwise);
        assert_eq!(blend.cull_face, mq::CullFace::Nothing);
        assert!(blend.alpha_blend.is_some() && blend.color_blend.is_some());
        let default = pipeline_params(0);
        assert!(default.depth_write && default.color_blend.is_none());
        assert_eq!(default.cull_face, mq::CullFace::Back);
        assert_eq!(
            default.front_face_order,
            mq::FrontFaceOrder::CounterClockwise
        );
    }
}

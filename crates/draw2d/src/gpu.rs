use crate::{
    BlendMode, DrawError, DrawList, DrawStats, Rect, TextureId, Vertex2D, builtin_image,
    list::{MAX_INDICES, MAX_VERTICES},
};
use glam::Vec2;
use kestrel_geometry::Image;
use miniquad::{self as mq, RenderingBackend};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    Nearest,
    Linear,
}

/// GL resources for one miniquad backend. All methods must use that same
/// backend. Call [Self::destroy] while the context is still alive.
#[must_use]
pub struct Renderer2D {
    shader: mq::ShaderId,
    alpha: mq::Pipeline,
    additive: mq::Pipeline,
    vertices: mq::BufferId,
    indices: mq::BufferId,
    textures: HashMap<TextureId, mq::TextureId>,
    next_id: u64,
}

impl Renderer2D {
    /// Creates the two blend pipelines and reusable vertex and index buffers.
    pub fn new(ctx: &mut dyn RenderingBackend) -> Result<Self, DrawError> {
        let info = ctx.info();
        if info.backend != mq::Backend::OpenGl {
            return Err(DrawError::UnsupportedBackend);
        }
        let source = if info.glsl_support.v330 || info.glsl_support.v150 {
            GL_CORE
        } else if cfg!(target_arch = "wasm32") || info.gl_version_string.contains("OpenGL ES") {
            GLES
        } else {
            GL_LEGACY
        };
        let shader = ctx
            .new_shader(
                source,
                mq::ShaderMeta {
                    images: vec!["u_image".into()],
                    uniforms: mq::UniformBlockLayout {
                        uniforms: vec![mq::UniformDesc::new("u_scale", mq::UniformType::Float2)],
                    },
                },
            )
            .map_err(DrawError::Shader)?;
        let alpha = pipeline(ctx, shader, BlendMode::Alpha);
        let additive = pipeline(ctx, shader, BlendMode::Additive);
        let vertices = ctx.new_buffer(
            mq::BufferType::VertexBuffer,
            mq::BufferUsage::Stream,
            mq::BufferSource::empty::<Vertex2D>(MAX_VERTICES),
        );
        let indices = ctx.new_buffer(
            mq::BufferType::IndexBuffer,
            mq::BufferUsage::Stream,
            mq::BufferSource::empty::<u16>(MAX_INDICES),
        );
        let atlas = create_texture(ctx, &builtin_image(), Filter::Nearest);
        Ok(Self {
            shader,
            alpha,
            additive,
            vertices,
            indices,
            textures: HashMap::from([(TextureId::BUILTIN, atlas)]),
            next_id: 1,
        })
    }

    /// Allocates a renderer-local key. Automatically assigned IDs are never reused.
    pub fn upload(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        image: &Image,
        filter: Filter,
    ) -> Result<TextureId, DrawError> {
        validate_image(image)?;
        let id = TextureId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(DrawError::TextureIdsExhausted)?;
        self.textures.insert(id, create_texture(ctx, image, filter));
        Ok(id)
    }

    /// Replaces the texels of an existing upload with an image of identical size.
    pub fn update_texture(
        &self,
        ctx: &mut dyn RenderingBackend,
        id: TextureId,
        image: &Image,
    ) -> Result<(), DrawError> {
        if id == TextureId::BUILTIN {
            return Err(DrawError::ReservedTexture);
        }
        let texture = *self
            .textures
            .get(&id)
            .ok_or(DrawError::UnknownTexture(id))?;
        validate_image(image)?;
        if ctx.texture_size(texture) != (image.width, image.height) {
            return Err(DrawError::InvalidImage);
        }
        ctx.texture_update(texture, &image.rgba);
        Ok(())
    }

    /// Immediately invalidates this key for every recorded list.
    pub fn remove_texture(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        id: TextureId,
    ) -> Result<(), DrawError> {
        if id == TextureId::BUILTIN {
            return Err(DrawError::ReservedTexture);
        }
        let texture = self
            .textures
            .remove(&id)
            .ok_or(DrawError::UnknownTexture(id))?;
        ctx.delete_texture(texture);
        Ok(())
    }

    /// Draw into the host's active pass. Selects the full framebuffer viewport
    /// and leaves the scissor full-size. Errors occur before any draws. Returned
    /// vertex/index/chunk counts track uploads. Triangle and draw call counts
    /// exclude batches whose scissor is entirely outside the framebuffer.
    pub fn draw(
        &self,
        ctx: &mut dyn RenderingBackend,
        list: &DrawList,
        size: Vec2,
    ) -> Result<DrawStats, DrawError> {
        let [width, height] = viewport(size)?;
        for batch in list.batches() {
            if !self.textures.contains_key(&batch.texture) {
                return Err(DrawError::UnknownTexture(batch.texture));
            }
        }
        let mut stats = list.stats();
        if list.is_empty() {
            return Ok(stats);
        }
        let full = [0, 0, width, height];
        let mut active_clip = None;
        let mut active_pipeline = None;
        let mut active_texture = None;
        let scale = [2. / width as f32, -2. / height as f32];
        ctx.apply_viewport(0, 0, width, height);
        for chunk in list.chunks() {
            ctx.buffer_update(
                self.vertices,
                mq::BufferSource::slice(&list.vertices()[chunk.vertices.clone()]),
            );
            ctx.buffer_update(
                self.indices,
                mq::BufferSource::slice(&list.indices()[chunk.indices.clone()]),
            );
            for batch in &list.batches()[chunk.batches.clone()] {
                let Some(scissor) = scissor(batch.clip, width, height) else {
                    stats.draw_calls -= 1;
                    stats.triangles -= batch.indices.len() / 3;
                    continue;
                };
                let pipeline = match batch.blend {
                    BlendMode::Alpha => self.alpha,
                    BlendMode::Additive => self.additive,
                };
                if active_pipeline != Some(pipeline) {
                    ctx.apply_pipeline(&pipeline);
                    ctx.apply_uniforms(mq::UniformsSource::table(&scale));
                    active_pipeline = Some(pipeline);
                    active_texture = None;
                }
                if active_clip != Some(scissor) {
                    let [x, y, w, h] = scissor;
                    ctx.apply_scissor_rect(x, y, w, h);
                    active_clip = Some(scissor);
                }
                if active_texture != Some(batch.texture) {
                    ctx.apply_bindings_from_slice(
                        &[self.vertices],
                        self.indices,
                        &[self.textures[&batch.texture]],
                    );
                    active_texture = Some(batch.texture);
                }
                let offset = batch.indices.start - chunk.indices.start;
                ctx.draw(offset as i32, batch.indices.len() as i32, 1);
            }
        }
        if active_clip != Some(full) {
            ctx.apply_scissor_rect(0, 0, width, height);
        }
        Ok(stats)
    }

    /// Releases every owned GL resource, including live image uploads.
    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        for texture in self.textures.into_values() {
            ctx.delete_texture(texture);
        }
        ctx.delete_buffer(self.vertices);
        ctx.delete_buffer(self.indices);
        ctx.delete_pipeline(self.additive);
        ctx.delete_pipeline(self.alpha);
        ctx.delete_shader(self.shader);
    }
}

fn validate_image(image: &Image) -> Result<(), DrawError> {
    if image.rgba.len() > i32::MAX as usize {
        return Err(DrawError::InvalidImage);
    }
    image.validate().map_err(|_| DrawError::InvalidImage)
}

fn create_texture(ctx: &mut dyn RenderingBackend, image: &Image, filter: Filter) -> mq::TextureId {
    let mode = match filter {
        Filter::Nearest => mq::FilterMode::Nearest,
        Filter::Linear => mq::FilterMode::Linear,
    };
    ctx.new_texture_from_data_and_format(
        &image.rgba,
        mq::TextureParams {
            width: image.width,
            height: image.height,
            min_filter: mode,
            mag_filter: mode,
            ..Default::default()
        },
    )
}

fn viewport(size: Vec2) -> Result<[i32; 2], DrawError> {
    let size = size.round();
    if !size.is_finite() || size.min_element() < 1. || size.max_element() >= i32::MAX as f32 {
        return Err(DrawError::InvalidViewport);
    }
    Ok([size.x as i32, size.y as i32])
}

/// Round outwards and switch from top-left coordinates to GL's lower-left origin.
fn scissor(clip: Option<Rect>, w: i32, h: i32) -> Option<[i32; 4]> {
    let Some(clip) = clip else {
        return Some([0, 0, w, h]);
    };
    let r = clip.intersection(Rect::new(0., 0., w as f32, h as f32));
    if r.is_empty() {
        return None;
    }
    let lo = r.min().floor().as_ivec2();
    let hi = r.max().ceil().as_ivec2();
    Some([lo.x, h - hi.y, hi.x - lo.x, hi.y - lo.y])
}

fn pipeline(
    ctx: &mut dyn RenderingBackend,
    shader: mq::ShaderId,
    blend: BlendMode,
) -> mq::Pipeline {
    use mq::{
        BlendFactor::*, BlendState, BlendValue::SourceAlpha, Equation::Add,
        VertexAttribute as Attr, VertexFormat::*,
    };
    let (dst, alpha_src) = match blend {
        BlendMode::Alpha => (OneMinusValue(SourceAlpha), One),
        BlendMode::Additive => (One, Zero),
    };
    ctx.new_pipeline(
        &[mq::BufferLayout::default()],
        &[
            Attr::new("a_position", Float2),
            Attr::new("a_uv", Float2),
            Attr::new("a_color", Byte4),
        ],
        shader,
        mq::PipelineParams {
            color_blend: Some(BlendState::new(Add, Value(SourceAlpha), dst)),
            alpha_blend: Some(BlendState::new(Add, alpha_src, dst)),
            ..Default::default()
        },
    )
}

// miniquad supplies Byte4 as unnormalized floats. GL 3.2+ core needs the
// newer syntax, while ES 2 / WebGL1 use attributes and varyings.
const GL_CORE: mq::ShaderSource<'static> = mq::ShaderSource::Glsl {
    vertex: r#"#version 150
in vec2 a_position;
in vec2 a_uv;
in vec4 a_color;
uniform vec2 u_scale;
out vec2 v_uv;
out vec4 v_color;
void main() {
    gl_Position = vec4(a_position * u_scale + vec2(-1.0, 1.0), 0.0, 1.0);
    v_uv = a_uv;
    v_color = a_color / 255.0;
}
"#,
    fragment: r#"#version 150
uniform sampler2D u_image;
in vec2 v_uv;
in vec4 v_color;
out vec4 frag_color;
void main() {
    frag_color = texture(u_image, v_uv) * v_color;
}
"#,
};

macro_rules! legacy_shader {
    ($version:literal) => {
        mq::ShaderSource::Glsl {
            vertex: concat!(
                $version,
                r#"
attribute vec2 a_position;
attribute vec2 a_uv;
attribute vec4 a_color;
uniform vec2 u_scale;
#ifdef GL_ES
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#endif
varying vec2 v_uv;
varying vec4 v_color;
void main() {
    gl_Position = vec4(a_position * u_scale + vec2(-1.0, 1.0), 0.0, 1.0);
    v_uv = a_uv;
    v_color = a_color / 255.0;
}
"#
            ),
            fragment: concat!(
                $version,
                r#"
#ifdef GL_ES
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#endif
uniform sampler2D u_image;
varying vec2 v_uv;
varying vec4 v_color;
void main() {
    gl_FragColor = texture2D(u_image, v_uv) * v_color;
}
"#
            ),
        }
    };
}

const GL_LEGACY: mq::ShaderSource<'static> = legacy_shader!("#version 120");
const GLES: mq::ShaderSource<'static> = legacy_shader!("#version 100");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_to_framebuffer_and_flips_y() {
        assert_eq!(scissor(None, 80, 60), Some([0, 0, 80, 60]));
        assert_eq!(
            scissor(Some(Rect::new(-5., 1.5, 10.3, 8.1)), 80, 60),
            Some([0, 50, 6, 9])
        );
        assert_eq!(
            scissor(Some(Rect::new(78., 59., 90., 30.)), 80, 60),
            Some([78, 0, 2, 1])
        );
        assert_eq!(scissor(Some(Rect::new(80., 0., 1., 2.)), 80, 60), None);
        assert_eq!(scissor(Some(Rect::ZERO), 80, 60), None);
    }

    #[test]
    fn invalid_inputs_fail_before_ffi() {
        for bad in [0., -1., f32::NAN, f32::INFINITY, f32::MAX] {
            assert!(viewport(Vec2::new(bad, 32.)).is_err());
        }
        assert_eq!(viewport(Vec2::new(128., 32.)).unwrap(), [128, 32]);
        assert!(
            validate_image(&Image {
                width: 3,
                height: 3,
                rgba: vec![0; 35]
            })
            .is_err()
        );
        assert!(validate_image(&Image::default()).is_err());
        assert!(validate_image(&builtin_image()).is_ok());
    }
}

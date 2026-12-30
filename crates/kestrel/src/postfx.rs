//! Optional, lazy screen-space pipeline. HDR-like highlights are extracted
//! from the resolved RGBA8 scene. The HUD is composited after color grading.
use miniquad as mq;
use mq::RenderingBackend;

/// Default values bypass the entire pipeline. All colors and thresholds
/// refer to display-referred inputs. Exposure is specified in stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostProcess {
    pub bloom: f32,
    pub threshold: f32,
    pub exposure: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    /// Separation in pixels near the screen edge.
    pub fringe: f32,
    /// Quantize the world to N-pixel blocks, keeping the overlay sharp.
    pub pixel_size: u32,
}
impl Default for PostProcess {
    fn default() -> Self {
        Self {
            bloom: 0.,
            threshold: 0.68,
            exposure: 0.,
            saturation: 1.,
            contrast: 1.,
            vignette: 0.,
            fringe: 0.,
            pixel_size: 1,
        }
    }
}
impl PostProcess {
    pub fn active(self) -> bool {
        self.bloom > 0.
            || self.exposure != 0.
            || self.saturation != 1.
            || self.contrast != 1.
            || self.vignette > 0.
            || self.fringe > 0.
            || self.pixel_size > 1
    }
    pub fn valid(self) -> bool {
        (0.0..=4.).contains(&self.bloom)
            && (0.0..=1.).contains(&self.threshold)
            && (-4.0..=4.).contains(&self.exposure)
            && (0.0..=3.).contains(&self.saturation)
            && (0.0..=3.).contains(&self.contrast)
            && (0.0..=1.).contains(&self.vignette)
            && (0.0..=8.).contains(&self.fringe)
            && (1..=64).contains(&self.pixel_size)
    }
}

struct Target {
    pass: mq::RenderPass,
    color: mq::TextureId,
}
impl Target {
    fn new(gpu: &mut dyn RenderingBackend, w: u32, h: u32, depth: bool) -> Self {
        let params = mq::TextureParams {
            width: w,
            height: h,
            format: mq::TextureFormat::RGBA8,
            min_filter: mq::FilterMode::Linear,
            mag_filter: mq::FilterMode::Linear,
            wrap: mq::TextureWrap::Clamp,
            ..Default::default()
        };
        let color = gpu.new_render_texture(params);
        let depth = depth.then(|| {
            gpu.new_render_texture(mq::TextureParams {
                format: mq::TextureFormat::Depth,
                min_filter: mq::FilterMode::Nearest,
                mag_filter: mq::FilterMode::Nearest,
                ..params
            })
        });
        Self {
            pass: gpu.new_render_pass(color, depth),
            color,
        }
    }
}
struct Targets {
    dimensions: [u32; 2],
    scene: Target,
    glow: Option<[Target; 2]>,
}
impl Targets {
    fn new(gpu: &mut dyn RenderingBackend, dimensions: [u32; 2], bloom: bool) -> Self {
        let [w, h] = dimensions;
        let scene = Target::new(gpu, w, h, true);
        let glow = bloom.then(|| {
            std::array::from_fn(|_| Target::new(gpu, w.div_ceil(4), h.div_ceil(4), false))
        });
        Self {
            dimensions,
            scene,
            glow,
        }
    }
    fn release(self, gpu: &mut dyn RenderingBackend) {
        gpu.delete_render_pass(self.scene.pass);
        if let Some(passes) = self.glow {
            for p in passes {
                gpu.delete_render_pass(p.pass);
            }
        }
    }
}

struct Filter {
    shader: mq::ShaderId,
    pipeline: mq::Pipeline,
}
impl Filter {
    fn new(
        gpu: &mut dyn RenderingBackend,
        body: &str,
        images: &[&str],
        params: &[&str],
    ) -> Result<Self, mq::ShaderError> {
        let info = gpu.info();
        let version =
            if cfg!(target_arch = "wasm32") || info.gl_version_string.contains("OpenGL ES") {
                "#version 100\n"
            } else if info.glsl_support.v330 || info.glsl_support.v150 {
                "#version 150\n"
            } else {
                "#version 120\n"
            };
        let vertex = format!("{version}{}", include_str!("postfx/quad.vert"));
        let fragment = format!("{version}{}\n{body}", include_str!("postfx/common.glsl"));
        let shader = gpu.new_shader(
            mq::ShaderSource::Glsl {
                vertex: &vertex,
                fragment: &fragment,
            },
            mq::ShaderMeta {
                images: images.iter().map(|s| (*s).into()).collect(),
                uniforms: mq::UniformBlockLayout {
                    uniforms: params
                        .iter()
                        .map(|s| mq::UniformDesc::new(s, mq::UniformType::Float4))
                        .collect(),
                },
            },
        )?;
        let pipeline = gpu.new_pipeline(
            &[mq::BufferLayout::default()],
            &[mq::VertexAttribute::new("a_pos", mq::VertexFormat::Float2)],
            shader,
            mq::PipelineParams::default(),
        );
        Ok(Self { shader, pipeline })
    }
    fn release(self, gpu: &mut dyn RenderingBackend) {
        gpu.delete_pipeline(self.pipeline);
        gpu.delete_shader(self.shader);
    }
}

pub(crate) struct Processor {
    vertices: mq::BufferId,
    indices: mq::BufferId,
    blur: Filter,
    compose: Filter,
    targets: Option<Targets>,
}
impl Processor {
    pub fn new(gpu: &mut dyn RenderingBackend) -> Result<Self, mq::ShaderError> {
        let blur = Filter::new(
            gpu,
            include_str!("postfx/blur.frag"),
            &["u_scene"],
            &["u_axis"],
        )?;
        let compose = match Filter::new(
            gpu,
            include_str!("postfx/compose.frag"),
            &["u_scene", "u_glow"],
            &["u_size", "u_grade", "u_lens"],
        ) {
            Ok(f) => f,
            Err(e) => {
                blur.release(gpu);
                return Err(e);
            }
        };
        // One oversized triangle covers the viewport without a diagonal seam.
        let vertices = gpu.new_buffer(
            mq::BufferType::VertexBuffer,
            mq::BufferUsage::Immutable,
            mq::BufferSource::slice(&[[-1f32, -1.], [3., -1.], [-1., 3.]]),
        );
        let indices = gpu.new_buffer(
            mq::BufferType::IndexBuffer,
            mq::BufferUsage::Immutable,
            mq::BufferSource::slice(&[0u16, 1, 2]),
        );
        Ok(Self {
            vertices,
            indices,
            blur,
            compose,
            targets: None,
        })
    }
    pub fn prepare(
        &mut self,
        gpu: &mut dyn RenderingBackend,
        dimensions: [u32; 2],
        bloom: bool,
    ) -> mq::RenderPass {
        if self
            .targets
            .as_ref()
            .is_some_and(|t| t.dimensions != dimensions || t.glow.is_some() != bloom)
        {
            self.clear_targets(gpu);
        }
        self.targets
            .get_or_insert_with(|| Targets::new(gpu, dimensions, bloom))
            .scene
            .pass
    }
    pub fn clear_targets(&mut self, gpu: &mut dyn RenderingBackend) {
        if let Some(old) = self.targets.take() {
            old.release(gpu);
        }
    }
    fn draw<const N: usize>(
        &self,
        gpu: &mut dyn RenderingBackend,
        filter: &Filter,
        images: &[mq::TextureId],
        uniforms: [[f32; 4]; N],
    ) {
        gpu.apply_pipeline(&filter.pipeline);
        gpu.apply_bindings_from_slice(&[self.vertices], self.indices, images);
        gpu.apply_uniforms(mq::UniformsSource::table(&uniforms));
        gpu.draw(0, 3, 1);
    }
    /// Draw the scene to the window and leave its pass open for overlays.
    pub fn finish(&self, gpu: &mut dyn RenderingBackend, fx: PostProcess) -> usize {
        let t = self
            .targets
            .as_ref()
            .expect("prepared post-process targets");
        let [width, height] = t.dimensions;
        let w = width as f32;
        let h = height as f32;
        let mut glow = t.scene.color;
        let mut draws = 1;
        if let Some([a, b]) = &t.glow {
            let x = 1. / width.div_ceil(4) as f32;
            let y = 1. / height.div_ceil(4) as f32;
            for (target, params) in [
                (a, [1. / w, 1. / h, fx.threshold, 1.]),
                (b, [x, 0., 0., 0.]),
                (a, [0., y, 0., 0.]),
            ] {
                gpu.begin_pass(Some(target.pass), mq::PassAction::Nothing);
                self.draw(gpu, &self.blur, &[glow], [params]);
                gpu.end_render_pass();
                glow = target.color;
                draws += 1;
            }
        }
        gpu.begin_default_pass(mq::PassAction::clear_color(0., 0., 0., 1.));
        self.draw(
            gpu,
            &self.compose,
            &[t.scene.color, glow],
            [
                [w, h, 1. / w, 1. / h],
                [fx.bloom, fx.exposure.exp2(), fx.saturation, fx.contrast],
                [fx.vignette, fx.fringe, fx.pixel_size as f32, 0.],
            ],
        );
        draws
    }
    pub fn destroy(mut self, gpu: &mut dyn RenderingBackend) {
        self.clear_targets(gpu);
        self.blur.release(gpu);
        self.compose.release(gpu);
        gpu.delete_buffer(self.indices);
        gpu.delete_buffer(self.vertices);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_have_no_pass_and_only_effective_settings_activate_it() {
        let mut p = PostProcess::default();
        assert!(p.valid() && !p.active());
        p.threshold = 0.8;
        assert!(!p.active());
        p.bloom = 0.5;
        assert!(p.active());
        p.saturation = f32::NAN;
        assert!(!p.valid());
    }
}

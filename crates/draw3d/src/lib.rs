#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod assets;
mod billboard;
mod camera;
mod gpu;
mod queue;
mod scene;

pub use assets::{MeshId, TextureId, TextureOptions};
pub use billboard::{Billboard, BillboardBlend};
pub use camera::{Camera3D, Frustum, Projection};
pub use kestrel_geometry::{Bvh, Hit, Ray};
pub use scene::{
    AlphaMode, DirectionalLight, Fog, Lighting, MAX_POINT_LIGHTS, Material, PointLight,
    ShadowSettings,
};

use assets::{Assets, GpuMesh};
use glam::{Mat4, Vec3};
use gpu::{LitUniforms, Program, ShadowMap};
use kestrel_geometry::{Aabb, GeometryError, Image, Mesh, Vertex};
use miniquad::{self as mq, RenderingBackend};
use queue::{Counts, Draw, Pass, Queue};
use std::fmt;

#[derive(Clone, Debug)]
pub enum RenderError {
    UnsupportedBackend,
    Shader(mq::ShaderError),
    Geometry(GeometryError),
    EmptyMesh,
    TextureTooLarge,
    TextureSizeMismatch,
    HandleExhausted,
    MissingMesh(MeshId),
    StaticMesh(MeshId),
    VertexCount { expected: usize, actual: usize },
    MissingTexture(TextureId),
    InvalidTransform,
    InvalidMaterial,
    InvalidLighting,
    InvalidShadows,
    InvalidCamera,
    InvalidBillboard,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedBackend => f.write_str("draw3d requires an OpenGL or WebGL backend"),
            Self::Shader(e) => write!(f, "draw3d shader failed: {e}"),
            Self::Geometry(e) => write!(f, "invalid draw3d asset: {e}"),
            Self::EmptyMesh => f.write_str("mesh contains no indexed triangles"),
            Self::TextureTooLarge => f.write_str("image exceeds miniquad texture size limits"),
            Self::TextureSizeMismatch => {
                f.write_str("texture update requires identical image dimensions")
            }
            Self::HandleExhausted => f.write_str("draw3d resource handle space exhausted"),
            Self::MissingMesh(id) => write!(f, "mesh {id:?} is not resident in this renderer"),
            Self::StaticMesh(id) => write!(
                f,
                "mesh {id:?} requires upload_dynamic_mesh for vertex updates"
            ),
            Self::VertexCount { expected, actual } => {
                write!(f, "expected {expected} vertices, received {actual}")
            }
            Self::MissingTexture(id) => {
                write!(f, "texture {id:?} is not resident in this renderer")
            }
            Self::InvalidTransform => {
                f.write_str("draw requires a finite, invertible affine model matrix")
            }
            Self::InvalidMaterial => {
                f.write_str("material must be finite with alpha cutoff in 0..=1")
            }
            Self::InvalidLighting => {
                f.write_str("invalid lighting, fog, light range or sun direction")
            }
            Self::InvalidShadows => f.write_str("invalid shadow volume, bias or map resolution"),
            Self::InvalidCamera => f.write_str("invalid camera pose or projection"),
            Self::InvalidBillboard => {
                f.write_str("invalid billboard size, pose, UV, color or softness")
            }
        }
    }
}

impl std::error::Error for RenderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Geometry(e) => Some(e),
            Self::Shader(e) => Some(e),
            _ => None,
        }
    }
}

impl From<GeometryError> for RenderError {
    fn from(e: GeometryError) -> Self {
        Self::Geometry(e)
    }
}

/// Per-frame counts. Draw calls count GPU submissions including mesh splits.
/// Triangle counts include all instances, before hardware clipping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    pub submitted: usize,
    pub visible: usize,
    pub culled: usize,
    pub draw_calls: usize,
    pub instanced_draw_calls: usize,
    pub triangles: u64,
    pub shadow_casters: usize,
    pub shadow_draw_calls: usize,
    pub shadow_triangles: u64,
    pub meshes: usize,
    pub textures: usize,
}

#[derive(Clone, Copy)]
struct PreparedShadow {
    settings: ShadowSettings,
    direction: Vec3,
    matrix: Mat4,
    counts: Counts,
}

/// Reusable renderer bound to the backend used at creation. Release resources
/// explicitly with [Self::destroy] before dropping the backend.
pub struct Renderer3D {
    assets: Assets,
    sprites: billboard::Batch,
    queue: Queue,
    lit: Program,
    shadow_program: Option<Program>,
    shadow_map: Option<ShadowMap>,
    prepared: Option<PreparedShadow>,
    stats: RenderStats,
}

impl Renderer3D {
    pub fn new(ctx: &mut dyn RenderingBackend) -> Result<Self, RenderError> {
        let instanced = ctx.info().features.instancing;
        let lit = Program::new(ctx, false, instanced)?;
        Ok(Self {
            assets: Assets::new(ctx),
            sprites: billboard::Batch::default(),
            queue: Queue::new(ctx, instanced),
            lit,
            shadow_program: None,
            shadow_map: None,
            prepared: None,
            stats: RenderStats::default(),
        })
    }

    pub fn supports_instancing(&self) -> bool {
        self.queue.instanced()
    }

    /// Upload once and share the returned handle across instances and frames.
    pub fn upload_mesh(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        mesh: &Mesh,
    ) -> Result<MeshId, RenderError> {
        self.assets.upload_mesh(ctx, mesh, false)
    }

    /// Upload fixed topology with a streaming vertex buffer. The index buffer
    /// and per-part remaps are created once, including on 16-bit WebGL.
    pub fn upload_dynamic_mesh(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        mesh: &Mesh,
    ) -> Result<MeshId, RenderError> {
        self.assets.upload_mesh(ctx, mesh, true)
    }

    /// Stream one complete vertex set in original mesh order. Updates culling
    /// bounds, invalidates prepared shadows and reuses the existing GPU buffers.
    /// A count mismatch or non-finite vertex leaves the previous frame intact.
    pub fn update_vertices(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        id: MeshId,
        vertices: &[Vertex],
    ) -> Result<Aabb, RenderError> {
        let bounds = self.assets.update_vertices(ctx, id, vertices)?;
        self.prepared = None;
        Ok(bounds)
    }

    /// Replace topology and vertices, preserving the handle. Validation errors
    /// leave the original mesh and pending draws intact.
    pub fn replace_mesh(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        id: MeshId,
        mesh: &Mesh,
    ) -> Result<(), RenderError> {
        let slot = self
            .assets
            .meshes
            .get_mut(&id)
            .ok_or(RenderError::MissingMesh(id))?;
        let next = GpuMesh::upload(ctx, mesh, slot.stream_count.is_some())?;
        let old = std::mem::replace(slot, next);
        old.destroy(ctx);
        self.prepared = None;
        Ok(())
    }

    pub fn remove_mesh(&mut self, ctx: &mut dyn RenderingBackend, id: MeshId) -> bool {
        if let Some(mesh) = self.assets.meshes.remove(&id) {
            mesh.destroy(ctx);
            self.prepared = None;
            return true;
        }
        false
    }

    pub fn upload_texture(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        image: &Image,
    ) -> Result<TextureId, RenderError> {
        self.upload_texture_with(ctx, image, TextureOptions::default())
    }

    pub fn upload_texture_with(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        image: &Image,
        options: TextureOptions,
    ) -> Result<TextureId, RenderError> {
        self.assets.upload_texture(ctx, image, options)
    }

    /// Update an existing texture in-place, regenerating any mip chain.
    pub fn update_texture(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        id: TextureId,
        image: &Image,
    ) -> Result<(), RenderError> {
        image.validate()?;
        let texture = *self
            .assets
            .textures
            .get(&id)
            .ok_or(RenderError::MissingTexture(id))?;
        let params = ctx.texture_params(texture);
        if (image.width, image.height) != (params.width, params.height) {
            return Err(RenderError::TextureSizeMismatch);
        }
        ctx.texture_update(texture, &image.rgba);
        if params.allocate_mipmaps {
            ctx.texture_generate_mipmaps(texture);
        }
        self.prepared = None;
        Ok(())
    }

    pub fn remove_texture(&mut self, ctx: &mut dyn RenderingBackend, id: TextureId) -> bool {
        if let Some(texture) = self.assets.textures.remove(&id) {
            ctx.delete_texture(texture);
            self.prepared = None;
            return true;
        }
        false
    }

    /// Enqueue one instance. Finish all submissions before rendering shadows.
    pub fn draw(&mut self, mesh: MeshId, model: Mat4, material: Material) {
        self.queue.draws.push(Draw {
            mesh,
            model,
            material,
        });
        self.prepared = None;
    }

    pub fn draw_instances(&mut self, mesh: MeshId, models: &[Mat4], material: Material) {
        self.queue.draws.reserve(models.len());
        for &model in models {
            self.draw(mesh, model, material);
        }
    }

    /// Queue a camera-facing, depth-tested sprite. Sprites render after meshes
    /// in back-to-front order. Their GPU resources are allocated on first use.
    pub fn billboard(&mut self, sprite: Billboard) {
        self.sprites.draws.push(sprite);
    }

    pub fn clear(&mut self) {
        self.sprites.draws.clear();
        self.queue.draws.clear();
        self.prepared = None;
    }

    /// Optional offscreen pass. Call outside the host's default render pass.
    /// Only casters within the light volume are drawn, including off-camera ones.
    pub fn render_shadows(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        lights: &Lighting,
    ) -> Result<(), RenderError> {
        self.prepared = None;
        let Some(settings) = lights.shadows else {
            return Ok(());
        };
        lights.validate()?;
        let direction = lights.sun.direction;
        let matrix = settings
            .view_projection(direction)
            .ok_or(RenderError::InvalidShadows)?;
        let frustum = Frustum::from_view_projection(matrix).ok_or(RenderError::InvalidShadows)?;
        self.queue.prepare(&self.assets, &frustum, None)?;
        let program = match &mut self.shadow_program {
            Some(program) => program,
            slot @ None => slot.insert(Program::new(ctx, true, self.queue.instanced())?),
        };
        if let Some(old) = self
            .shadow_map
            .take_if(|map| map.resolution != settings.resolution)
        {
            old.destroy(ctx);
        }
        let map = self
            .shadow_map
            .get_or_insert_with(|| ShadowMap::new(ctx, settings.resolution));
        ctx.begin_pass(Some(map.pass), mq::PassAction::clear_color(1., 1., 1., 1.));
        let counts = self
            .queue
            .execute(ctx, &self.assets, program, Pass::Shadow(matrix));
        ctx.end_render_pass();
        self.prepared = Some(PreparedShadow {
            settings,
            direction,
            matrix,
            counts,
        });
        Ok(())
    }

    /// Draw inside the host's current pass, which must have depth cleared to one.
    /// Consumes queued draws, including on validation failure. A missing or stale
    /// shadow pass disables shadows for this frame.
    pub fn render(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        camera: &Camera3D,
        lights: &Lighting,
    ) -> Result<RenderStats, RenderError> {
        let result = self.render_queued(ctx, camera, lights);
        self.clear();
        result
    }

    fn render_queued(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        camera: &Camera3D,
        lights: &Lighting,
    ) -> Result<RenderStats, RenderError> {
        lights.validate()?;
        let frustum = camera.frustum().ok_or(RenderError::InvalidCamera)?;
        self.sprites.prepare(ctx, &self.assets, camera, &frustum)?;
        self.queue
            .prepare(&self.assets, &frustum, Some(-camera.view().row(2)))?;
        let prepared = self
            .prepared
            .filter(|s| Some(s.settings) == lights.shadows && s.direction == lights.sun.direction);
        let shadow_counts = self.prepared.map_or(Counts::default(), |s| s.counts);
        let mut uniforms =
            LitUniforms::new(camera, lights, prepared.map(|s| (s.matrix, s.settings)));
        let map = prepared.and(self.shadow_map.as_ref());
        let counts = self.queue.execute(
            ctx,
            &self.assets,
            &self.lit,
            Pass::Color(&mut uniforms, map),
        );
        let billboards = self.sprites.execute(ctx, &self.assets, camera);
        let submitted = self.queue.draws.len() + self.sprites.draws.len();
        let visible = counts.visible + billboards.visible;
        self.stats = RenderStats {
            submitted,
            visible,
            culled: submitted - visible,
            draw_calls: counts.calls + billboards.calls,
            instanced_draw_calls: counts.instanced,
            triangles: counts.triangles + billboards.triangles,
            shadow_casters: shadow_counts.visible,
            shadow_draw_calls: shadow_counts.calls,
            shadow_triangles: shadow_counts.triangles,
            meshes: self.assets.meshes.len(),
            textures: self.assets.textures.len(),
        };
        Ok(self.stats)
    }

    /// Statistics for the last successful call to [Self::render].
    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        self.sprites.destroy(ctx);
        self.assets.destroy(ctx);
        self.queue.destroy(ctx);
        self.lit.destroy(ctx);
        if let Some(program) = self.shadow_program {
            program.destroy(ctx);
        }
        if let Some(map) = self.shadow_map {
            map.destroy(ctx);
        }
    }
}

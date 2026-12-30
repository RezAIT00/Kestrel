use crate::RenderError;
use kestrel_geometry::{Aabb, GeometryError, Image, Mesh, Vertex};
use miniquad::{self as mq, BufferSource, BufferType, BufferUsage, RenderingBackend};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

// Process-unique handles prevent cross-renderer and delete/reupload aliasing.
fn next_id() -> Result<NonZeroUsize, RenderError> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or(RenderError::HandleExhausted)
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct MeshId(NonZeroUsize);

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextureId(NonZeroUsize);

/// WebGL 1 requires clamping and no mipmaps on non-power-of-two images.
/// Those two options are automatically disabled for such images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureOptions {
    pub repeat: bool,
    pub mipmaps: bool,
    pub nearest: bool,
}

impl Default for TextureOptions {
    fn default() -> Self {
        Self {
            repeat: true,
            mipmaps: true,
            nearest: false,
        }
    }
}

impl TextureOptions {
    fn params(self, width: u32, height: u32) -> mq::TextureParams {
        let pot = width.is_power_of_two() && height.is_power_of_two();
        let filter = if self.nearest {
            mq::FilterMode::Nearest
        } else {
            mq::FilterMode::Linear
        };
        let mipmaps = self.mipmaps && pot;
        mq::TextureParams {
            width,
            height,
            wrap: if self.repeat && pot {
                mq::TextureWrap::Repeat
            } else {
                mq::TextureWrap::Clamp
            },
            min_filter: filter,
            mag_filter: filter,
            allocate_mipmaps: mipmaps,
            mipmap_filter: if !mipmaps {
                mq::MipmapFilterMode::None
            } else if self.nearest {
                mq::MipmapFilterMode::Nearest
            } else {
                mq::MipmapFilterMode::Linear
            },
            ..Default::default()
        }
    }
}

pub(crate) struct Assets {
    pub meshes: HashMap<MeshId, GpuMesh>,
    // One reusable WebGL-sized staging buffer, shared by dynamic meshes.
    staging: Vec<PackedVertex>,
    pub textures: HashMap<TextureId, mq::TextureId>,
    pub white: mq::TextureId,
}

impl Assets {
    pub fn new(ctx: &mut dyn RenderingBackend) -> Self {
        Self {
            meshes: HashMap::new(),
            staging: Vec::new(),
            textures: HashMap::new(),
            white: ctx.new_texture_from_rgba8(1, 1, &[255; 4]),
        }
    }

    pub fn upload_mesh(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        mesh: &Mesh,
        dynamic: bool,
    ) -> Result<MeshId, RenderError> {
        let id = MeshId(next_id()?);
        self.meshes.insert(id, GpuMesh::upload(ctx, mesh, dynamic)?);
        Ok(id)
    }

    pub fn update_vertices(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        id: MeshId,
        vertices: &[Vertex],
    ) -> Result<Aabb, RenderError> {
        let mesh = self
            .meshes
            .get_mut(&id)
            .ok_or(RenderError::MissingMesh(id))?;
        let count = mesh.stream_count.ok_or(RenderError::StaticMesh(id))?;
        let bounds = checked_bounds(vertices, count)?;
        for part in &mesh.parts {
            stage(&mut self.staging, vertices, &part.sources);
            ctx.buffer_update(part.vertices, BufferSource::slice(&self.staging));
        }
        mesh.bounds = bounds;
        Ok(bounds)
    }

    pub fn upload_texture(
        &mut self,
        ctx: &mut dyn RenderingBackend,
        image: &Image,
        options: TextureOptions,
    ) -> Result<TextureId, RenderError> {
        image.validate()?;
        if image.width > i32::MAX as u32
            || image.height > i32::MAX as u32
            || image.rgba.len() > u32::MAX as usize
        {
            return Err(RenderError::TextureTooLarge);
        }
        let id = TextureId(next_id()?);
        let params = options.params(image.width, image.height);
        let texture = ctx.new_texture_from_data_and_format(&image.rgba, params);
        if params.allocate_mipmaps {
            ctx.texture_generate_mipmaps(texture);
        }
        self.textures.insert(id, texture);
        Ok(id)
    }

    pub fn resolve(&self, id: Option<TextureId>) -> mq::TextureId {
        id.map_or(self.white, |id| self.textures[&id])
    }

    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        for mesh in self.meshes.into_values() {
            mesh.destroy(ctx);
        }
        for texture in self.textures.into_values() {
            ctx.delete_texture(texture);
        }
        ctx.delete_texture(self.white);
    }
}

pub(crate) struct GpuMesh {
    pub bounds: Aabb,
    pub parts: Vec<Part>,
    pub stream_count: Option<usize>,
}

pub(crate) struct Part {
    pub vertices: mq::BufferId,
    pub indices: mq::BufferId,
    pub count: i32,
    /// Empty for an unpartitioned mesh, otherwise local to source vertex IDs.
    sources: Box<[u32]>,
}

impl GpuMesh {
    pub fn upload(
        ctx: &mut dyn RenderingBackend,
        mesh: &Mesh,
        dynamic: bool,
    ) -> Result<Self, RenderError> {
        mesh.validate()?;
        if mesh.indices.is_empty() {
            return Err(RenderError::EmptyMesh);
        }
        let bounds = mesh.bounds().ok_or(RenderError::EmptyMesh)?;
        let mut parts = Vec::new();
        split_mesh(mesh, |vertices, indices, mapping| {
            parts.push(Part {
                vertices: ctx.new_buffer(
                    BufferType::VertexBuffer,
                    if dynamic {
                        BufferUsage::Stream
                    } else {
                        BufferUsage::Immutable
                    },
                    BufferSource::slice(vertices),
                ),
                indices: ctx.new_buffer(
                    BufferType::IndexBuffer,
                    BufferUsage::Immutable,
                    BufferSource::slice(indices),
                ),
                count: indices.len() as i32,
                sources: if dynamic {
                    mapping.iter().map(|&i| i as u32).collect()
                } else {
                    Box::default()
                },
            });
        });
        Ok(Self {
            bounds,
            parts,
            stream_count: dynamic.then_some(mesh.vertices.len()),
        })
    }

    pub fn destroy(self, ctx: &mut dyn RenderingBackend) {
        for part in self.parts {
            ctx.delete_buffer(part.vertices);
            ctx.delete_buffer(part.indices);
        }
    }
}

// Arrays avoid relying on the Rust layout or SIMD padding of glam types.
type PackedVertex = [f32; 16];

fn pack(v: &Vertex) -> PackedVertex {
    let [x, y, z] = v.position.to_array();
    let [nx, ny, nz] = v.normal.to_array();
    let [u, v_coord] = v.uv.to_array();
    let [r, g, b, a] = v.color.to_array();
    let [tx, ty, tz, tw] = v.tangent.to_array();
    // Share the fourth components with UVs to free an attribute for tint.
    [x, y, z, u, nx, ny, nz, v_coord, r, g, b, a, tx, ty, tz, tw]
}

/// Validate the complete input before touching a GPU buffer, including all
/// channels and vertices absent from the index list. Compute bounds once.
fn checked_bounds(vertices: &[Vertex], expected: usize) -> Result<Aabb, RenderError> {
    if vertices.len() != expected {
        return Err(RenderError::VertexCount {
            expected,
            actual: vertices.len(),
        });
    }
    let first = vertices.first().ok_or(RenderError::EmptyMesh)?.position;
    let mut bounds = Aabb {
        min: first,
        max: first,
    };
    for (i, v) in vertices.iter().enumerate() {
        if !v.is_finite() {
            return Err(GeometryError::NonFiniteVertex(i).into());
        }
        bounds.min = bounds.min.min(v.position);
        bounds.max = bounds.max.max(v.position);
    }
    Ok(bounds)
}

fn stage(dst: &mut Vec<PackedVertex>, vertices: &[Vertex], sources: &[u32]) {
    dst.clear();
    if sources.is_empty() {
        dst.extend(vertices.iter().map(pack));
    } else {
        dst.extend(sources.iter().map(|&i| pack(&vertices[i as usize])));
    }
}

/// Feed bounded chunks directly to the backend. Keep 0xffff reserved for
/// primitive restart. Shared vertices are duplicated only across part boundaries.
fn split_mesh(mesh: &Mesh, mut emit: impl FnMut(&[PackedVertex], &[u16], &[usize])) {
    const LIMIT: usize = u16::MAX as usize;
    const MAX_INDICES: usize = 3 * 1024 * 1024;
    if mesh.vertices.len() <= LIMIT && mesh.indices.len() <= MAX_INDICES {
        let vertices: Vec<_> = mesh.vertices.iter().map(pack).collect();
        let indices: Vec<_> = mesh.indices.iter().map(|&i| i as u16).collect();
        emit(&vertices, &indices, &[]);
        return;
    }
    let mut remap = vec![u16::MAX; mesh.vertices.len()];
    let mut used = Vec::<usize>::with_capacity(LIMIT);
    let mut vertices = Vec::with_capacity(LIMIT);
    let mut indices = Vec::with_capacity(mesh.indices.len().min(MAX_INDICES));
    for tri in mesh.indices.chunks_exact(3) {
        if vertices.len() + 3 > LIMIT || indices.len() == MAX_INDICES {
            emit(&vertices, &indices, &used);
            for index in used.drain(..) {
                remap[index] = u16::MAX;
            }
            vertices.clear();
            indices.clear();
        }
        for &index in tri {
            let i = index as usize;
            if remap[i] == u16::MAX {
                remap[i] = vertices.len() as u16;
                vertices.push(pack(&mesh.vertices[i]));
                used.push(i);
            }
            indices.push(remap[i]);
        }
    }
    if !indices.is_empty() {
        emit(&vertices, &indices, &used);
    }
}

#[cfg(test)]
pub(crate) fn test_mesh_id() -> MeshId {
    MeshId(next_id().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn stream_validation_updates_bounds_and_rejects_bad_frames() {
        let mut m = Mesh::cube(1.);
        let n = m.vertices.len();
        m.vertices[0].position = Vec3::new(-124., 8., 24.);
        assert_eq!(checked_bounds(&m.vertices, n).unwrap(), m.bounds().unwrap());
        assert!(matches!(
            checked_bounds(&m.vertices, n + 1),
            Err(RenderError::VertexCount { .. })
        ));
        m.vertices[n - 1].uv.x = f32::NAN;
        assert!(
            matches!(checked_bounds(&m.vertices,n), Err(RenderError::Geometry(GeometryError::NonFiniteVertex(i))) if i==n-1)
        );
    }

    #[test]
    fn handles_are_never_recycled() {
        assert_ne!(test_mesh_id(), test_mesh_id());
    }

    #[test]
    fn webgl_sampler_rules() {
        let tiled = TextureOptions::default().params(1024, 64);
        assert_eq!(tiled.wrap, mq::TextureWrap::Repeat);
        assert!(tiled.allocate_mipmaps);
        assert_eq!(tiled.mipmap_filter, mq::MipmapFilterMode::Linear);
        let clamped = TextureOptions {
            nearest: true,
            ..TextureOptions::default()
        }
        .params(511, 1024);
        assert_eq!(clamped.wrap, mq::TextureWrap::Clamp);
        assert!(!clamped.allocate_mipmaps);
        assert_eq!(clamped.min_filter, mq::FilterMode::Nearest);
        assert_eq!(clamped.mipmap_filter, mq::MipmapFilterMode::None);
    }

    #[test]
    fn splitting_preserves_triangle_order_and_remaps_shared_vertices() {
        let mut vertices = Vec::with_capacity(65538);
        for i in 0..65538 {
            vertices.push(Vertex {
                position: Vec3::X * i as f32,
                ..Default::default()
            });
        }
        let mut indices: Vec<_> = (0..65535).collect();
        indices.extend([2, 65535, 65536, 2, 65536, 65537]);
        let mesh = Mesh::new(vertices, indices);
        let mut rebuilt = Vec::new();
        let mut sizes = Vec::new();
        let mut staging = Vec::new();
        let mut deformed = mesh.vertices.clone();
        for vertex in &mut deformed {
            vertex.position.y = vertex.position.x * 0.5;
        }
        split_mesh(&mesh, |v, i, sources| {
            let sources: Vec<u32> = sources.iter().map(|&i| i as u32).collect();
            stage(&mut staging, &deformed, &sources);
            assert_eq!(staging.len(), v.len());
            for (packed, streamed) in v.iter().zip(&staging) {
                assert_eq!(packed[0], streamed[0]);
                assert_eq!(packed[0] * 0.5, streamed[1]);
            }
            assert!(i.len().is_multiple_of(3));
            assert!(v.len() <= 65535);
            assert!(!i.contains(&u16::MAX));
            sizes.push(v.len());
            rebuilt.extend(i.iter().map(|&index| v[index as usize][0] as u32));
        });
        assert_eq!(sizes, [65535, 4]);
        assert_eq!(rebuilt, mesh.indices);
    }

    #[test]
    fn small_mesh_uses_one_part_and_preserves_vertex_channels() {
        let mesh = Mesh::cube(1.);
        let mut emitted = 0;
        split_mesh(&mesh, |vertices, indices, mapping| {
            assert!(mapping.is_empty());
            let mut staging = Vec::new();
            stage(&mut staging, &mesh.vertices, &[]);
            assert_eq!(staging, vertices);
            let ptr = staging.as_ptr();
            stage(&mut staging, &mesh.vertices, &[]);
            assert_eq!(ptr, staging.as_ptr());
            emitted += 1;
            assert_eq!(vertices.len(), mesh.vertices.len());
            let v = mesh.vertices[0];
            assert_eq!(&vertices[0][..3], v.position.as_ref());
            assert_eq!(&vertices[0][4..7], v.normal.as_ref());
            assert_eq!([vertices[0][3], vertices[0][7]], v.uv.to_array());
            assert_eq!(&vertices[0][8..12], v.color.as_ref());
            assert_eq!(&vertices[0][12..], v.tangent.as_ref());
            assert!(
                indices
                    .iter()
                    .map(|&i| u32::from(i))
                    .eq(mesh.indices.iter().copied())
            );
        });
        assert_eq!(emitted, 1);
    }
}

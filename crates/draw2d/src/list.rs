use crate::{BlendMode, DrawError, Rect, Sprite, TextureId, font::WHITE_UV};
use glam::{Affine2, Mat2, Vec2, Vec4};
use kestrel_geometry::Mesh;
use std::ops::Range;

// Keep 0xffff free for primitive restart on newer GL contexts, too.
pub(crate) const MAX_VERTICES: usize = u16::MAX as usize;
pub(crate) const MAX_INDICES: usize = MAX_VERTICES * 3;

/// Packed stream vertex, 20 bytes. Positions are already in screen space.
/// Colors are straight RGBA in byte order, UVs are normalized.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex2D {
    pub position: Vec2,
    pub uv: Vec2,
    pub color: [u8; 4],
}

const _: () = assert!(size_of::<Vertex2D>() == 20);

pub(crate) fn rgba(color: Vec4) -> [u8; 4] {
    (color.clamp(Vec4::ZERO, Vec4::ONE) * 255.)
        .round()
        .to_array()
        .map(|v| v as u8)
}

/// One GPU draw. The range addresses the full list's index slice.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub indices: Range<usize>,
    pub texture: TextureId,
    pub blend: BlendMode,
    pub clip: Option<Rect>,
}

/// Contiguous slices uploaded together. For each index in this chunk,
/// the corresponding vertex is at `chunk.vertices.start + index as usize`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub vertices: Range<usize>,
    pub indices: Range<usize>,
    pub batches: Range<usize>,
}

/// Recorded counts. A GPU submission may skip draws clipped outside the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawStats {
    pub vertices: usize,
    pub indices: usize,
    pub triangles: usize,
    pub draw_calls: usize,
    pub chunks: usize,
}

/// CPU-side triangle list in painter's order. Recording needs no graphics context.
/// Draw calls merge only when adjacent and compatible. Transforms are baked in.
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    vertices: Vec<Vertex2D>,
    indices: Vec<u16>,
    batches: Vec<Batch>,
    chunks: Vec<Chunk>,
    blend: BlendMode,
    pub(crate) transform: Affine2,
    transforms: Vec<Affine2>,
    clips: Vec<Rect>,
}

impl DrawList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops recorded commands and resets all state, retaining allocation capacity.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.chunks.clear();
        self.blend = BlendMode::Alpha;
        self.transform = Affine2::IDENTITY;
        self.transforms.clear();
        self.clips.clear();
    }

    pub fn vertices(&self) -> &[Vertex2D] {
        &self.vertices
    }
    pub fn indices(&self) -> &[u16] {
        &self.indices
    }
    pub fn batches(&self) -> &[Batch] {
        &self.batches
    }
    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    pub fn stats(&self) -> DrawStats {
        DrawStats {
            vertices: self.vertices.len(),
            indices: self.indices.len(),
            triangles: self.indices.len() / 3,
            draw_calls: self.batches.len(),
            chunks: self.chunks.len(),
        }
    }

    pub fn blend(&self) -> BlendMode {
        self.blend
    }
    pub fn set_blend(&mut self, blend: BlendMode) {
        self.blend = blend;
    }
    pub fn transform(&self) -> Affine2 {
        self.transform
    }
    pub fn set_transform(&mut self, transform: Affine2) {
        self.transform = transform;
    }

    /// Saves the parent transform and applies the supplied matrix in local space.
    pub fn push_transform(&mut self, local: Affine2) {
        self.transforms.push(self.transform);
        self.transform *= local;
    }

    /// Returns false on stack underflow without changing the current matrix.
    pub fn pop_transform(&mut self) -> bool {
        if let Some(t) = self.transforms.pop() {
            self.transform = t;
            true
        } else {
            false
        }
    }

    pub fn clip(&self) -> Option<Rect> {
        self.clips.last().copied()
    }

    /// Intersects a screen-space scissor with the current clip. An empty
    /// intersection suppresses all recording until a non-empty region is restored.
    pub fn push_clip(&mut self, rect: Rect) {
        self.clips
            .push(self.clip().map_or(rect, |parent| parent.intersection(rect)));
    }

    pub fn pop_clip(&mut self) -> bool {
        self.clips.pop().is_some()
    }

    pub fn sprite(&mut self, sprite: Sprite) {
        if sprite.dest.is_empty() || !sprite.tint.is_finite() || sprite.tint.w <= 0. {
            return;
        }
        let mut positions = sprite.dest.corners();
        if sprite.rotation != 0. {
            let pivot = sprite.dest.min() + sprite.dest.size() * sprite.pivot;
            let rotate = Mat2::from_angle(sprite.rotation);
            positions = positions.map(|p| pivot + rotate * (p - pivot));
        }
        self.quad(
            sprite.texture,
            positions,
            sprite.uv.corners(),
            [rgba(sprite.tint); 4],
        );
    }

    pub(crate) fn quad(
        &mut self,
        texture: TextureId,
        corners: [Vec2; 4],
        uv: [Vec2; 4],
        colors: [[u8; 4]; 4],
    ) {
        let transform = self.transform;
        self.emit(texture, 4, 6, |out| {
            for i in 0..4 {
                out.vertex(transform.transform_point2(corners[i]), uv[i], colors[i]);
            }
            out.quad(0, 1, 2, 3);
        });
    }

    /// Draws the XY projection of an indexed Kestrel mesh. Pass None to
    /// use plain vertex colors. Oversized meshes are streamed as triangle soup.
    pub fn mesh(&mut self, mesh: &Mesh, texture: Option<TextureId>) -> Result<(), DrawError> {
        let transform = self.transform;
        let position =
            |v: &kestrel_geometry::Vertex| transform.transform_point2(v.position.truncate());
        if mesh.validate().is_err() || mesh.vertices.iter().any(|v| !position(v).is_finite()) {
            return Err(DrawError::InvalidMesh);
        }
        if mesh.indices.is_empty() {
            return Ok(());
        }
        let id = texture.unwrap_or(TextureId::BUILTIN);
        let push = |out: &mut Writer<'_>, v: &kestrel_geometry::Vertex| {
            out.vertex(
                position(v),
                if texture.is_some() { v.uv } else { WHITE_UV },
                rgba(v.color),
            );
        };
        if mesh.vertices.len() <= MAX_VERTICES && mesh.indices.len() <= MAX_INDICES {
            self.emit(id, mesh.vertices.len(), mesh.indices.len(), |out| {
                for v in &mesh.vertices {
                    push(out, v);
                }
                for tri in mesh.indices.chunks_exact(3) {
                    out.tri(tri[0] as usize, tri[1] as usize, tri[2] as usize);
                }
            });
        } else {
            for block in mesh.indices.chunks(MAX_VERTICES / 3 * 3) {
                self.emit(id, block.len(), block.len(), |out| {
                    for &index in block {
                        push(out, &mesh.vertices[index as usize]);
                    }
                    for i in (0..block.len()).step_by(3) {
                        out.tri(i, i + 1, i + 2);
                    }
                });
            }
        }
        Ok(())
    }

    /// Append exactly nv vertices and ni indices. Commit batch metadata only
    /// after the whole primitive is finite, so bad input cannot corrupt a frame.
    pub(crate) fn emit(
        &mut self,
        texture: TextureId,
        nv: usize,
        ni: usize,
        write: impl FnOnce(&mut Writer<'_>),
    ) {
        debug_assert!(nv > 0 && nv <= MAX_VERTICES && ni > 0 && ni <= MAX_INDICES);
        let clip = self.clip();
        if clip.is_some_and(Rect::is_empty) {
            return;
        }
        let split = self.chunks.last().is_none_or(|c| {
            c.vertices.len() + nv > MAX_VERTICES || c.indices.len() + ni > MAX_INDICES
        });
        let start_v = self.vertices.len();
        let start_i = self.indices.len();
        let base = if split {
            0
        } else {
            self.chunks.last().unwrap().vertices.len() as u16
        };
        self.vertices.reserve(nv);
        self.indices.reserve(ni);
        let mut writer = Writer {
            vertices: &mut self.vertices,
            indices: &mut self.indices,
            base,
            valid: true,
        };
        write(&mut writer);
        if !writer.valid {
            self.vertices.truncate(start_v);
            self.indices.truncate(start_i);
            return;
        }
        debug_assert_eq!(self.vertices.len() - start_v, nv);
        debug_assert_eq!(self.indices.len() - start_i, ni);
        if split {
            self.chunks.push(Chunk {
                vertices: start_v..start_v,
                indices: start_i..start_i,
                batches: self.batches.len()..self.batches.len(),
            });
        }
        let chunk = self.chunks.last_mut().unwrap();
        chunk.vertices.end += nv;
        chunk.indices.end += ni;
        if !split
            && let Some(last) = self.batches.last_mut()
            && last.texture == texture
            && last.blend == self.blend
            && last.clip == clip
        {
            last.indices.end += ni;
        } else {
            self.batches.push(Batch {
                texture,
                blend: self.blend,
                clip,
                indices: start_i..start_i + ni,
            });
            chunk.batches.end += 1;
        }
    }
}

pub(crate) struct Writer<'a> {
    vertices: &'a mut Vec<Vertex2D>,
    indices: &'a mut Vec<u16>,
    base: u16,
    valid: bool,
}

impl Writer<'_> {
    #[inline]
    pub fn vertex(&mut self, position: Vec2, uv: Vec2, color: [u8; 4]) {
        self.valid &= position.is_finite() && uv.is_finite();
        self.vertices.push(Vertex2D {
            position,
            uv,
            color,
        });
    }

    #[inline]
    pub fn solid(&mut self, position: Vec2, color: [u8; 4]) {
        self.vertex(position, WHITE_UV, color);
    }

    #[inline]
    pub fn tri(&mut self, a: usize, b: usize, c: usize) {
        self.indices.extend_from_slice(&[
            self.base + a as u16,
            self.base + b as u16,
            self.base + c as u16,
        ]);
    }

    #[inline]
    pub fn quad(&mut self, a: usize, b: usize, c: usize, d: usize) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
}

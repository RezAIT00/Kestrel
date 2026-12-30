use crate::{BiomePalette, Chunk, HeightField, MAX_COORD, MAX_VERTICES, TerrainError, buffer};
use glam::{UVec2, Vec2, Vec3};
use kestrel_geometry::{Mesh, Vertex};

/// Mesh simplification, material, and skirt settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshOptions {
    /// Interior stride is 2^lod cells. All four edges retain every sample.
    pub lod: u8,
    /// Vertical extrusion in metres, zero disables skirts.
    pub skirt_depth: f32,
    /// Texture repetitions per metre. UVs share a common world origin.
    pub uv_scale: f32,
    pub palette: BiomePalette,
}

impl Default for MeshOptions {
    fn default() -> Self {
        Self {
            lod: 0,
            skirt_depth: 0.0,
            uv_scale: 0.125,
            palette: BiomePalette::default(),
        }
    }
}

impl HeightField {
    pub fn mesh(&self, options: MeshOptions) -> Result<Mesh, TerrainError> {
        self.chunk_mesh(self.full_chunk(), options)
    }

    /// Simplify a cell rectangle. Boundary triangles are subdivided so chunks
    /// of any LOD can abut without holes or T-junctions.
    pub fn chunk_mesh(&self, chunk: Chunk, options: MeshOptions) -> Result<Mesh, TerrainError> {
        let end = chunk.end(self)?;
        options.palette.validate()?;
        if !(0.0..=MAX_COORD).contains(&options.skirt_depth)
            || !(0.0..=MAX_COORD).contains(&options.uv_scale)
            || options.uv_scale == 0.0
            || options.lod > 23
        {
            return Err(TerrainError::InvalidMeshOptions);
        }
        let stride = 1u32 << options.lod;
        let cells = chunk.cells;
        let nx = cells.x.div_ceil(stride);
        let nz = cells.y.div_ceil(stride);
        let extra = 2 * (cells.x - nx + cells.y - nz);
        let skirt = options.skirt_depth > 0.0;
        let perimeter = 2 * (cells.x + cells.y);
        let vertices = (nx + 1) * (nz + 1) + extra + if skirt { 2 * (perimeter + 4) } else { 0 };
        if vertices as usize > MAX_VERTICES {
            return Err(TerrainError::TooLarge);
        }
        let indices = 6 * nx * nz + 3 * extra + if skirt { 6 * perimeter } else { 0 };
        let mut build = Builder {
            field: self,
            options,
            mesh: Mesh::new(buffer(vertices as usize)?, buffer(indices as usize)?),
        };
        let coord = |x, z| chunk.start + (UVec2::new(x, z) * stride).min(cells);
        for z in 0..=nz {
            for x in 0..=nx {
                build.push(coord(x, z));
            }
        }
        for z in 0..nz {
            for x in 0..nx {
                let a = z * (nx + 1) + x;
                let b = a + nx + 1;
                let c = a + 1;
                let d = b + 1;
                let tl = coord(x, z);
                let br = coord(x + 1, z + 1);
                let span = br - tl;
                build.corner(
                    [a, b, c],
                    tl,
                    br,
                    [
                        if x == 0 { span.y } else { 1 },
                        if z == 0 { span.x } else { 1 },
                    ],
                );
                build.corner(
                    [d, c, b],
                    br,
                    tl,
                    [
                        if x + 1 == nx { span.y } else { 1 },
                        if z + 1 == nz { span.x } else { 1 },
                    ],
                );
            }
        }
        if skirt {
            let a = chunk.start;
            let b = UVec2::new(a.x, end.y);
            let c = UVec2::new(end.x, a.y);
            build.skirt(a, b)?;
            build.skirt(b, end)?;
            build.skirt(end, c)?;
            build.skirt(c, a)?;
        }
        debug_assert_eq!(build.mesh.vertices.len(), vertices as usize);
        debug_assert_eq!(build.mesh.indices.len(), indices as usize);
        Ok(build.mesh)
    }
}

struct Builder<'a> {
    field: &'a HeightField,
    options: MeshOptions,
    mesh: Mesh,
}

impl Builder<'_> {
    fn vertex(&self, point: UVec2) -> Vertex {
        let xz = self.field.xz(point);
        let position = Vec3::new(xz.x, self.field.raw(point), xz.y);
        let normal = self.field.normal(point);
        let mut v = Vertex::new(position, normal, xz * self.options.uv_scale);
        v.tangent = Vec3::new(normal.y, -normal.x, 0.0).normalize().extend(-1.0);
        v.color = self.options.palette.color(position, normal);
        v
    }

    fn push(&mut self, point: UVec2) -> u32 {
        let id = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(self.vertex(point));
        id
    }

    // Triangulate between the two legs of a right triangle. Only perimeter
    // legs may have intermediate samples. Advancing the nearer fractional
    // distance first avoids fanning both legs around one far endpoint.
    fn corner(&mut self, [a, b, c]: [u32; 3], start: UVec2, end: UVec2, [nz, nx]: [u32; 2]) {
        if nz == 1 && nx == 1 {
            self.mesh.indices.extend([a, b, c]);
            return;
        }
        let along = |axis: usize, i| {
            let mut p = start;
            if end[axis] > start[axis] {
                p[axis] += i;
            } else {
                p[axis] -= i;
            }
            p
        };
        let (mut z, mut x) = (1u32, 1u32);
        let mut left = if nz == 1 { b } else { self.push(along(1, z)) };
        let mut right = if nx == 1 { c } else { self.push(along(0, x)) };
        self.mesh.indices.extend([a, left, right]);
        while z < nz || x < nx {
            if x == nx || (z < nz && (z + 1) as u64 * nx as u64 <= (x + 1) as u64 * nz as u64) {
                z += 1;
                let next = if z == nz { b } else { self.push(along(1, z)) };
                self.mesh.indices.extend([left, next, right]);
                left = next;
            } else {
                x += 1;
                let next = if x == nx { c } else { self.push(along(0, x)) };
                self.mesh.indices.extend([left, next, right]);
                right = next;
            }
        }
    }

    fn skirt(&mut self, start: UVec2, end: UVec2) -> Result<(), TerrainError> {
        let delta = end.as_ivec2() - start.as_ivec2();
        let step = delta.signum();
        let tangent = Vec3::new(step.x as f32, 0.0, step.y as f32);
        for i in 0..=delta.abs().max_element() {
            let p = (start.as_ivec2() + i * step).as_uvec2();
            let mut top = self.vertex(p);
            top.normal = Vec3::NEG_Y.cross(tangent);
            top.tangent = tangent.extend(-1.0);
            top.uv = Vec2::new(top.position.dot(tangent), 0.0) * self.options.uv_scale;
            let mut bottom = top;
            bottom.position.y -= self.options.skirt_depth;
            if bottom.position.y == top.position.y {
                return Err(TerrainError::InvalidMeshOptions);
            }
            bottom.uv.y = self.options.skirt_depth * self.options.uv_scale;
            let id = self.mesh.vertices.len() as u32;
            self.mesh.vertices.extend([top, bottom]);
            if i > 0 {
                self.mesh
                    .indices
                    .extend([id - 2, id - 1, id, id, id - 1, id + 1]);
            }
        }
        Ok(())
    }
}

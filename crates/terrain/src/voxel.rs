use crate::{
    Axis, MAX_VERTICES, TerrainError, buffer, count,
    ray::{Ray, Walk},
    valid_color,
};
use glam::{IVec3, UVec3, Vec2, Vec3, Vec4};
use kestrel_geometry::{Mesh, Vertex};

/// Dense volume of cubic cells. Material zero denotes air.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxelGrid {
    size: UVec3,
    axes: [Axis; 3],
    data: Vec<u8>,
}

/// A visited cell, including air, with entry and exit distances in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelStep {
    pub cell: UVec3,
    pub material: u8,
    pub distance: f32,
    pub exit_distance: f32,
    /// Entry face. Zero for a ray starting within the grid.
    pub normal: IVec3,
}

/// First non-air cell along a ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelHit {
    pub cell: UVec3,
    pub material: u8,
    pub distance: f32,
    pub position: Vec3,
    pub normal: IVec3,
}

impl VoxelGrid {
    /// Create an empty volume. Origin is the minimum corner, in world space.
    pub fn new(size: UVec3, origin: Vec3, voxel_size: f32) -> Result<Self, TerrainError> {
        let n = count(&size.to_array())?;
        let axes = [
            Axis::new(origin.x, 0, voxel_size, size.x)?,
            Axis::new(origin.y, 0, voxel_size, size.y)?,
            Axis::new(origin.z, 0, voxel_size, size.z)?,
        ];
        let mut data = buffer(n)?;
        data.resize(n, 0);
        Ok(Self { size, axes, data })
    }

    pub fn size(&self) -> UVec3 {
        self.size
    }
    pub fn origin(&self) -> Vec3 {
        self.corner(UVec3::ZERO)
    }
    pub fn voxel_size(&self) -> f32 {
        self.axes[0].spacing
    }

    /// Storage order is X fastest, then Y, then Z. Zero is air.
    pub fn materials(&self) -> &[u8] {
        &self.data
    }
    pub fn materials_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    fn corner(&self, p: UVec3) -> Vec3 {
        Vec3::new(
            self.axes[0].at(p.x),
            self.axes[1].at(p.y),
            self.axes[2].at(p.z),
        )
    }

    fn index(&self, p: UVec3) -> usize {
        (p.x + self.size.x * (p.y + self.size.y * p.z)) as usize
    }

    pub fn get(&self, p: UVec3) -> Option<u8> {
        p.cmplt(self.size).all().then(|| self.data[self.index(p)])
    }

    pub fn set(&mut self, p: UVec3, material: u8) -> Result<(), TerrainError> {
        if p.cmpge(self.size).any() {
            return Err(TerrainError::OutOfBounds);
        }
        let i = self.index(p);
        self.data[i] = material;
        Ok(())
    }

    /// Front-to-back grid traversal, clipped to a finite world distance.
    /// Simultaneous crossings advance all tied axes, with X/Y/Z normal priority.
    pub fn traverse(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> impl Iterator<Item = VoxelStep> + '_ {
        Ray::new(origin, direction, max_distance)
            .and_then(|ray| Walk::new(ray, self.axes.map(Some)))
            .into_iter()
            .flatten()
            .map(|v| VoxelStep {
                cell: v.cell,
                material: self.data[self.index(v.cell)],
                distance: v.enter as f32,
                exit_distance: v.exit as f32,
                normal: v.normal,
            })
    }

    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<VoxelHit> {
        let ray = Ray::new(origin, direction, max_distance)?;
        let walk = Walk::new(ray, self.axes.map(Some))?;
        for visit in walk {
            let material = self.data[self.index(visit.cell)];
            if material != 0 {
                return Some(VoxelHit {
                    cell: visit.cell,
                    material,
                    distance: visit.enter as f32,
                    position: ray.at(visit.enter).as_vec3(),
                    normal: visit.normal,
                });
            }
        }
        None
    }

    /// Extract exposed rectangles. Palette indices equal material IDs.
    pub fn greedy_mesh(&self, palette: &[Vec4]) -> Result<Mesh, TerrainError> {
        self.greedy_mesh_with_neighbors(palette, |_| false)
    }

    /// Query occupancy immediately beyond each boundary using local signed cell
    /// coordinates. Adjacent solids hide shared faces regardless of material.
    pub fn greedy_mesh_with_neighbors(
        &self,
        palette: &[Vec4],
        mut solid: impl FnMut(IVec3) -> bool,
    ) -> Result<Mesh, TerrainError> {
        if let Some(&missing) = self
            .data
            .iter()
            .find(|&&m| m != 0 && m as usize >= palette.len())
        {
            return Err(TerrainError::MissingMaterial(missing));
        }
        if !palette.iter().skip(1).copied().all(valid_color) {
            return Err(TerrainError::InvalidColor);
        }
        let mut mesh = Mesh::default();
        let mut mask = buffer(self.data.len() / self.size.min_element() as usize)?;
        for axis in 0..3 {
            // Positive U cross positive V points along the current positive axis.
            let u = (axis + 1) % 3;
            let v = (axis + 2) % 3;
            let width = self.size[u] as usize;
            let height = self.size[v] as usize;
            mask.resize(width * height, 0u8);
            for sign in [-1, 1] {
                for layer in 0..self.size[axis] {
                    let mut cell = UVec3::ZERO;
                    cell[axis] = layer;
                    for y in 0..height {
                        cell[v] = y as u32;
                        for x in 0..width {
                            cell[u] = x as u32;
                            let id = self.data[self.index(cell)];
                            if id == 0 {
                                continue;
                            }
                            let mut neighbor = cell.as_ivec3();
                            neighbor[axis] += sign;
                            let covered = match self.get(neighbor.as_uvec3()) {
                                Some(other) => other != 0,
                                None => solid(neighbor),
                            };
                            if !covered {
                                mask[y * width + x] = id;
                            }
                        }
                    }
                    // Taking a rectangle clears its mask entries for the next slice.
                    for y in 0..height {
                        let mut x = 0;
                        while x < width {
                            let id = mask[y * width + x];
                            if id == 0 {
                                x += 1;
                                continue;
                            }
                            let mut w = 1;
                            while x + w < width && mask[y * width + x + w] == id {
                                w += 1;
                            }
                            let row = |dy: usize| {
                                let start = (y + dy) * width + x;
                                start..start + w
                            };
                            let mut h = 1;
                            while y + h < height && mask[row(h)].iter().all(|&m| m == id) {
                                h += 1;
                            }
                            for dy in 0..h {
                                mask[row(dy)].fill(0);
                            }
                            let mut base = UVec3::ZERO;
                            base[axis] = layer + u32::from(sign > 0);
                            base[u] = x as u32;
                            base[v] = y as u32;
                            let face = Face {
                                base,
                                axis,
                                sign,
                                width: w as u32,
                                height: h as u32,
                                color: palette[id as usize],
                            };
                            self.emit(&mut mesh, face)?;
                            x += w;
                        }
                    }
                }
            }
        }
        Ok(mesh)
    }

    fn emit(&self, mesh: &mut Mesh, face: Face) -> Result<(), TerrainError> {
        let Face {
            base,
            axis,
            sign,
            width,
            height,
            color,
        } = face;
        if mesh.vertices.len() + 4 > MAX_VERTICES {
            return Err(TerrainError::TooLarge);
        }
        mesh.vertices
            .try_reserve(4)
            .map_err(|_| TerrainError::TooLarge)?;
        mesh.indices
            .try_reserve(6)
            .map_err(|_| TerrainError::TooLarge)?;
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let mut normal = Vec3::ZERO;
        normal[axis] = sign as f32;
        let mut tangent = Vec3::ZERO;
        tangent[u] = 1.0;
        let first = mesh.vertices.len() as u32;
        for (x, y) in [(0, 0), (width, 0), (width, height), (0, height)] {
            let mut point = base;
            point[u] += x;
            point[v] += y;
            let mut vertex = Vertex::new(self.corner(point), normal, Vec2::new(x as f32, y as f32));
            vertex.color = color;
            vertex.tangent = tangent.extend(sign as f32);
            mesh.vertices.push(vertex);
        }
        let indices = if sign > 0 {
            [0, 1, 2, 0, 2, 3]
        } else {
            [0, 2, 1, 0, 3, 2]
        };
        mesh.indices.extend(indices.map(|i| first + i));
        Ok(())
    }
}

struct Face {
    base: UVec3,
    axis: usize,
    sign: i32,
    width: u32,
    height: u32,
    color: Vec4,
}

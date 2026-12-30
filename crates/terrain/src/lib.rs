#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod field;
mod landscape;
mod mesh;
mod noise;
mod ray;
mod scatter;
mod voxel;

pub use field::{Brush, Chunk, HeightField, SurfaceSample};
pub use landscape::{BiomePalette, Generator, Preset};
pub use mesh::MeshOptions;
pub use noise::Noise;
pub use ray::TerrainHit;
pub use scatter::{Instance, Scatter};
pub use voxel::{VoxelGrid, VoxelHit, VoxelStep};

use glam::Vec4;
use std::fmt;

/// Failure to construct, modify, or extract geometry from a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainError {
    InvalidDimensions,
    InvalidTransform,
    InvalidHeight,
    InvalidBrush,
    InvalidErosion,
    InvalidMeshOptions,
    InvalidScatter,
    OutOfBounds,
    InvalidColor,
    MissingMaterial(u8),
    TooLarge,
}

impl fmt::Display for TerrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use TerrainError::*;
        f.write_str(match self {
            InvalidDimensions => "invalid dimensions or sample count",
            InvalidTransform => "grid spacing or coordinates are outside the supported precision",
            InvalidHeight => "height must be finite and within the supported range",
            InvalidBrush => "invalid brush center, radius, or strength",
            InvalidErosion => "expected a talus angle in [0, pi/2) and a rate in [0, 1]",
            InvalidMeshOptions => "invalid LOD, UV scale, skirt depth, or palette thresholds",
            InvalidScatter => "invalid scatter density, height, slope, or scale range",
            OutOfBounds => "coordinate or chunk outside the grid",
            InvalidColor => "palette colors must be finite RGBA in [0, 1]",
            MissingMaterial(id) => return write!(f, "missing palette color for material {id}"),
            TooLarge => "grid, output, or allocation exceeds the supported budget",
        })
    }
}
impl std::error::Error for TerrainError {}

const MAX_SAMPLES: usize = 1 << 24;
const MAX_VERTICES: usize = 1 << 22;
const MAX_COORD: f32 = 1.0e12;

fn count(dimensions: &[u32]) -> Result<usize, TerrainError> {
    dimensions.iter().try_fold(1usize, |count, &n| {
        if n == 0 {
            return Err(TerrainError::InvalidDimensions);
        }
        count
            .checked_mul(n as usize)
            .filter(|&n| n <= MAX_SAMPLES)
            .ok_or(TerrainError::TooLarge)
    })
}

fn buffer<T>(capacity: usize) -> Result<Vec<T>, TerrainError> {
    let mut data = Vec::new();
    data.try_reserve_exact(capacity)
        .map_err(|_| TerrainError::TooLarge)?;
    Ok(data)
}

fn valid_color(color: Vec4) -> bool {
    color.is_finite() && color.min_element() >= 0.0 && color.max_element() <= 1.0
}

/// Integer coordinates keep adjacent chunks on the same floating point lattice.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    origin: f32,
    offset: i32,
    spacing: f32,
    cells: u32,
}

impl Axis {
    fn new(origin: f32, offset: i32, spacing: f32, cells: u32) -> Result<Self, TerrainError> {
        let axis = Self {
            origin,
            offset,
            spacing,
            cells,
        };
        let extent = axis.at(0).abs().max(axis.at(cells).abs());
        // Leave enough precision to distinguish every pair of grid planes.
        if !origin.is_finite()
            || !spacing.is_finite()
            || spacing < 1e-6
            || !extent.is_finite()
            || extent > MAX_COORD
            || extent * f32::EPSILON > spacing
        {
            return Err(TerrainError::InvalidTransform);
        }
        Ok(axis)
    }

    fn at(self, i: u32) -> f32 {
        (self.origin as f64 + (self.offset as f64 + i as f64) * self.spacing as f64) as f32
    }

    /// Right-hand cell at grid lines, last cell on the far edge.
    fn locate(self, value: f64) -> u32 {
        let index = (((value - self.origin as f64) / self.spacing as f64) - self.offset as f64)
            .floor() as u32;
        let i = index.min(self.cells - 1);
        if i > 0 && value < self.at(i) as f64 {
            i - 1
        } else if i + 1 < self.cells && value >= self.at(i + 1) as f64 {
            i + 1
        } else {
            i
        }
    }
}

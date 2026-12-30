use crate::{Chunk, HeightField, MeshOptions, Noise, TerrainError, noise::smooth, valid_color};
use glam::{IVec2, UVec2, Vec2, Vec3, Vec4};
use kestrel_geometry::Mesh;

/// Landscapes designed for 0.5–2 metre sample spacing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Meadow,
    Alpine,
    Archipelago,
    Badlands,
}

/// Altitude bands with smooth transitions. The cliff tint follows local slope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomePalette {
    pub sea_level: f32,
    pub tree_line: f32,
    pub summit_line: f32,
    pub water: Vec4,
    pub shore: Vec4,
    pub lowland: Vec4,
    pub upland: Vec4,
    pub cliff: Vec4,
    pub summit: Vec4,
}

impl Default for BiomePalette {
    fn default() -> Self {
        Preset::Meadow.palette()
    }
}

impl Preset {
    pub fn palette(self) -> BiomePalette {
        let (tree_line, summit_line, swatches) = match self {
            Self::Meadow => (
                5.5,
                10.0,
                [0x226e7a, 0xd8be86, 0x42834d, 0x9eb554, 0x8f8372, 0xe7cc81],
            ),
            Self::Alpine => (
                11.0,
                19.0,
                [0x205375, 0xaba27d, 0x25624e, 0x819563, 0x656574, 0xeff6fc],
            ),
            Self::Archipelago => (
                4.0,
                9.0,
                [0x087d9a, 0xffdfa4, 0x69aa54, 0x136f53, 0x716159, 0xa1c75a],
            ),
            Self::Badlands => (
                6.0,
                14.0,
                [0x427575, 0xe7bd79, 0xd7864d, 0xae4b31, 0x763d32, 0xffd59b],
            ),
        };
        let [water, shore, lowland, upland, cliff, summit] = swatches.map(|rgb: u32| {
            let byte = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.0;
            Vec4::new(byte(16), byte(8), byte(0), 1.0)
        });
        BiomePalette {
            sea_level: 0.0,
            tree_line,
            summit_line,
            water,
            shore,
            lowland,
            upland,
            cliff,
            summit,
        }
    }

    pub fn mesh_options(self) -> MeshOptions {
        MeshOptions {
            palette: self.palette(),
            ..Default::default()
        }
    }
}

impl BiomePalette {
    pub(crate) fn validate(self) -> Result<(), TerrainError> {
        let valid = [
            self.water,
            self.shore,
            self.lowland,
            self.upland,
            self.cliff,
            self.summit,
        ]
        .into_iter()
        .all(valid_color);
        if !valid {
            return Err(TerrainError::InvalidColor);
        }
        if ![self.sea_level, self.tree_line, self.summit_line]
            .into_iter()
            .all(|v| v.abs() <= crate::MAX_COORD)
            || self.tree_line <= self.sea_level
            || self.summit_line <= self.tree_line
        {
            return Err(TerrainError::InvalidMeshOptions);
        }
        Ok(())
    }

    /// Sample the same world-space color function used by the terrain mesher.
    /// Expects ordered thresholds, finite coordinates, and a unit normal.
    pub fn color(&self, position: Vec3, normal: Vec3) -> Vec4 {
        let p = Vec2::new(position.x, position.z);
        let variation = Noise::new(83).fbm(p * 0.067, 3);
        let beach = ((self.tree_line - self.sea_level) * 0.18).max(f32::MIN_POSITIVE);
        let h = position.y + beach * variation * 1.4;
        let low = self
            .shore
            .lerp(self.lowland, smooth((h - self.sea_level) / beach));
        let high = low.lerp(
            self.upland,
            smooth((h - self.sea_level - beach) / (self.tree_line - self.sea_level)),
        );
        let snow = smooth((h - self.tree_line) / (self.summit_line - self.tree_line));
        let steep = smooth((0.90 - normal.y + variation * 0.10) / 0.28);
        let land = high.lerp(self.summit, snow).lerp(self.cliff, steep);
        let wet = smooth((self.sea_level - position.y) / (beach * 1.6));
        let mut color = land.lerp(self.water, wet);
        let brightness = 1.0 + 0.16 * variation;
        color *= Vec4::new(brightness, brightness, brightness, 1.0);
        color.clamp(Vec4::ZERO, Vec4::ONE)
    }
}

/// Stateless generator. Any world point can be reproduced without generating its neighbors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Generator {
    pub seed: u64,
    pub preset: Preset,
}

impl Generator {
    pub const fn new(seed: u64, preset: Preset) -> Self {
        Self { seed, preset }
    }

    /// Analytic procedural height. Use HeightField::height_at for the faceted surface after sampling.
    pub fn height_at(self, point: Vec2) -> f32 {
        let n = Noise::new(self.seed);
        let q = point * 0.012;
        let warp = Vec2::new(
            n.fbm(q + Vec2::new(4.2, 1.8), 3),
            n.fbm(q + Vec2::new(-2.4, 5.4), 3),
        );
        let p = q + warp * 0.39 + Vec2::new(0.42, 0.65);
        match self.preset {
            Preset::Meadow => {
                let hills = n.fbm(p, 5);
                let brook = n.fbm(q * 0.55 + warp * 0.15, 3).abs();
                let bank = smooth(brook / 0.10);
                -0.65 + bank * (5.2 + hills * 10.5) + n.fbm(p * 4.0, 3) * 0.6
            }
            Preset::Alpine => {
                let mass = smooth(0.50 + 1.5 * n.fbm(p * 0.58, 4));
                let ridges = n.ridged(p * 1.25, 6);
                1.2 + 26.0 * mass * ridges + n.fbm(p * 2.6, 4) * 4.8
            }
            Preset::Archipelago => {
                let islands = n.fbm(p * 1.13, 5);
                let coast = smooth((islands + 0.09) * 3.0);
                islands * 14.0 - 0.85 + coast * n.ridged(p * 2.0, 4) * 6.5
            }
            Preset::Badlands => {
                let strata = (n.fbm(p * 0.79, 4) + 0.45) * 5.0;
                let step = strata.floor() + smooth((strata - strata.floor() - 0.55) * 2.7);
                0.9 + 3.0 * step + 1.2 * n.fbm(p * 4.0, 3)
            }
        }
    }

    pub fn generate(
        self,
        size: UVec2,
        origin: Vec2,
        spacing: f32,
    ) -> Result<HeightField, TerrainError> {
        HeightField::from_fn(size, origin, spacing, |p| self.height_at(p))
    }

    /// Generate a tile including a one-sample border for consistent normal computation.
    /// Only mesh/scatter the returned inner chunk. The tile origin is coord * cells * spacing.
    pub fn tile(
        self,
        coord: IVec2,
        cells: u32,
        spacing: f32,
    ) -> Result<(HeightField, Chunk), TerrainError> {
        if cells == 0 {
            return Err(TerrainError::InvalidDimensions);
        }
        let size = UVec2::splat(cells.checked_add(3).ok_or(TerrainError::TooLarge)?);
        let offset = |c: i32| {
            i32::try_from(c as i64 * cells as i64 - 1).map_err(|_| TerrainError::InvalidTransform)
        };
        let start = IVec2::new(offset(coord.x)?, offset(coord.y)?);
        let field =
            HeightField::from_offset(size, Vec2::ZERO, start, spacing, |p| self.height_at(p))?;
        Ok((
            field,
            Chunk {
                start: UVec2::ONE,
                cells: UVec2::splat(cells),
            },
        ))
    }

    /// Generate a standalone tile, using the palette specified in the mesh options.
    pub fn chunk_mesh(
        self,
        coord: IVec2,
        cells: u32,
        spacing: f32,
        options: MeshOptions,
    ) -> Result<Mesh, TerrainError> {
        let (field, chunk) = self.tile(coord, cells, spacing)?;
        field.chunk_mesh(chunk, options)
    }
}

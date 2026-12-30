use crate::{Chunk, HeightField, MAX_COORD, TerrainError, count, noise::hash};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

/// One jittered candidate per square of a world-aligned grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scatter {
    pub seed: u64,
    pub spacing: f32,
    /// Acceptance probability before slope and elevation filtering.
    pub probability: f32,
    pub min_height: f32,
    pub max_height: f32,
    /// Maximum inclination in radians.
    pub max_slope: f32,
    pub min_scale: f32,
    pub max_scale: f32,
}

impl Default for Scatter {
    fn default() -> Self {
        Self {
            seed: 0,
            spacing: 3.0,
            probability: 0.55,
            min_height: 0.8,
            max_height: 12.0,
            max_slope: 0.62,
            min_scale: 0.72,
            max_scale: 1.25,
        }
    }
}

/// World transform inputs for a tree, rock, or other prop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub position: Vec3,
    pub normal: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

impl HeightField {
    pub fn scatter(&self, options: Scatter) -> Result<Vec<Instance>, TerrainError> {
        self.scatter_chunk(self.full_chunk(), options)
    }

    /// The lower corner is inclusive, upper corner exclusive along both axes.
    /// Cell identities depend only on world coordinates and the seed.
    pub fn scatter_chunk(
        &self,
        chunk: Chunk,
        options: Scatter,
    ) -> Result<Vec<Instance>, TerrainError> {
        let end = self.xz(chunk.end(self)?);
        let start = self.xz(chunk.start);
        let Scatter {
            seed,
            spacing,
            probability,
            min_height,
            max_height,
            max_slope,
            min_scale,
            max_scale,
        } = options;
        if !spacing.is_finite()
            || spacing <= 0.0
            || !(0.0..=1.0).contains(&probability)
            || !(0.0..=FRAC_PI_2).contains(&max_slope)
            || !min_height.is_finite()
            || !max_height.is_finite()
            || min_height > max_height
            || !min_scale.is_finite()
            || !max_scale.is_finite()
            || min_scale <= 0.0
            || min_scale > max_scale
            || max_scale > MAX_COORD
        {
            return Err(TerrainError::InvalidScatter);
        }

        let lo = start.as_dvec2() / spacing as f64;
        let hi = end.as_dvec2() / spacing as f64;
        // Ensure even the jittered points are distinguishable in f32.
        if lo.abs().max(hi.abs()).max_element() > (1 << 21) as f64 {
            return Err(TerrainError::InvalidScatter);
        }
        // Include touching cells and decide ownership after rounding to f32.
        let first = lo.floor().as_ivec2() - glam::IVec2::ONE;
        let past = hi.ceil().as_ivec2() + glam::IVec2::ONE;
        count(&(past - first).as_uvec2().to_array())?;
        let mut result = Vec::new();
        let unit = |value: u64| ((value >> 40) as f32) / 16_777_216.0;
        for z in first.y..past.y {
            for x in first.x..past.x {
                if unit(hash(seed, x, z)) >= probability {
                    continue;
                }
                let random = |stream| unit(hash(seed ^ stream, x, z));
                let coordinate = |cell: i32, offset: f32| {
                    ((cell as f64 + 0.12 + 0.76 * offset as f64) * spacing as f64) as f32
                };
                let point = Vec2::new(
                    coordinate(x, random(0x8f2c19ae)),
                    coordinate(z, random(0xefb6910a)),
                );
                if point.cmplt(start).any() || point.cmpge(end).any() {
                    continue;
                }
                let Some(surface) = self.sample(point) else {
                    continue;
                };
                if !(min_height..=max_height).contains(&surface.height)
                    || surface.slope() > max_slope
                {
                    continue;
                }
                result.try_reserve(1).map_err(|_| TerrainError::TooLarge)?;
                result.push(Instance {
                    position: Vec3::new(point.x, surface.height, point.y),
                    normal: surface.normal,
                    yaw: TAU * random(0x54109a44),
                    scale: min_scale + (max_scale - min_scale) * random(0xd36c72db),
                });
            }
        }
        Ok(result)
    }
}

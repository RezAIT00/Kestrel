use crate::{Axis, MAX_COORD, TerrainError, buffer, count, noise::smooth};
use glam::{FloatExt, IVec2, UVec2, Vec2, Vec3};
use std::f32::consts::FRAC_PI_2;

/// A rectangle of cells. Two neighbors share their outer row of samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub start: UVec2,
    pub cells: UVec2,
}

impl Chunk {
    pub(crate) fn end(self, field: &HeightField) -> Result<UVec2, TerrainError> {
        if self.cells.min_element() == 0
            || self.start.cmpge(field.size).any()
            || self.cells.cmpge(field.size - self.start).any()
        {
            return Err(TerrainError::OutOfBounds);
        }
        Ok(self.start + self.cells)
    }
}

/// Sculpt with a smooth radial falloff, at full strength in the center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Brush {
    /// Signed height delta in metres.
    Raise(f32),
    /// Interpolate toward a target elevation, strength in [0, 1].
    Flatten { height: f32, strength: f32 },
    /// Interpolate toward a 3x3 neighborhood mean, strength in [0, 1].
    Smooth(f32),
}

/// Surface elevation and interpolated shading normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceSample {
    pub height: f32,
    pub normal: Vec3,
}

impl SurfaceSample {
    /// Inclination in radians from horizontal.
    pub fn slope(self) -> f32 {
        self.normal.y.clamp(-1.0, 1.0).acos()
    }
}

/// Dense XZ grid of Y values, row-major with X varying fastest.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightField {
    pub(crate) axes: [Axis; 2],
    size: UVec2,
    heights: Vec<f32>,
}

fn valid_height(height: f32) -> Result<(), TerrainError> {
    if height.abs() <= MAX_COORD {
        Ok(())
    } else {
        Err(TerrainError::InvalidHeight)
    }
}

impl HeightField {
    fn layout(
        size: UVec2,
        origin: Vec2,
        offset: IVec2,
        spacing: f32,
    ) -> Result<([Axis; 2], usize), TerrainError> {
        if size.min_element() < 2 {
            return Err(TerrainError::InvalidDimensions);
        }
        let n = count(&size.to_array())?;
        let axes = [
            Axis::new(origin.x, offset.x, spacing, size.x - 1)?,
            Axis::new(origin.y, offset.y, spacing, size.y - 1)?,
        ];
        Ok((axes, n))
    }

    /// Import an existing array. Dimensions count samples, including both edges.
    pub fn new(
        size: UVec2,
        origin: Vec2,
        spacing: f32,
        heights: Vec<f32>,
    ) -> Result<Self, TerrainError> {
        let (axes, n) = Self::layout(size, origin, IVec2::ZERO, spacing)?;
        if heights.len() != n {
            return Err(TerrainError::InvalidDimensions);
        }
        heights.iter().copied().try_for_each(valid_height)?;
        Ok(Self {
            axes,
            size,
            heights,
        })
    }

    /// Sample a height function at world coordinates.
    pub fn from_fn(
        size: UVec2,
        origin: Vec2,
        spacing: f32,
        f: impl FnMut(Vec2) -> f32,
    ) -> Result<Self, TerrainError> {
        Self::from_offset(size, origin, IVec2::ZERO, spacing, f)
    }

    pub(crate) fn from_offset(
        size: UVec2,
        origin: Vec2,
        offset: IVec2,
        spacing: f32,
        mut f: impl FnMut(Vec2) -> f32,
    ) -> Result<Self, TerrainError> {
        let (axes, n) = Self::layout(size, origin, offset, spacing)?;
        let mut heights = buffer(n)?;
        for z in 0..size.y {
            for x in 0..size.x {
                let h = f(Vec2::new(axes[0].at(x), axes[1].at(z)));
                valid_height(h)?;
                heights.push(h);
            }
        }
        Ok(Self {
            axes,
            size,
            heights,
        })
    }

    pub fn size(&self) -> UVec2 {
        self.size
    }
    pub fn spacing(&self) -> f32 {
        self.axes[0].spacing
    }
    pub fn origin(&self) -> Vec2 {
        self.xz(UVec2::ZERO)
    }
    pub fn max(&self) -> Vec2 {
        self.xz(self.size - UVec2::ONE)
    }
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub fn height_range(&self) -> (f32, f32) {
        self.heights
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &h| {
                (lo.min(h), hi.max(h))
            })
    }

    pub fn full_chunk(&self) -> Chunk {
        Chunk {
            start: UVec2::ZERO,
            cells: self.size - UVec2::ONE,
        }
    }

    /// Tile the field, clipping the last row and column to the remaining extent.
    pub fn chunks(&self, cells: u32) -> Result<impl Iterator<Item = Chunk> + use<>, TerrainError> {
        if cells == 0 {
            return Err(TerrainError::InvalidDimensions);
        }
        let end = self.size - UVec2::ONE;
        Ok((0..end.y).step_by(cells as usize).flat_map(move |z| {
            (0..end.x).step_by(cells as usize).map(move |x| {
                let start = UVec2::new(x, z);
                Chunk {
                    start,
                    cells: (end - start).min(UVec2::splat(cells)),
                }
            })
        }))
    }

    fn index(&self, p: UVec2) -> usize {
        (p.x + self.size.x * p.y) as usize
    }

    pub(crate) fn xz(&self, p: UVec2) -> Vec2 {
        Vec2::new(self.axes[0].at(p.x), self.axes[1].at(p.y))
    }

    pub(crate) fn raw(&self, p: UVec2) -> f32 {
        self.heights[self.index(p)]
    }

    pub fn get(&self, p: UVec2) -> Option<f32> {
        p.cmplt(self.size).all().then(|| self.raw(p))
    }

    pub fn set(&mut self, p: UVec2, height: f32) -> Result<(), TerrainError> {
        if p.cmpge(self.size).any() {
            return Err(TerrainError::OutOfBounds);
        }
        valid_height(height)?;
        let i = self.index(p);
        self.heights[i] = height;
        Ok(())
    }

    pub(crate) fn normal(&self, p: UVec2) -> Vec3 {
        let lower = p.saturating_sub(UVec2::ONE);
        let upper = (p + UVec2::ONE).min(self.size - UVec2::ONE);
        let span = self.xz(upper) - self.xz(lower);
        let dx = self.raw(UVec2::new(upper.x, p.y)) - self.raw(UVec2::new(lower.x, p.y));
        let dz = self.raw(UVec2::new(p.x, upper.y)) - self.raw(UVec2::new(p.x, lower.y));
        Vec3::new(-dx / span.x, 1.0, -dz / span.y).normalize()
    }

    /// Express an XZ position in the same triangle basis used by LOD zero.
    fn triangle(&self, point: Vec2) -> Option<([UVec2; 3], Vec3)> {
        if !point.is_finite() || point.cmplt(self.origin()).any() || point.cmpgt(self.max()).any() {
            return None;
        }
        let a = UVec2::new(
            self.axes[0].locate(point.x as f64),
            self.axes[1].locate(point.y as f64),
        );
        let b = a + UVec2::Y;
        let c = a + UVec2::X;
        let d = a + UVec2::ONE;
        let t = (point - self.xz(a)) / (self.xz(d) - self.xz(a));
        let s = t.x + t.y;
        if s <= 1.0 {
            Some(([a, b, c], Vec3::new(1.0 - s, t.y, t.x)))
        } else {
            Some(([d, c, b], Vec3::new(s - 1.0, 1.0 - t.y, 1.0 - t.x)))
        }
    }

    /// Piecewise-linear interpolation on the closed domain of the full-detail mesh.
    pub fn height_at(&self, point: Vec2) -> Option<f32> {
        let (corners, weights) = self.triangle(point)?;
        Some(Vec3::from_array(corners.map(|p| self.raw(p))).dot(weights))
    }

    pub fn sample(&self, point: Vec2) -> Option<SurfaceSample> {
        let ([a, b, c], w) = self.triangle(point)?;
        let height = Vec3::new(self.raw(a), self.raw(b), self.raw(c)).dot(w);
        let normal =
            (self.normal(a) * w.x + self.normal(b) * w.y + self.normal(c) * w.z).normalize();
        Some(SurfaceSample { height, normal })
    }

    /// Return the number of altered samples. Validation failures leave the field intact.
    pub fn apply_brush(
        &mut self,
        center: Vec2,
        radius: f32,
        brush: Brush,
    ) -> Result<usize, TerrainError> {
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return Err(TerrainError::InvalidBrush);
        }
        match brush {
            Brush::Raise(h) => valid_height(h)?,
            Brush::Flatten { strength, .. } | Brush::Smooth(strength)
                if !(0.0..=1.0).contains(&strength) =>
            {
                return Err(TerrainError::InvalidBrush);
            }
            Brush::Flatten { height, .. } => valid_height(height)?,
            Brush::Smooth(_) => {}
        }

        let limits = |axis: Axis, c: f32| {
            let start = axis.locate(c as f64 - radius as f64);
            let end = axis.locate(c as f64 + radius as f64) + 1;
            start..=end
        };
        let xs = limits(self.axes[0], center.x);
        let zs = limits(self.axes[1], center.y);
        // Stage only the brush rectangle so smoothing never reads its own writes.
        let mut changes = buffer(xs.clone().count() * zs.clone().count())?;
        for z in zs {
            for x in xs.clone() {
                let p = UVec2::new(x, z);
                let r = self.xz(p).as_dvec2().distance(center.as_dvec2()) / radius as f64;
                if r >= 1.0 {
                    continue;
                }
                let weight = smooth(1.0 - r as f32);
                let old = self.raw(p);
                let new = match brush {
                    Brush::Raise(amount) => old + amount * weight,
                    Brush::Flatten { height, strength } => old.lerp(height, strength * weight),
                    Brush::Smooth(strength) => {
                        let mut sum = 0.0f64;
                        let mut n = 0;
                        for j in z.saturating_sub(1)..=(z + 1).min(self.size.y - 1) {
                            for i in x.saturating_sub(1)..=(x + 1).min(self.size.x - 1) {
                                sum += self.raw(UVec2::new(i, j)) as f64;
                                n += 1;
                            }
                        }
                        old.lerp((sum / n as f64) as f32, strength * weight)
                    }
                };
                valid_height(new)?;
                if new != old {
                    changes.push((self.index(p), new));
                }
            }
        }
        for &(index, h) in &changes {
            self.heights[index] = h;
        }
        Ok(changes.len())
    }

    /// Conservative thermal erosion with closed boundaries. Transfer sediment
    /// along cardinal edges steeper than the talus angle (radians). The rate
    /// ranges from zero (no change) to one (maximum transfer per pass).
    pub fn erode(&mut self, iterations: u32, talus: f32, rate: f32) -> Result<(), TerrainError> {
        if !(0.0..FRAC_PI_2).contains(&talus) || !(0.0..=1.0).contains(&rate) {
            return Err(TerrainError::InvalidErosion);
        }
        if iterations == 0 || rate == 0.0 {
            return Ok(());
        }
        let threshold = (self.spacing() as f64) * (talus as f64).tan();
        let mut delta = buffer(self.heights.len())?;
        delta.resize(self.heights.len(), 0.0);
        for _ in 0..iterations {
            // Each edge is visited once. At most half a cell's excess can leave per pass.
            let mut transfer = |a: usize, b: usize| {
                let drop = self.heights[a] as f64 - self.heights[b] as f64;
                let flux = (drop.abs() - threshold).max(0.0) * drop.signum() * rate as f64 * 0.125;
                delta[a] -= flux;
                delta[b] += flux;
            };
            for z in 0..self.size.y {
                for x in 0..self.size.x {
                    let i = self.index(UVec2::new(x, z));
                    if x + 1 < self.size.x {
                        transfer(i, i + 1);
                    }
                    if z + 1 < self.size.y {
                        transfer(i, i + self.size.x as usize);
                    }
                }
            }
            let mut changed = false;
            for (height, change) in self.heights.iter_mut().zip(&mut delta) {
                let h = (*height as f64 + *change) as f32;
                changed |= h != *height;
                *height = h;
                *change = 0.0;
            }
            if !changed {
                break;
            }
        }
        Ok(())
    }
}

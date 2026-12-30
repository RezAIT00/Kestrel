use crate::TileError;
use glam::{DVec2, IVec2, Vec2};

/// Inclusive bounds, including both endpoints. A reversed axis makes the range empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileRect {
    pub min: IVec2,
    pub max: IVec2,
}

impl TileRect {
    pub const ALL: Self = Self::new(IVec2::MIN, IVec2::MAX);
    pub const EMPTY: Self = Self::new(IVec2::ONE, IVec2::ZERO);

    pub const fn new(min: IVec2, max: IVec2) -> Self {
        Self { min, max }
    }

    /// The center cell and its eight neighbors, clipped at the limits of i32.
    pub fn around(center: IVec2) -> Self {
        Self::new(
            center.saturating_sub(IVec2::ONE),
            center.saturating_add(IVec2::ONE),
        )
    }

    pub fn is_empty(self) -> bool {
        self.min.cmpgt(self.max).any()
    }

    pub fn contains(self, cell: IVec2) -> bool {
        self.min.cmple(cell).all() && cell.cmple(self.max).all()
    }
}

/// Half-open world-space bounds. Touching edges alone do not count as overlap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldRect {
    pub min: Vec2,
    pub max: Vec2,
}

impl WorldRect {
    pub const fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    pub fn is_empty(self) -> bool {
        !self.min.is_finite() || !self.max.is_finite() || !self.min.cmplt(self.max).all()
    }

    pub fn intersects(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.min.cmplt(other.max).all()
            && other.min.cmplt(self.max).all()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Orthogonal,
    Isometric,
}

/// Screen coordinates increase right and down. The origin is the top-left
/// corner of orthogonal cell (0,0) or the top vertex of its isometric diamond.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    orientation: Orientation,
    size: Vec2,
    origin: Vec2,
}

impl Grid {
    pub fn new(orientation: Orientation, size: Vec2) -> Result<Self, TileError> {
        if !size.is_finite() || size.cmple(Vec2::ZERO).any() {
            return Err(TileError::InvalidGrid);
        }
        Ok(Self {
            orientation,
            size,
            origin: Vec2::ZERO,
        })
    }

    pub fn orthogonal(size: Vec2) -> Result<Self, TileError> {
        Self::new(Orientation::Orthogonal, size)
    }

    pub fn isometric(size: Vec2) -> Result<Self, TileError> {
        Self::new(Orientation::Isometric, size)
    }

    pub fn with_origin(mut self, origin: Vec2) -> Result<Self, TileError> {
        if !origin.is_finite() {
            return Err(TileError::InvalidGrid);
        }
        self.origin = origin;
        Ok(self)
    }

    pub fn orientation(self) -> Orientation {
        self.orientation
    }

    pub fn tile_size(self) -> Vec2 {
        self.size
    }

    pub fn origin(self) -> Vec2 {
        self.origin
    }

    // Promote before adding/subtracting coordinates, especially at i32::MAX.
    fn project(self, p: DVec2) -> DVec2 {
        let axes = match self.orientation {
            Orientation::Orthogonal => p,
            Orientation::Isometric => DVec2::new(p.x - p.y, p.x + p.y) * 0.5,
        };
        axes * self.size.as_dvec2() + self.origin.as_dvec2()
    }

    fn unproject(self, world: DVec2) -> DVec2 {
        let p = (world - self.origin.as_dvec2()) / self.size.as_dvec2();
        match self.orientation {
            Orientation::Orthogonal => p,
            Orientation::Isometric => DVec2::new(p.y + p.x, p.y - p.x),
        }
    }

    /// Project a cell's origin (for a sprite's top left, use `tile_bounds`).
    pub fn tile_to_world(self, cell: IVec2) -> Vec2 {
        self.project(cell.as_dvec2()).as_vec2()
    }

    pub fn tile_center(self, cell: IVec2) -> Vec2 {
        self.project(cell.as_dvec2() + DVec2::splat(0.5)).as_vec2()
    }

    /// Inverse projection followed by floor, including for negative coordinates.
    /// Non-finite points and points outside the signed cell domain return `None`.
    pub fn world_to_tile(self, world: Vec2) -> Option<IVec2> {
        let cell = self.unproject(world.as_dvec2()).floor();
        (cell.cmpge(IVec2::MIN.as_dvec2()).all() && cell.cmple(IVec2::MAX.as_dvec2()).all())
            .then(|| cell.as_ivec2())
    }

    pub fn tile_bounds(self, cell: IVec2) -> WorldRect {
        self.offset_bounds(cell, Vec2::ZERO)
    }

    pub(crate) fn offset_bounds(self, cell: IVec2, offset: Vec2) -> WorldRect {
        let mut min = self.project(cell.as_dvec2()) + offset.as_dvec2();
        let size = self.size.as_dvec2();
        if self.orientation == Orientation::Isometric {
            min.x -= size.x * 0.5;
        }
        WorldRect::new(min.as_vec2(), (min + size).as_vec2())
    }

    /// Actual outer polygon of a tile rectangle, clockwise from its origin.
    /// For merged isometric colliders this returns a parallelogram.
    pub fn corners(self, cells: TileRect) -> Option<[Vec2; 4]> {
        if cells.is_empty() {
            return None;
        }
        let a = cells.min.as_dvec2();
        let b = cells.max.as_dvec2() + DVec2::ONE;
        Some([a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)].map(|p| self.project(p).as_vec2()))
    }

    /// Conservative range of sprites that might touch the view. Test projected
    /// boxes afterwards, especially for the corners of isometric views.
    pub fn covering_tiles(self, view: WorldRect) -> TileRect {
        self.covering_with_offset(view, Vec2::ZERO)
    }

    pub(crate) fn covering_with_offset(self, view: WorldRect, offset: Vec2) -> TileRect {
        if view.is_empty() || !offset.is_finite() {
            return TileRect::EMPTY;
        }
        let a = view.min.as_dvec2() - offset.as_dvec2();
        let b = view.max.as_dvec2() - offset.as_dvec2();
        let (lo, hi) = match self.orientation {
            Orientation::Orthogonal => (self.unproject(a), self.unproject(b)),
            Orientation::Isometric => {
                let lo = DVec2::new(self.unproject(a).x, self.unproject(DVec2::new(b.x, a.y)).y);
                let hi = DVec2::new(self.unproject(b).x, self.unproject(DVec2::new(a.x, b.y)).y);
                // An axis-aligned sprite extends half a cell beyond the diamond
                // in each direction along the two inverse-projected axes.
                (lo - DVec2::splat(0.5), hi + DVec2::splat(0.5))
            }
        };
        // Float-to-integer casts saturate for views spanning the entire map.
        TileRect::new(lo.floor().as_ivec2(), (hi.ceil() - DVec2::ONE).as_ivec2())
    }
}

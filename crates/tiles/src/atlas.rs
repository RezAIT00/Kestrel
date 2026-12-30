use crate::{Tile, TileError};
use glam::{UVec2, Vec2};
use std::collections::BTreeMap;

/// Forward transform of the image: swap axes first, then reflect horizontally
/// and/or vertically. These three flags describe all eight square symmetries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flip {
    pub horizontal: bool,
    pub vertical: bool,
    pub diagonal: bool,
}

impl Flip {
    pub const NONE: Self = Self {
        horizontal: false,
        vertical: false,
        diagonal: false,
    };
    pub const HORIZONTAL: Self = Self {
        horizontal: true,
        ..Self::NONE
    };
    pub const VERTICAL: Self = Self {
        vertical: true,
        ..Self::NONE
    };
    pub const DIAGONAL: Self = Self {
        diagonal: true,
        ..Self::NONE
    };

    /// Inverse transform: find a destination corner's source texture coordinates.
    pub fn source_uv(self, mut uv: Vec2) -> Vec2 {
        if self.horizontal {
            uv.x = 1.0 - uv.x;
        }
        if self.vertical {
            uv.y = 1.0 - uv.y;
        }
        if self.diagonal {
            Vec2::new(uv.y, uv.x)
        } else {
            uv
        }
    }
}

/// A regular row-major texture grid. Margin is on all four edges. Spacing
/// separates adjacent tiles. Incomplete strips at right/bottom are ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sheet {
    image_size: UVec2,
    tile_size: UVec2,
    margin: u32,
    spacing: u32,
    columns: u32,
    count: u32,
}

impl Sheet {
    pub fn new(image_size: UVec2, tile_size: UVec2) -> Result<Self, TileError> {
        Self::with_padding(image_size, tile_size, 0, 0)
    }

    pub fn with_padding(
        image_size: UVec2,
        tile_size: UVec2,
        margin: u32,
        spacing: u32,
    ) -> Result<Self, TileError> {
        let extent = |image: u32, tile: u32| {
            if tile == 0 {
                return Err(TileError::InvalidSheet);
            }
            let available = u64::from(image)
                .checked_sub(2 * u64::from(margin))
                .ok_or(TileError::InvalidSheet)?;
            Ok(((available + u64::from(spacing)) / (u64::from(tile) + u64::from(spacing))) as u32)
        };
        let columns = extent(image_size.x, tile_size.x)?;
        let rows = extent(image_size.y, tile_size.y)?;
        let count = columns
            .checked_mul(rows)
            .filter(|&n| n != 0)
            .ok_or(TileError::InvalidSheet)?;
        Ok(Self {
            image_size,
            tile_size,
            margin,
            spacing,
            columns,
            count,
        })
    }

    /// Restrict the sheet to a prefix, e.g. a partially occupied final row.
    pub fn with_count(mut self, count: u32) -> Result<Self, TileError> {
        if count == 0 || count > self.count {
            return Err(TileError::InvalidSheet);
        }
        self.count = count;
        Ok(self)
    }

    pub fn count(self) -> u32 {
        self.count
    }

    pub fn columns(self) -> u32 {
        self.columns
    }

    pub fn tile_size(self) -> UVec2 {
        self.tile_size
    }

    pub fn image_size(self) -> UVec2 {
        self.image_size
    }

    /// Normalized UVs at top-left, top-right, bottom-right and bottom-left.
    pub fn uvs(self, index: u32, flip: Flip) -> Option<[Vec2; 4]> {
        if index >= self.count {
            return None;
        }
        let cell = UVec2::new(index % self.columns, index / self.columns).as_vec2();
        let size = self.tile_size.as_vec2();
        let origin = cell * (size + self.spacing as f32) + self.margin as f32;
        let image = self.image_size.as_vec2();
        Some(
            [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]
                .map(|corner| (origin + flip.source_uv(corner) * size) / image),
        )
    }
}

/// A frame references a global atlas ID, sampled as a static image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub id: u32,
    pub seconds: f32,
}

impl Frame {
    pub const fn new(id: u32, seconds: f32) -> Self {
        Self { id, seconds }
    }
}

#[derive(Clone, Debug)]
struct Animation {
    // Sorted exclusive end times allow binary search for variable-duration frames.
    ends: Vec<(f32, u32)>,
    duration: f32,
}

impl Animation {
    fn frame(&self, seconds: f32) -> u32 {
        let phase = if seconds.is_finite() {
            seconds.rem_euclid(self.duration)
        } else {
            0.0
        };
        let index = self.ends.partition_point(|&(end, _)| end <= phase);
        self.ends[index.min(self.ends.len() - 1)].1
    }
}

/// Texture lookup for one sprite. Use `sheet` as the texture key and `uv` in
/// top-left, top-right, bottom-right, bottom-left order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasSample {
    pub sheet: u32,
    pub frame: u32,
    pub uv: [Vec2; 4],
}

/// Non-overlapping global ID ranges, keyed by the first ID of each sheet.
#[derive(Clone, Debug, Default)]
pub struct Atlas {
    sheets: BTreeMap<u32, Sheet>,
    animations: BTreeMap<u32, Animation>,
}

impl Atlas {
    /// A single sheet starting at ID 0. For multiple sheets start with `default`.
    pub fn new(image_size: UVec2, tile_size: UVec2) -> Result<Self, TileError> {
        let mut atlas = Self::default();
        atlas.insert(0, Sheet::new(image_size, tile_size)?)?;
        Ok(atlas)
    }

    pub fn insert(&mut self, first: u32, sheet: Sheet) -> Result<(), TileError> {
        let last = first
            .checked_add(sheet.count - 1)
            .ok_or(TileError::InvalidSheet)?;
        if let Some((&start, other)) = self.sheets.range(..=last).next_back()
            && start + (other.count - 1) >= first
        {
            return Err(TileError::OverlappingSheets);
        }
        self.sheets.insert(first, sheet);
        Ok(())
    }

    pub fn sheet_for(&self, id: u32) -> Option<(u32, Sheet)> {
        let (&first, &sheet) = self.sheets.range(..=id).next_back()?;
        (id - first < sheet.count).then_some((first, sheet))
    }

    /// Validate all frame IDs and times before replacing an existing animation.
    pub fn set_animation(&mut self, id: u32, frames: &[Frame]) -> Result<(), TileError> {
        self.sheet_for(id).ok_or(TileError::UnknownTile(id))?;
        if frames.is_empty() {
            return Err(TileError::InvalidAnimation);
        }
        let mut ends = Vec::with_capacity(frames.len());
        let mut duration = 0.0;
        for frame in frames {
            self.sheet_for(frame.id)
                .ok_or(TileError::UnknownTile(frame.id))?;
            let next = duration + frame.seconds;
            if !next.is_finite() || next <= duration {
                return Err(TileError::InvalidAnimation);
            }
            duration = next;
            ends.push((duration, frame.id));
        }
        self.animations.insert(id, Animation { ends, duration });
        Ok(())
    }

    pub fn remove_animation(&mut self, id: u32) -> bool {
        self.animations.remove(&id).is_some()
    }

    /// Loop at the supplied clock time. Negative time wraps, non-finite time
    /// starts at frame zero, and missing textures return `None`.
    pub fn sample(&self, tile: Tile, seconds: f32) -> Option<AtlasSample> {
        let frame = self
            .animations
            .get(&tile.id)
            .map_or(tile.id, |anim| anim.frame(seconds));
        let (sheet, layout) = self.sheet_for(frame)?;
        Some(AtlasSample {
            sheet,
            frame,
            uv: layout.uvs(frame - sheet, tile.flip)?,
        })
    }
}

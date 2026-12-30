#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod atlas;
mod collision;
mod edit;
mod grid;
mod layer;
mod map;
#[cfg(feature = "tiled")]
pub mod tiled;

pub use atlas::{Atlas, AtlasSample, Flip, Frame, Sheet};
pub use edit::{Autotile, Change, Edit, Neighbors};
pub use grid::{Grid, Orientation, TileRect, WorldRect};
pub use layer::{CHUNK_SIZE, Layer};
pub use map::{Sprite, TileMap, TilePlacement};

use glam::IVec2;
use std::fmt;

/// IDs are application-defined. ID zero is a valid tile. An empty cell is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tile {
    pub id: u32,
    pub flip: Flip,
    pub solid: bool,
}

impl Tile {
    pub const fn new(id: u32) -> Self {
        Self {
            id,
            flip: Flip::NONE,
            solid: false,
        }
    }

    pub const fn solid(id: u32) -> Self {
        Self {
            solid: true,
            ..Self::new(id)
        }
    }

    pub const fn with_flip(self, flip: Flip) -> Self {
        Self { flip, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileError {
    InvalidGrid,
    InvalidSheet,
    OverlappingSheets,
    UnknownTile(u32),
    InvalidAnimation,
    OutsideFill(IVec2),
    FillLimit(usize),
    EditConflict(IVec2),
}

impl fmt::Display for TileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGrid => write!(
                f,
                "grid requires finite origin and finite positive tile dimensions"
            ),
            Self::InvalidSheet => write!(f, "invalid atlas dimensions, padding, count or ID range"),
            Self::OverlappingSheets => write!(f, "atlas sheet IDs overlap"),
            Self::UnknownTile(id) => write!(f, "no atlas sheet contains tile {id}"),
            Self::InvalidAnimation => write!(
                f,
                "animation requires frames with finite positive durations"
            ),
            Self::OutsideFill(p) => write!(f, "fill seed {p} is outside the fill bounds"),
            Self::FillLimit(n) => write!(f, "flood fill would exceed {n} cells"),
            Self::EditConflict(p) => write!(f, "cell {p} has changed since the edit"),
        }
    }
}

impl std::error::Error for TileError {}

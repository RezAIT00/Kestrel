use crate::{Tile, TileRect};
use glam::{IVec2, Vec2, Vec4};
use std::collections::BTreeMap;

/// Side length in cells. Each 32-bit row mask skips empty runs in one step.
pub const CHUNK_SIZE: i32 = u32::BITS as i32;
const SIDE: usize = CHUNK_SIZE as usize;

#[derive(Clone, Debug, Default)]
struct Row {
    occupied: u32,
    tiles: [Tile; SIDE],
}

#[derive(Clone, Debug, Default)]
struct Chunk {
    rows: [Option<Box<Row>>; SIDE],
    len: usize,
}

fn split(cell: IVec2) -> (i32, i32, usize, usize) {
    (
        cell.x.div_euclid(CHUNK_SIZE),
        cell.y.div_euclid(CHUNK_SIZE),
        cell.x.rem_euclid(CHUNK_SIZE) as usize,
        cell.y.rem_euclid(CHUNK_SIZE) as usize,
    )
}

/// Sparse layer with world-space offset, straight-alpha tint and independent
/// rendering and collision switches. Rows inside a chunk are allocated lazily.
#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    pub collision_enabled: bool,
    pub tint: Vec4,
    pub offset: Vec2,
    // Ordered by chunk Y then chunk X for range culling without walking holes.
    chunks: BTreeMap<i32, BTreeMap<i32, Box<Chunk>>>,
    chunk_count: usize,
    len: usize,
}

impl Default for Layer {
    fn default() -> Self {
        Self::new("")
    }
}

impl Layer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            visible: true,
            collision_enabled: true,
            tint: Vec4::ONE,
            offset: Vec2::ZERO,
            chunks: BTreeMap::new(),
            chunk_count: 0,
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn chunk_count(&self) -> usize {
        self.chunk_count
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.chunk_count = 0;
        self.len = 0;
    }

    pub fn get(&self, cell: IVec2) -> Option<Tile> {
        let (cx, cy, x, y) = split(cell);
        let row = self.chunks.get(&cy)?.get(&cx)?.rows[y].as_ref()?;
        (row.occupied & (1 << x) != 0).then(|| row.tiles[x])
    }

    /// Paint or erase one cell, returning its previous value.
    pub fn set(&mut self, cell: IVec2, tile: impl Into<Option<Tile>>) -> Option<Tile> {
        let Some(tile) = tile.into() else {
            return self.remove(cell);
        };
        let (cx, cy, x, y) = split(cell);
        let chunk = self
            .chunks
            .entry(cy)
            .or_default()
            .entry(cx)
            .or_insert_with(|| {
                self.chunk_count += 1;
                Box::default()
            });
        let row = chunk.rows[y].get_or_insert_default();
        let old = std::mem::replace(&mut row.tiles[x], tile);
        if row.occupied & (1 << x) != 0 {
            return Some(old);
        }
        row.occupied |= 1 << x;
        self.len += 1;
        chunk.len += 1;
        None
    }

    pub fn remove(&mut self, cell: IVec2) -> Option<Tile> {
        let (cx, cy, x, y) = split(cell);
        let band = self.chunks.get_mut(&cy)?;
        let chunk = band.get_mut(&cx)?;
        let row = chunk.rows[y].as_mut()?;
        let bit = 1 << x;
        if row.occupied & bit == 0 {
            return None;
        }
        let old = row.tiles[x];
        row.occupied &= !bit;
        if row.occupied == 0 {
            chunk.rows[y] = None;
        }
        self.len -= 1;
        chunk.len -= 1;
        if chunk.len == 0 {
            band.remove(&cx);
            self.chunk_count -= 1;
            if band.is_empty() {
                self.chunks.remove(&cy);
            }
        }
        Some(old)
    }

    pub fn iter(&self) -> impl Iterator<Item = (IVec2, Tile)> + '_ {
        self.tiles_in(TileRect::ALL)
    }

    /// Nonempty cells in deterministic row-major order across chunk seams.
    /// Only occupied chunk bands and chunks in the specified range are visited.
    pub fn tiles_in(&self, bounds: TileRect) -> impl Iterator<Item = (IVec2, Tile)> + '_ {
        let (left, top, x0, y0) = split(bounds.min);
        let (right, bottom, x1, y1) = split(bounds.max);
        let bands = (!bounds.is_empty()).then(|| self.chunks.range(top..=bottom));
        bands.into_iter().flatten().flat_map(move |(&cy, band)| {
            let start = if cy == top { y0 } else { 0 };
            let end = if cy == bottom { y1 } else { SIDE - 1 };
            (start..=end).flat_map(move |y| {
                band.range(left..=right)
                    .filter_map(move |(&cx, chunk)| {
                        let row = chunk.rows[y].as_ref()?;
                        let mut bits = row.occupied;
                        if cx == left {
                            bits &= u32::MAX << x0;
                        }
                        if cx == right {
                            bits &= u32::MAX >> (SIDE - 1 - x1);
                        }
                        Some(std::iter::from_fn(move || {
                            if bits == 0 {
                                return None;
                            }
                            let x = bits.trailing_zeros() as usize;
                            bits &= bits - 1;
                            let cell =
                                IVec2::new(cx * CHUNK_SIZE + x as i32, cy * CHUNK_SIZE + y as i32);
                            Some((cell, row.tiles[x]))
                        }))
                    })
                    .flatten()
            })
        })
    }
}

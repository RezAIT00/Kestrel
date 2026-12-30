use crate::{Layer, Tile, TileError, TileRect};
use glam::IVec2;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub cell: IVec2,
    pub before: Option<Tile>,
    pub after: Option<Tile>,
}

/// A stroke on a single layer, with one change per affected cell. The caller
/// retains the target layer. Undo and redo verify all cells before writing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
    changes: Vec<Change>,
}

impl Edit {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn undo(&self, layer: &mut Layer) -> Result<(), TileError> {
        self.apply(layer, true)
    }

    pub fn redo(&self, layer: &mut Layer) -> Result<(), TileError> {
        self.apply(layer, false)
    }

    fn apply(&self, layer: &mut Layer, undo: bool) -> Result<(), TileError> {
        for c in &self.changes {
            let expected = if undo { c.after } else { c.before };
            if layer.get(c.cell) != expected {
                return Err(TileError::EditConflict(c.cell));
            }
        }
        self.write(layer, undo);
        Ok(())
    }

    fn write(&self, layer: &mut Layer, undo: bool) {
        for c in &self.changes {
            layer.set(c.cell, if undo { c.before } else { c.after });
        }
    }
}

// Low four bits: N E S W. Upper four bits: NE SE SW NW.
const OFFSETS: [IVec2; 8] = [
    IVec2::NEG_Y,
    IVec2::X,
    IVec2::Y,
    IVec2::NEG_X,
    IVec2::new(1, -1),
    IVec2::ONE,
    IVec2::new(-1, 1),
    IVec2::NEG_ONE,
];

fn neighbor(cell: IVec2, offset: IVec2) -> Option<IVec2> {
    Some(IVec2::new(
        cell.x.checked_add(offset.x)?,
        cell.y.checked_add(offset.y)?,
    ))
}

impl Layer {
    /// Apply a stroke, retaining the first value and the last write at each
    /// position. Repeated writes with no net change do not enter the edit.
    pub fn paint(&mut self, stroke: impl IntoIterator<Item = (IVec2, Option<Tile>)>) -> Edit {
        let mut edit = Edit::default();
        let mut indices = HashMap::new();
        for (cell, after) in stroke {
            let index = *indices.entry(cell).or_insert_with(|| {
                edit.changes.push(Change {
                    cell,
                    before: self.get(cell),
                    after,
                });
                edit.changes.len() - 1
            });
            edit.changes[index].after = after;
        }
        edit.changes.retain(|c| c.before != c.after);
        edit.write(self, false);
        edit
    }

    /// Four-connected fill matching the entire original tile (including
    /// emptiness, flips and solidity). Both bounds and a work limit are explicit.
    /// Exceeding the limit leaves the layer untouched.
    pub fn flood_fill(
        &mut self,
        seed: IVec2,
        after: Option<Tile>,
        bounds: TileRect,
        max_cells: usize,
    ) -> Result<Edit, TileError> {
        if !bounds.contains(seed) {
            return Err(TileError::OutsideFill(seed));
        }
        let before = self.get(seed);
        let mut edit = Edit::default();
        if before == after {
            return Ok(edit);
        }
        let mut seen = HashSet::new();
        let mut visit = |cell: IVec2, changes: &mut Vec<Change>| -> Result<(), TileError> {
            if bounds.contains(cell) && self.get(cell) == before && seen.insert(cell) {
                if changes.len() == max_cells {
                    return Err(TileError::FillLimit(max_cells));
                }
                changes.push(Change {
                    cell,
                    before,
                    after,
                });
            }
            Ok(())
        };
        // The edit itself doubles as the breadth-first queue.
        visit(seed, &mut edit.changes)?;
        let mut head = 0;
        while head < edit.changes.len() {
            let cell = edit.changes[head].cell;
            head += 1;
            for &offset in &OFFSETS[..4] {
                if let Some(next) = neighbor(cell, offset) {
                    visit(next, &mut edit.changes)?;
                }
            }
        }
        edit.write(self, false);
        Ok(edit)
    }

    /// Bit order from low to high: N, E, S, W, NE, SE, SW, NW.
    pub fn neighbor_mask(
        &self,
        cell: IVec2,
        mode: Neighbors,
        connects: impl Fn(Tile) -> bool,
    ) -> u8 {
        let mut mask = 0;
        for (i, &offset) in OFFSETS.iter().enumerate() {
            if i >= 4 {
                match mode {
                    Neighbors::Cardinal => break,
                    Neighbors::Gated => {
                        let sides = [0b0011, 0b0110, 0b1100, 0b1001][i - 4];
                        if mask & sides != sides {
                            continue;
                        }
                    }
                    Neighbors::Eight => {}
                }
            }
            if neighbor(cell, offset)
                .and_then(|p| self.get(p))
                .is_some_and(&connects)
            {
                mask |= 1 << i;
            }
        }
        mask
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Neighbors {
    Cardinal,
    Eight,
    /// A diagonal only connects when both of its adjacent sides connect.
    Gated,
}

/// A terrain family comprises the base ID and all registered variant IDs.
/// Missing masks resolve to the base ID.
#[derive(Clone, Debug)]
pub struct Autotile {
    base: u32,
    mode: Neighbors,
    variants: BTreeMap<u8, u32>,
}

impl Autotile {
    pub fn new(base: u32, mode: Neighbors) -> Self {
        Self {
            base,
            mode,
            variants: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, mask: u8, variant: u32) {
        self.variants.insert(mask, variant);
    }

    /// Recompute terrain in the given area against a consistent snapshot of all
    /// neighbors, including those outside the area. Preserves solidity and flips.
    pub fn apply(&self, layer: &mut Layer, bounds: TileRect) -> Edit {
        let mut family: HashSet<u32> = self.variants.values().copied().collect();
        family.insert(self.base);
        let connects = |tile: Tile| family.contains(&tile.id);
        let changes = layer
            .tiles_in(bounds)
            .filter_map(|(cell, tile)| {
                if !connects(tile) {
                    return None;
                }
                let mask = layer.neighbor_mask(cell, self.mode, connects);
                let id = *self.variants.get(&mask).unwrap_or(&self.base);
                (tile.id != id).then_some(Change {
                    cell,
                    before: Some(tile),
                    after: Some(Tile { id, ..tile }),
                })
            })
            .collect();
        let edit = Edit { changes };
        edit.write(layer, false);
        edit
    }
}

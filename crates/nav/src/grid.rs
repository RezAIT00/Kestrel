use std::{cmp::Reverse, collections::BinaryHeap, sync::Arc};

use crate::{Cell, NavError, Vec2};

pub(crate) const NONE: u32 = u32::MAX;
const STRAIGHT: u64 = 1000;
const DIAGONAL: u64 = 1414;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Movement {
    Four,
    /// Both side cells must also be open for diagonal movement.
    #[default]
    Eight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridEdit {
    Blocked(Cell, bool),
    Weight(Cell, u16),
}

#[derive(Clone, Copy, Debug)]
struct Tile {
    blocked: bool,
    // Each bit prohibits crossing one edge (including diagonal corners).
    // Stored in what would otherwise be alignment padding.
    cliffs: u8,
    weight: u16,
}
const W: u8 = 1;
const E: u8 = 2;
const N: u8 = 4;
const S: u8 = 8;
const NW: u8 = 16;
const NE: u8 = 32;
const SW: u8 = 64;
const SE: u8 = 128;

/// Dense, row-major grid. Clones can share paths and fields until edited.
#[derive(Clone, Debug)]
pub struct Grid {
    size: Cell,
    tiles: Vec<Tile>,
    movement: Movement,
    revision: u64,
    // The generation token also distinguishes independently constructed grids
    // and divergent clones with the same numeric revision.
    pub(crate) token: Arc<()>,
}

impl Grid {
    /// Upper bound for a single dense grid, including on 32-bit targets.
    pub const MAX_CELLS: u32 = 1 << 24;
    /// Larger coordinates cannot represent every half-cell centre in f32.
    pub const MAX_AXIS: u32 = 1 << 23;

    /// Construct an open grid with unit weights and eight-way movement.
    pub fn new(width: u32, height: u32) -> Result<Self, NavError> {
        if width.max(height) > Self::MAX_AXIS {
            return Err(NavError::InvalidSize);
        }
        let count = width
            .checked_mul(height)
            .filter(|n| (1..=Self::MAX_CELLS).contains(n))
            .ok_or(NavError::InvalidSize)?;
        let mut tiles = Vec::new();
        tiles
            .try_reserve_exact(count as usize)
            .map_err(|_| NavError::InvalidSize)?;
        tiles.resize(
            count as usize,
            Tile {
                blocked: false,
                cliffs: 0,
                weight: 1,
            },
        );
        Ok(Self {
            size: Cell::new(width, height),
            tiles,
            movement: Movement::Eight,
            revision: 0,
            token: Arc::new(()),
        })
    }

    pub fn size(&self) -> Cell {
        self.size
    }

    pub fn movement(&self) -> Movement {
        self.movement
    }

    pub fn set_movement(&mut self, movement: Movement) {
        if self.movement != movement {
            self.movement = movement;
            self.changed();
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Limit transitions between neighbouring tiles by their absolute height
    /// difference. Heights are row-major. This bakes symmetric edge flags,
    /// without retaining the supplied floats. A* search, flow fields and path
    /// smoothing share the same restrictions. Blocked tiles keep their flags.
    pub fn set_heights(&mut self, heights: &[f32], max_step: f32) -> Result<(), NavError> {
        if heights.len() != self.tiles.len() {
            return Err(NavError::InvalidSize);
        }
        if !max_step.is_finite() || max_step < 0. || heights.iter().any(|h| !h.is_finite()) {
            return Err(NavError::InvalidHeight);
        }
        let w = self.size.x as usize;
        let mut changed = false;
        for (i, tile) in self.tiles.iter_mut().enumerate() {
            let x = i % w;
            let y = i / w;
            let mut cliffs = 0;
            for (dx, dy, bit) in [
                (-1, 0, W),
                (1, 0, E),
                (0, -1, N),
                (0, 1, S),
                (-1, -1, NW),
                (1, -1, NE),
                (-1, 1, SW),
                (1, 1, SE),
            ] {
                let xx = x.wrapping_add_signed(dx);
                let yy = y.wrapping_add_signed(dy);
                if xx < w
                    && yy < self.size.y as usize
                    && (heights[i] - heights[yy * w + xx]).abs() > max_step
                {
                    cliffs |= bit;
                }
            }
            changed |= tile.cliffs != cliffs;
            tile.cliffs = cliffs;
        }
        if changed {
            self.changed();
        }
        Ok(())
    }

    /// Discard the elevation constraints without changing weights or walls.
    pub fn clear_heights(&mut self) {
        if self.tiles.iter().any(|t| t.cliffs != 0) {
            for tile in &mut self.tiles {
                tile.cliffs = 0;
            }
            self.changed();
        }
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        Arc::make_mut(&mut self.token);
    }

    pub fn contains(&self, cell: Cell) -> bool {
        cell.x < self.size.x && cell.y < self.size.y
    }

    /// Out-of-bounds cells are solid.
    pub fn is_open(&self, cell: Cell) -> bool {
        self.contains(cell) && self.open(self.index(cell))
    }

    /// Returns the stored terrain weight even if the cell is currently blocked.
    pub fn weight(&self, cell: Cell) -> Option<u16> {
        self.contains(cell)
            .then(|| self.tiles[self.index(cell) as usize].weight)
    }

    pub fn center(&self, cell: Cell) -> Option<Vec2> {
        self.contains(cell)
            .then(|| cell.as_vec2() + Vec2::splat(0.5))
    }

    pub fn cell_at(&self, position: Vec2) -> Option<Cell> {
        if !position.is_finite() || position.min_element() < 0.0 {
            return None;
        }
        let cell = position.as_uvec2();
        self.contains(cell).then_some(cell)
    }

    pub fn set_blocked(&mut self, cell: Cell, blocked: bool) -> Result<bool, NavError> {
        self.apply(&[GridEdit::Blocked(cell, blocked)])
    }

    pub fn set_weight(&mut self, cell: Cell, weight: u16) -> Result<bool, NavError> {
        self.apply(&[GridEdit::Weight(cell, weight)])
    }

    /// Validate the entire batch before applying it in order. Returns true
    /// and advances the revision once if any value changed, even transiently.
    pub fn apply(&mut self, edits: &[GridEdit]) -> Result<bool, NavError> {
        for &edit in edits {
            let cell = match edit {
                GridEdit::Weight(_, 0) => return Err(NavError::InvalidWeight),
                GridEdit::Blocked(c, _) | GridEdit::Weight(c, _) => c,
            };
            if !self.contains(cell) {
                return Err(NavError::OutOfBounds(cell));
            }
        }
        let mut changed = false;
        for &edit in edits {
            match edit {
                GridEdit::Blocked(c, b) => {
                    let i = self.index(c) as usize;
                    changed |= self.tiles[i].blocked != b;
                    self.tiles[i].blocked = b;
                }
                GridEdit::Weight(c, w) => {
                    let i = self.index(c) as usize;
                    changed |= self.tiles[i].weight != w;
                    self.tiles[i].weight = w;
                }
            }
        }
        if changed {
            self.changed();
        }
        Ok(changed)
    }

    /// Use [GridSearch] to reuse the search buffers across calls.
    pub fn find_path(&self, start: Cell, goal: Cell) -> Result<GridPath, NavError> {
        GridSearch::new().find_path(self, start, goal)
    }

    /// Continuous visibility between cell centres. Tests both neighbours at
    /// exact corner crossings, even on a four-way grid. Ignores terrain cost.
    pub fn line_of_sight(&self, a: Cell, b: Cell) -> bool {
        self.line_weight(a, b).is_some()
    }

    // Integer traversal avoids rounding disagreements on long shallow rays.
    // Return the maximum weight of all cells entered, excluding the origin.
    fn line_weight(&self, a: Cell, b: Cell) -> Option<u64> {
        if !self.is_open(a) || !self.is_open(b) {
            return None;
        }
        let nx = u64::from(a.x.abs_diff(b.x));
        let ny = u64::from(a.y.abs_diff(b.y));
        let dx = if b.x > a.x { 1 } else { -1 };
        let dy = if b.y > a.y { 1 } else { -1 };
        let (mut ix, mut iy) = (0, 0);
        let mut p = a;
        let mut weight = 1;
        while ix < nx || iy < ny {
            let tx = (2 * ix + 1) * ny;
            let ty = (2 * iy + 1) * nx;
            let edges = self.tiles[self.index(p) as usize].cliffs;
            if tx <= ty && edges & (if dx > 0 { E } else { W }) != 0
                || tx >= ty && edges & (if dy > 0 { S } else { N }) != 0
            {
                return None;
            }
            if tx == ty
                && (!self.is_open(Cell::new(p.x.wrapping_add_signed(dx), p.y))
                    || !self.is_open(Cell::new(p.x, p.y.wrapping_add_signed(dy))))
            {
                return None;
            }
            if tx <= ty {
                p.x = p.x.wrapping_add_signed(dx);
                ix += 1;
            }
            if tx >= ty {
                p.y = p.y.wrapping_add_signed(dy);
                iy += 1;
            }
            let tile = self.tiles[self.index(p) as usize];
            if tile.blocked {
                return None;
            }
            if tx == ty {
                let (corner, back) = match (dx > 0, dy > 0) {
                    (true, true) => (SE, N | W),
                    (false, true) => (SW, N | E),
                    (true, false) => (NE, S | W),
                    (false, false) => (NW, S | E),
                };
                if edges & corner != 0 || tile.cliffs & back != 0 {
                    return None;
                }
            }
            weight = weight.max(u64::from(tile.weight));
        }
        Some(weight)
    }

    pub(crate) fn index(&self, c: Cell) -> u32 {
        c.y * self.size.x + c.x
    }
    pub(crate) fn cell(&self, i: u32) -> Cell {
        Cell::new(i % self.size.x, i / self.size.x)
    }
    pub(crate) fn len(&self) -> usize {
        self.tiles.len()
    }
    pub(crate) fn cost(&self, i: u32) -> u64 {
        self.tiles[i as usize].weight.into()
    }
    fn open(&self, i: u32) -> bool {
        !self.tiles[i as usize].blocked
    }

    pub(crate) fn validate(&self, c: Cell) -> Result<u32, NavError> {
        if !self.contains(c) {
            return Err(NavError::OutOfBounds(c));
        }
        if !self.is_open(c) {
            return Err(NavError::Blocked(c));
        }
        Ok(self.index(c))
    }

    // Traversability is symmetric. The caller chooses the destination cost
    // for forward A* or reverse Dijkstra.
    pub(crate) fn neighbors(&self, i: u32, mut visit: impl FnMut(u32, u64)) {
        let w = self.size.x;
        let x = i % w;
        let edges = self.tiles[i as usize].cliffs;
        let left = x > 0 && edges & W == 0 && self.open(i - 1);
        let right = x + 1 < w && edges & E == 0 && self.open(i + 1);
        let up = i >= w && edges & N == 0 && self.open(i - w);
        let down = i < self.tiles.len() as u32 - w && edges & S == 0 && self.open(i + w);
        if left {
            visit(i - 1, STRAIGHT);
        }
        if right {
            visit(i + 1, STRAIGHT);
        }
        if up {
            visit(i - w, STRAIGHT);
        }
        if down {
            visit(i + w, STRAIGHT);
        }
        if self.movement == Movement::Eight {
            let free = |j: u32, corner: u8, back: u8| {
                edges & corner == 0 && self.open(j) && self.tiles[j as usize].cliffs & back == 0
            };
            if up && left && free(i - w - 1, NW, S | E) {
                visit(i - w - 1, DIAGONAL);
            }
            if up && right && free(i - w + 1, NE, S | W) {
                visit(i - w + 1, DIAGONAL);
            }
            if down && left && free(i + w - 1, SW, N | E) {
                visit(i + w - 1, DIAGONAL);
            }
            if down && right && free(i + w + 1, SE, N | W) {
                visit(i + w + 1, DIAGONAL);
            }
        }
    }
}

fn distance(a: Cell, b: Cell, mode: Movement) -> u64 {
    let x = u64::from(a.x.abs_diff(b.x));
    let y = u64::from(a.y.abs_diff(b.y));
    match mode {
        Movement::Four => STRAIGHT * (x + y),
        Movement::Eight => STRAIGHT * x.abs_diff(y) + DIAGONAL * x.min(y),
    }
}

/// Optimal unsmoothed path, including both endpoints. Cost excludes the start.
#[derive(Clone, Debug)]
pub struct GridPath {
    cells: Vec<Cell>,
    pub cost: u64,
    /// Number of non-stale frontier entries expanded, including the goal.
    pub visited: usize,
    token: Arc<()>,
}

impl GridPath {
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn is_current(&self, grid: &Grid) -> bool {
        Arc::ptr_eq(&self.token, &grid.token)
    }

    /// Pull straight, any-angle segments for a point agent. A shortcut's
    /// octile length times its most expensive entered tile must fit the
    /// original segment budget, preserving detours around expensive terrain.
    pub fn smoothed(&self, grid: &Grid) -> Result<Vec<Cell>, NavError> {
        if !self.is_current(grid) {
            return Err(NavError::StaleGrid);
        }
        let mut waypoints = vec![self.cells[0]];
        let mut prefix = Vec::with_capacity(self.cells.len());
        prefix.push(0);
        for (i, step) in self.cells.windows(2).enumerate() {
            prefix.push(
                prefix[i]
                    + distance(step[0], step[1], grid.movement) * grid.cost(grid.index(step[1])),
            );
        }
        let mut anchor = 0;
        let last = self.cells.len() - 1;
        // Probe exponentially so straight runs don't require testing every
        // prefix. Visibility needn't be monotone, so keep a known safe end.
        while anchor < last {
            let start = self.cells[anchor];
            let safe = |index: usize| {
                let end = self.cells[index];
                grid.line_weight(start, end).is_some_and(|w| {
                    w * distance(start, end, Movement::Eight) <= prefix[index] - prefix[anchor]
                })
            };
            let mut end = anchor + 1;
            while end < last {
                let mut probe = (end + (end - anchor)).min(last);
                if safe(probe) {
                    end = probe;
                    continue;
                }
                while probe - end > 1 {
                    let mid = (end + probe) / 2;
                    if safe(mid) {
                        end = mid;
                    } else {
                        probe = mid;
                    }
                }
                break;
            }
            waypoints.push(self.cells[end]);
            anchor = end;
        }
        Ok(waypoints)
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    g: u64,
    parent: u32,
}

const EMPTY: Node = Node {
    g: u64::MAX,
    parent: NONE,
};

/// Reusable A* scratch. Only touched nodes need resetting between queries.
/// Ties prefer smaller remaining distance, then smaller row-major index.
#[derive(Default, Debug)]
pub struct GridSearch {
    nodes: Vec<Node>,
    touched: Vec<u32>,
    frontier: BinaryHeap<Reverse<(u64, u64, u32)>>,
}

impl GridSearch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn find_path(
        &mut self,
        grid: &Grid,
        start: Cell,
        goal: Cell,
    ) -> Result<GridPath, NavError> {
        let from = grid.validate(start)?;
        let to = grid.validate(goal)?;
        for i in self.touched.drain(..) {
            self.nodes[i as usize] = EMPTY;
        }
        if grid.len() > self.nodes.len() {
            self.nodes.resize(grid.len(), EMPTY);
        }
        self.frontier.clear();
        self.nodes[from as usize].g = 0;
        self.touched.push(from);
        let h = distance(start, goal, grid.movement);
        self.frontier.push(Reverse((h, h, from)));
        let mut visited = 0;
        while let Some(Reverse((f, h, i))) = self.frontier.pop() {
            let g = f - h;
            if self.nodes[i as usize].g != g {
                continue;
            }
            visited += 1;
            if i == to {
                let mut cells = vec![goal];
                let mut cursor = i;
                while cursor != from {
                    cursor = self.nodes[cursor as usize].parent;
                    cells.push(grid.cell(cursor));
                }
                cells.reverse();
                return Ok(GridPath {
                    cells,
                    cost: g,
                    visited,
                    token: grid.token.clone(),
                });
            }
            grid.neighbors(i, |j, step| {
                let candidate = g + step * grid.cost(j);
                let node = &mut self.nodes[j as usize];
                if candidate < node.g {
                    if node.g == u64::MAX {
                        self.touched.push(j);
                    }
                    *node = Node {
                        g: candidate,
                        parent: i,
                    };
                    let h = distance(grid.cell(j), goal, grid.movement);
                    self.frontier.push(Reverse((candidate + h, h, j)));
                }
            });
        }
        Err(NavError::Unreachable)
    }
}

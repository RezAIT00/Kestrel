//! Compact text tile layers. The same bounded grid drives the scene brush,
//! visibility, contact tests, navigation and merged physics colliders.
use crate::{Error, Node, Result, require};
use glam::{IVec2, Vec2};
use kestrel_tiles::{Grid, Tile, TileMap, TileRect, WorldRect};
use serde::{Deserialize, Serialize};

pub const TILE_CODES: &str = "gfrapbwstl";
pub const TILE_NAMES: [&str; 10] = [
    "Grass", "Flowers", "Trail", "Sand", "Paving", "Bridge", "Water", "Stone", "Hedge", "Lava",
];
fn unit() -> f32 {
    1.
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileLayer {
    pub rows: Vec<String>,
    #[serde(default = "unit")]
    pub tile_size: f32,
}
#[derive(Clone, Debug)]
pub struct Board {
    pub id: u32,
    pub map: TileMap,
    pub bounds: TileRect,
    pub visible: bool,
    pub size: f32,
}
fn tile(code: char) -> Result<Option<Tile>> {
    if code == '.' {
        return Ok(None);
    }
    let id = TILE_CODES
        .find(code)
        .ok_or_else(|| Error(format!("unknown tile code {code:?}")))? as u32;
    Ok(Some(if matches!(code, 'w' | 's' | 't' | 'l') {
        Tile::solid(id)
    } else {
        Tile::new(id)
    }))
}

impl Board {
    pub(crate) fn new(n: &Node, layer: TileLayer) -> Result<Self> {
        let h = layer.rows.len();
        let w = layer.rows.first().map_or(0, String::len);
        require(
            (1..=256).contains(&w)
                && (1..=256).contains(&h)
                && (0.05..=256.).contains(&layer.tile_size),
            "tile map dimensions must be 1..256 and cell size 0.05..256",
        )?;
        let grid = Grid::orthogonal(Vec2::splat(layer.tile_size))
            .and_then(|g| g.with_origin(n.translation.truncate()))
            .map_err(|e| Error(e.to_string()))?;
        let mut map = TileMap::new(grid);
        map.add_layer(&n.name);
        for (y, row) in layer.rows.iter().enumerate() {
            require(
                row.is_ascii() && row.len() == w,
                "tile rows must be rectangular ASCII",
            )?;
            for (x, c) in row.chars().enumerate() {
                map.layers[0].set(IVec2::new(x as i32, y as i32), tile(c)?);
            }
        }
        map.layers[0].visible = n.visible;
        map.layers[0].collision_enabled = n.visible;
        Ok(Self {
            id: n.id,
            map,
            bounds: TileRect::new(IVec2::ZERO, IVec2::new(w as i32 - 1, h as i32 - 1)),
            size: layer.tile_size,
            visible: n.visible,
        })
    }
    pub fn cell(&self, world: Vec2) -> Option<IVec2> {
        self.map
            .grid
            .world_to_tile(world)
            .filter(|c| self.bounds.contains(*c))
    }
    pub fn overlaps(&self, point: Vec2, radius: f32) -> bool {
        if !self.visible {
            return false;
        }
        let r = Vec2::splat(radius);
        self.map
            .collisions(WorldRect::new(point - r, point + r))
            .any(|p| {
                point.distance_squared(point.clamp(p.bounds.min, p.bounds.max)) < radius * radius
            })
    }
    /// Slide a character along blocked cell edges. Substeps prevent crossing
    /// a cell on high-speed inputs without allocating a collider per tile.
    pub fn slide(&self, p: Vec2, delta: Vec2, radius: f32) -> Vec2 {
        if !self.visible || delta == Vec2::ZERO {
            return p;
        }
        let stride = self.size * 0.4;
        let steps = (delta.abs().max_element() / stride).ceil().clamp(1., 128.) as u32;
        let d = (delta / steps as f32).clamp(Vec2::splat(-stride), Vec2::splat(stride));
        let mut at = p;
        for _ in 0..steps {
            for axis in 0..2 {
                if d[axis] == 0. {
                    continue;
                }
                let mut next = at;
                next[axis] += d[axis];
                if self.overlaps(next, radius) {
                    // Resolve up to contact. Diagonal motion keeps its other component.
                    let (mut lo, mut hi) = (0., 1.);
                    for _ in 0..8 {
                        let mid = (lo + hi) * 0.5;
                        next[axis] = at[axis] + d[axis] * mid;
                        if self.overlaps(next, radius) {
                            hi = mid
                        } else {
                            lo = mid
                        }
                    }
                    next[axis] = at[axis] + d[axis] * lo;
                }
                at = next;
            }
        }
        at
    }
    pub fn paint(&self, cells: &[IVec2], code: char, fill: bool) -> Result<TileLayer> {
        require(
            !cells.is_empty() && cells.len() <= 65536,
            "brush requires 1..65536 cells",
        )?;
        require(
            cells.iter().all(|c| self.bounds.contains(*c)),
            "tile outside layer",
        )?;
        let mut layer = self.map.layers[0].clone();
        let new_tile = tile(code)?;
        if fill {
            layer
                .flood_fill(cells[0], new_tile, self.bounds, 65536)
                .map_err(|e| Error(e.to_string()))?;
        } else {
            layer.paint(cells.iter().map(|&c| (c, new_tile)));
        }
        let rows = (0..=self.bounds.max.y)
            .map(|y| {
                (0..=self.bounds.max.x)
                    .map(|x| {
                        layer
                            .get(IVec2::new(x, y))
                            .map_or('.', |t| TILE_CODES.as_bytes()[t.id as usize] as char)
                    })
                    .collect()
            })
            .collect();
        Ok(TileLayer {
            rows,
            tile_size: self.size,
        })
    }
    pub fn rectangles(&self) -> impl Iterator<Item = WorldRect> + '_ {
        self.map.layers[0]
            .collision_rects(self.bounds)
            .into_iter()
            .map(|r| {
                let grid = self.map.grid;
                WorldRect::new(
                    grid.tile_to_world(r.min),
                    grid.tile_to_world(r.max + IVec2::ONE),
                )
            })
    }
}

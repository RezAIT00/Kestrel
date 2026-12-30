use crate::{Atlas, AtlasSample, Grid, Layer, Orientation, Tile, WorldRect};
use glam::{IVec2, Vec4};

/// A placed cell and its projected bounding box (including layer offset).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TilePlacement {
    pub layer: usize,
    pub cell: IVec2,
    pub tile: Tile,
    pub bounds: WorldRect,
}

/// Draw an axis-aligned quad over `placement.bounds`. The UVs already include
/// flips. Tint is straight-alpha RGBA, and the sheet key selects the texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub placement: TilePlacement,
    pub sample: AtlasSample,
    pub tint: Vec4,
}

/// Layers are stored in back-to-front order. Layer indices follow the vector.
#[derive(Clone, Debug)]
pub struct TileMap {
    pub grid: Grid,
    pub layers: Vec<Layer>,
}

impl TileMap {
    pub fn new(grid: Grid) -> Self {
        Self {
            grid,
            layers: Vec::new(),
        }
    }

    pub fn add_layer(&mut self, name: impl Into<String>) -> usize {
        self.layers.push(Layer::new(name));
        self.layers.len() - 1
    }

    pub(crate) fn placements(
        &self,
        layer: usize,
        view: WorldRect,
    ) -> impl Iterator<Item = TilePlacement> + '_ {
        let source = &self.layers[layer];
        let range = self.grid.covering_with_offset(view, source.offset);
        source.tiles_in(range).filter_map(move |(cell, tile)| {
            let bounds = self.grid.offset_bounds(cell, source.offset);
            bounds.intersects(view).then_some(TilePlacement {
                layer,
                cell,
                tile,
                bounds,
            })
        })
    }

    /// Cull against sprite boxes. Orthogonal traversal streams in row-major
    /// order. Isometric traversal sorts each visible layer by depth then X.
    pub fn visible_tiles(&self, view: WorldRect) -> impl Iterator<Item = TilePlacement> + '_ {
        self.layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| layer.visible && layer.tint.is_finite() && layer.tint.w > 0.0)
            .flat_map(move |(index, _)| {
                let mut cells = self.placements(index, view).fuse();
                let mut sorted = Vec::new();
                if self.grid.orientation() == Orientation::Isometric {
                    sorted.extend(&mut cells);
                    sorted.sort_unstable_by_key(|p| {
                        (i64::from(p.cell.x) + i64::from(p.cell.y), p.cell.x)
                    });
                }
                sorted.into_iter().chain(cells)
            })
    }

    /// Renderer-neutral sprite stream. Missing atlas IDs are skipped. Use
    /// `visible_tiles` for custom asset resolution or to diagnose missing IDs.
    pub fn visible_sprites<'a>(
        &'a self,
        view: WorldRect,
        atlas: &'a Atlas,
        seconds: f32,
    ) -> impl Iterator<Item = Sprite> + 'a {
        self.visible_tiles(view).filter_map(move |placement| {
            let sample = atlas.sample(placement.tile, seconds)?;
            let tint = self.layers[placement.layer]
                .tint
                .clamp(Vec4::ZERO, Vec4::ONE);
            Some(Sprite {
                placement,
                sample,
                tint,
            })
        })
    }
}

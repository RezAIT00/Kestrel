use crate::{Layer, Orientation, TileMap, TilePlacement, TileRect, WorldRect};
use glam::Vec2;

impl Layer {
    /// Merge matching horizontal runs on successive rows, clipped to `bounds`.
    /// Returns non-overlapping rectangles in order of first encounter. Visibility
    /// and collision switches do not affect this raw layer geometry.
    pub fn collision_rects(&self, bounds: TileRect) -> Vec<TileRect> {
        let mut cells = self
            .tiles_in(bounds)
            .filter_map(|(cell, tile)| tile.solid.then_some(cell))
            .peekable();
        let mut rects: Vec<TileRect> = Vec::new();
        // Both lists are sorted by left edge. Each prior run is visited at most
        // once per row, even for alternating single-pixel islands.
        let mut previous = Vec::<usize>::new();
        let mut current = Vec::new();
        while let Some(&start) = cells.peek() {
            let mut candidates = previous.iter().copied().peekable();
            while let Some(min) = cells.next_if(|p| p.y == start.y) {
                let mut max = min;
                while let Some(next) =
                    cells.next_if(|p| p.y == min.y && max.x.checked_add(1) == Some(p.x))
                {
                    max = next;
                }
                while candidates.next_if(|&i| rects[i].min.x < min.x).is_some() {}
                if let Some(i) = candidates.next_if(|&i| {
                    let r = rects[i];
                    r.min.x == min.x && r.max.x == max.x && r.max.y.checked_add(1) == Some(min.y)
                }) {
                    rects[i].max.y = min.y;
                    current.push(i);
                } else {
                    current.push(rects.len());
                    rects.push(TileRect::new(min, max));
                }
            }
            std::mem::swap(&mut previous, &mut current);
            current.clear();
        }
        rects
    }
}

impl TileMap {
    /// True when any collision-enabled layer contains a solid cell at this
    /// point. Picking uses the grid's half-open convention at shared edges.
    pub fn solid_at(&self, point: Vec2) -> bool {
        self.layers.iter().any(|layer| {
            layer.collision_enabled
                && self
                    .grid
                    .world_to_tile(point - layer.offset)
                    .and_then(|cell| layer.get(cell))
                    .is_some_and(|tile| tile.solid)
        })
    }

    /// Solid cells with positive-area overlap, including on invisible layers.
    /// Isometric cells test their actual diamond, not just its bounding box.
    pub fn collisions(&self, view: WorldRect) -> impl Iterator<Item = TilePlacement> + '_ {
        self.layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| layer.collision_enabled)
            .flat_map(move |(index, _)| self.placements(index, view))
            .filter(move |p| {
                p.tile.solid
                    && (self.grid.orientation() == Orientation::Orthogonal
                        || diamond_overlaps(p.bounds, view))
            })
    }
}

fn diamond_overlaps(bounds: WorldRect, view: WorldRect) -> bool {
    // The normalized Manhattan distance to the nearest point in the query
    // box is minimized independently on each axis.
    let half = (bounds.max.as_dvec2() - bounds.min.as_dvec2()) * 0.5;
    let center = bounds.min.as_dvec2() + half;
    let nearest = center.clamp(view.min.as_dvec2(), view.max.as_dvec2());
    let distance = (nearest - center).abs() / half;
    distance.x + distance.y < 1.0
}

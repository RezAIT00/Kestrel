# kestrel-tiles

Headless tile maps for Kestrel. The core depends only on `glam`. The default
`tiled` feature adds `serde_json`. Disable default features for the core alone.

```rust
use glam::{IVec2, UVec2, Vec2};
use kestrel_tiles::{Atlas, Frame, Grid, Tile, TileMap, TileRect, WorldRect};

let mut map = TileMap::new(Grid::orthogonal(Vec2::splat(16.0))?);
let ground = map.add_layer("ground");
let layer = &mut map.layers[ground];
let stroke = layer.paint([
    (IVec2::new(-1, 0), Some(Tile::solid(0))),
    (IVec2::ZERO, Some(Tile::solid(1))),
]);
stroke.undo(layer)?;
stroke.redo(layer)?;
assert_eq!(layer.collision_rects(TileRect::ALL).len(), 1);

let mut atlas = Atlas::new(UVec2::new(48, 16), UVec2::splat(16))?;
atlas.set_animation(1, &[Frame::new(1, 0.25), Frame::new(2, 0.25)])?;
let view = WorldRect::new(Vec2::splat(-32.0), Vec2::splat(32.0));
let sprites: Vec<_> = map.visible_sprites(view, &atlas, 0.3).collect();
assert_eq!(sprites[1].sample.frame, 2);
assert!(map.solid_at(Vec2::new(-8.0, 8.0)));
# Ok::<(), kestrel_tiles::TileError>(())
```

## Coordinates and rendering

- `Layer` stores signed `IVec2` coordinates in ordered 32×32 chunks. Rows
  allocate on demand and empty chunks are reclaimed. `None` erases a cell.
  `TileRect` includes both endpoints. `WorldRect` uses half-open bounds.
- `Grid` uses Y-down coordinates. The origin is cell zero's top left, or
  its top vertex for isometric maps. For picking on a shifted layer, subtract
  `layer.offset` before calling `world_to_tile`. World positions use `f32`.
  Rebase large worlds before adjacent cells lose floating-point precision.
- Layers draw in vector order. Orthogonal traversal streams row by row.
  Isometric traversal sorts the visible cells of each layer by depth, then X.
  Draw each `Sprite` as a grid-sized quad over `placement.bounds`. Bind the
  texture keyed by `sample.sheet` (the sheet's first ID), use `sample.uv`
  clockwise from top left, and multiply by the straight-alpha `tint`.
  `visible_sprites` skips missing art. `visible_tiles` accepts any tile IDs.
- Animation frames use seconds and loop on the caller's clock. IDs refer
  directly to static frames, so animations cannot recurse. Padded sheets
  support margins and spacing. All tiles fit the grid's sprite box.

## Editing and collisions

- Keep `Edit` values with the layer they came from. Undo/redo check for
  conflicts before writing. `flood_fill` needs inclusive bounds and a cell
  budget, even when filling empty space. Failed fills leave the layer intact.
- `Autotile` recognizes a base ID and its variants. Register masks with bits
  N, E, S, W, NE, SE, SW, NW from low to high. `Neighbors::Gated` requires
  both adjacent edges for a diagonal. After painting, call `apply` over the
  stroke plus a one-cell border, e.g. `TileRect::around(cell)`.
- `solid_at` and `collisions` honor `collision_enabled` independently of
  visibility. Isometric queries test diamonds. `Layer::collision_rects`
  merges identical solid runs across rows and chunks, without guaranteeing
  a minimum rectangle count. Project with `grid.corners(rect)` and add the
  layer offset for world-space collider polygons.

## Tiled JSON

`tiled::from_json(text)` reads [numeric tile arrays and infinite chunks](https://doc.mapeditor.org/en/stable/reference/json-map-format/).
It preserves external references. `tiled::from_json_with(text, resolve)`
also accepts a callback returning optional borrowed JSON tileset text.
Paths stay relative to their declaring file. The caller loads the images.
After stripping [GID flags](https://doc.mapeditor.org/en/stable/reference/global-tile-ids/),
zero is empty and other IDs become `gid - 1`. The isometric origin follows
[Tiled's map-height offset](https://github.com/mapeditor/tiled/blob/master/src/libtiled/isometricrenderer.cpp).

Regular sheets, animations, group visibility, opacity, tint, pixel offsets
and a boolean `solid` tile or layer property are supported. The importer
rejects base64/compression, image collections and other grid orientations.
It skips object/image layers and ignores custom draw order, blend modes,
parallax, tileset drawing offsets and object collision shapes. JSON is
parsed in memory, so bound input size when accepting untrusted maps.

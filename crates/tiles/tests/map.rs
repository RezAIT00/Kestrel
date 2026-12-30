use glam::{IVec2, UVec2, Vec2, Vec4, ivec2, vec2};
use kestrel_tiles::*;
use std::collections::{BTreeMap, HashSet};

#[test]
fn chunks_use_euclidean_coordinates_and_prune_on_erase() {
    let mut layer = Layer::default();
    for x in [-33, -32, -1, 0, 31, 32] {
        assert_eq!(layer.set(ivec2(x, -1), Tile::new(0)), None);
    }
    assert_eq!(layer.chunk_count(), 4);
    assert_eq!(layer.len(), 6);
    assert_eq!(
        layer.set(ivec2(-32, -1), Tile::solid(7)),
        Some(Tile::new(0))
    );
    assert_eq!(layer.set(ivec2(-32, -1), None), Some(Tile::solid(7)));
    assert_eq!(layer.remove(ivec2(-32, -1)), None);
    assert_eq!(layer.chunk_count(), 4);
    layer.remove(ivec2(-1, -1));
    assert_eq!(layer.chunk_count(), 3);
    assert_eq!(layer.len(), 4);
    layer.clear();
    assert!(layer.is_empty());
    assert_eq!(layer.chunk_count(), 0);
    layer.set(IVec2::MAX, Tile::new(u32::MAX));
    layer.set(IVec2::MIN, Tile::new(0));
    assert_eq!(
        layer.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        [IVec2::MIN, IVec2::MAX]
    );
    assert_eq!(layer.tiles_in(TileRect::EMPTY).count(), 0);
    assert_eq!(layer.tiles_in(TileRect::around(IVec2::MAX)).count(), 1);
    assert_eq!(layer.tiles_in(TileRect::around(IVec2::MIN)).count(), 1);
}

#[test]
fn sparse_traversal_matches_ordered_reference_after_rewrites() {
    let mut layer = Layer::default();
    let mut reference = BTreeMap::new();
    for i in 0..5000 {
        let cell = ivec2((i * 113 % 191) - 95, (i * 79 % 57) - 28);
        let value = Tile::new(i as u32);
        let key = (cell.y, cell.x);
        assert_eq!(layer.set(cell, value), reference.insert(key, value));
        if i % 3 == 0 {
            let prev = (i - 1).max(0);
            let p = ivec2((prev * 113 % 191) - 95, (prev * 79 % 57) - 28);
            assert_eq!(layer.remove(p), reference.remove(&(p.y, p.x)));
        }
    }
    assert_eq!(layer.len(), reference.len());
    for x in [-96, -64, -33, -32, -31, -1, 0, 31, 32, 47, 95] {
        for width in [0, 1, 31, 32, 85] {
            let bounds = TileRect::new(ivec2(x, -11), ivec2(x + width, 23));
            let expected = reference.iter().filter_map(|(&(y, x), &t)| {
                let p = ivec2(x, y);
                bounds.contains(p).then_some((p, t))
            });
            assert!(layer.tiles_in(bounds).eq(expected));
        }
    }
}

#[test]
fn projections_pick_floor_and_project_merged_geometry() {
    let rect = TileRect::new(ivec2(-1, 0), ivec2(0, 0));
    let ortho = Grid::orthogonal(vec2(8.0, 4.0)).unwrap();
    assert_eq!(ortho.world_to_tile(vec2(-0.1, -4.0)), Some(ivec2(-1, -1)));
    assert_eq!(
        ortho.corners(rect).unwrap(),
        [vec2(-8., 0.), vec2(8., 0.), vec2(8., 4.), vec2(-8., 4.)]
    );
    let iso = Grid::isometric(vec2(8., 4.)).unwrap();
    assert_eq!(iso.tile_to_world(ivec2(2, 1)), vec2(4., 6.));
    assert_eq!(iso.tile_center(IVec2::ZERO), vec2(0., 2.));
    assert_eq!(
        iso.corners(rect).unwrap(),
        [vec2(-4., -2.), vec2(4., 2.), vec2(0., 4.), vec2(-8., 0.)]
    );
    assert_eq!(iso.world_to_tile(vec2(0., 0.)), Some(IVec2::ZERO));
    assert_eq!(iso.world_to_tile(vec2(4., 2.)), Some(IVec2::X));
    for grid in [ortho, iso] {
        let grid = grid.with_origin(vec2(-5.5, 13.25)).unwrap();
        for x in -50..50 {
            for y in -50..50 {
                let p = ivec2(x, y);
                assert_eq!(grid.world_to_tile(grid.tile_center(p)), Some(p));
                assert_eq!(grid.world_to_tile(grid.tile_to_world(p)), Some(p));
            }
        }
        assert!(grid.corners(TileRect::EMPTY).is_none());
        assert_eq!(grid.world_to_tile(Vec2::NAN), None);
        assert_eq!(grid.world_to_tile(Vec2::MAX), None);
    }
    for invalid in [Vec2::ZERO, Vec2::NEG_ONE, Vec2::INFINITY, Vec2::NAN] {
        assert_eq!(Grid::orthogonal(invalid), Err(TileError::InvalidGrid));
    }
    assert_eq!(iso.with_origin(Vec2::NAN), Err(TileError::InvalidGrid));
}

#[test]
fn culling_and_painter_order_match_brute_force() {
    for orientation in [Orientation::Orthogonal, Orientation::Isometric] {
        let grid = Grid::new(orientation, vec2(9., 5.))
            .unwrap()
            .with_origin(vec2(-4.5, 7.25))
            .unwrap();
        let mut map = TileMap::new(grid);
        for i in 0..3 {
            let index = map.add_layer(format!("layer{i}"));
            let layer = &mut map.layers[index];
            layer.visible = i != 1;
            layer.offset = vec2(i as f32 * 2.25, 5.5);
            for y in -9..10 {
                for x in -9..10 {
                    if (x + y) % 3 != 1 {
                        layer.set(ivec2(x, y), Tile::new(i));
                    }
                }
            }
        }
        for i in -55..55 {
            let min = vec2(i as f32, (i * 17 % 39) as f32);
            let view = WorldRect::new(min, min + vec2(11.25, 8.75));
            let mut expected = Vec::new();
            for (index, layer) in map.layers.iter().enumerate().filter(|(_, l)| l.visible) {
                let mut visible = Vec::new();
                for (p, _) in layer.iter() {
                    let b = grid.tile_bounds(p);
                    let shifted = WorldRect::new(b.min + layer.offset, b.max + layer.offset);
                    if shifted.intersects(view) {
                        visible.push((index, p));
                    }
                }
                if orientation == Orientation::Isometric {
                    visible.sort_by_key(|(_, p)| (p.x + p.y, p.x));
                }
                expected.extend(visible);
            }
            assert_eq!(
                map.visible_tiles(view)
                    .map(|p| (p.layer, p.cell))
                    .collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(
            map.visible_tiles(WorldRect::new(Vec2::NAN, Vec2::ONE))
                .count(),
            0
        );
        assert_eq!(
            map.visible_tiles(WorldRect::new(Vec2::ONE, Vec2::ZERO))
                .count(),
            0
        );
    }
}

#[test]
fn sprite_stream_filters_missing_art_and_transparent_layers() {
    let mut map = TileMap::new(Grid::orthogonal(Vec2::splat(4.)).unwrap());
    let atlas = Atlas::new(UVec2::splat(4), UVec2::splat(4)).unwrap();
    let view = WorldRect::new(Vec2::ZERO, Vec2::splat(8.));
    for _ in 0..3 {
        let i = map.add_layer("art");
        map.layers[i].set(IVec2::ZERO, Tile::new(0).with_flip(Flip::VERTICAL));
        map.layers[i].set(IVec2::X, Tile::new(1));
        map.layers[i].set(ivec2(0, 2), Tile::new(0));
    }
    map.layers[0].visible = false;
    map.layers[1].tint.w = 0.;
    map.layers[2].tint = Vec4::new(1.5, 0.25, -1.0, 0.5);
    assert_eq!(map.visible_tiles(view).count(), 2);
    let sprites: Vec<_> = map.visible_sprites(view, &atlas, 0.).collect();
    assert_eq!(sprites.len(), 1);
    assert_eq!(sprites[0].placement.layer, 2);
    assert_eq!(
        sprites[0].sample.uv,
        [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO]
    );
    assert_eq!(sprites[0].tint, Vec4::new(1., 0.25, 0., 0.5));
}

#[test]
fn collision_rects_are_exact_across_chunk_seams() {
    let mut layer = Layer::default();
    for y in -33..34 {
        for x in -34..36 {
            layer.set(ivec2(x, y), Tile::solid((x + 34) as u32));
        }
    }
    let all = layer.collision_rects(TileRect::ALL);
    assert_eq!(all, [TileRect::new(ivec2(-34, -33), ivec2(35, 33))]);
    for y in -33..34 {
        for x in -34..36 {
            if (x + 2 * y) % 5 == 0 || y == -2 {
                layer.remove(ivec2(x, y));
            } else if (x * y) % 13 == 0 {
                layer.set(ivec2(x, y), Tile::new(1));
            }
        }
    }
    let bounds = TileRect::new(ivec2(-33, -32), ivec2(32, 32));
    let mut seen = HashSet::new();
    for r in layer.collision_rects(bounds) {
        for x in r.min.x..=r.max.x {
            for y in r.min.y..=r.max.y {
                assert!(seen.insert(ivec2(x, y)), "overlapping colliders");
            }
        }
    }
    let expected: HashSet<_> = layer
        .iter()
        .filter_map(|(p, t)| (bounds.contains(p) && t.solid).then_some(p))
        .collect();
    assert_eq!(seen, expected);
    for p in [IVec2::MIN, IVec2::MAX] {
        layer.set(p, Tile::solid(0));
        assert_eq!(
            layer.collision_rects(TileRect::around(p)),
            [TileRect::new(p, p)]
        );
    }
}

#[test]
fn collision_uses_diamond_shape_and_independent_layer_flags() {
    let mut map = TileMap::new(Grid::isometric(vec2(16., 8.)).unwrap());
    let i = map.add_layer("wall");
    map.layers[i].offset = vec2(8., 2.);
    map.layers[i].set(IVec2::ZERO, Tile::solid(1));
    let corner = WorldRect::new(vec2(0., 2.), vec2(4., 4.));
    assert_eq!(map.visible_tiles(corner).count(), 1);
    assert_eq!(map.collisions(corner).count(), 0); // touches diamond at one point
    assert!(!map.solid_at(vec2(1., 3.)));
    let overlap = WorldRect::new(corner.min, vec2(4.01, 4.));
    map.layers[i].visible = false;
    assert_eq!(map.collisions(overlap).count(), 1);
    assert!(map.solid_at(vec2(8., 6.)));
    assert_eq!(map.visible_tiles(overlap).count(), 0);
    map.layers[i].collision_enabled = false;
    assert!(!map.solid_at(vec2(8., 6.)));
    assert_eq!(map.collisions(overlap).count(), 0);
}

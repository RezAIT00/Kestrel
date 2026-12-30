use glam::{IVec2, ivec2};
use kestrel_tiles::*;

#[test]
fn paint_coalesces_repeated_cells_and_undo_is_atomic() {
    let mut layer = Layer::default();
    let a = ivec2(-1, 2);
    let b = ivec2(33, 2);
    let c = ivec2(34, 2);
    layer.set(a, Tile::solid(6));
    let edit = layer.paint([
        (a, Some(Tile::new(3))),
        (b, Some(Tile::new(1))),
        (a, None),
        (c, Some(Tile::new(2))),
        (c, None),
    ]);
    assert_eq!(edit.changes().len(), 2);
    assert_eq!(
        edit.changes()[0],
        Change {
            cell: a,
            before: Some(Tile::solid(6)),
            after: None
        }
    );
    assert_eq!(layer.get(a), None);
    assert_eq!(layer.get(b), Some(Tile::new(1)));
    layer.set(b, Tile::new(4));
    assert_eq!(edit.undo(&mut layer), Err(TileError::EditConflict(b)));
    assert_eq!(layer.get(a), None);
    layer.set(b, Tile::new(1));
    edit.undo(&mut layer).unwrap();
    assert_eq!(layer.get(a), Some(Tile::solid(6)));
    assert_eq!(layer.get(b), None);
    edit.redo(&mut layer).unwrap();
    assert_eq!(edit.redo(&mut layer), Err(TileError::EditConflict(a)));
    assert_eq!(layer.get(b), Some(Tile::new(1)));
    assert!(layer.paint([(b, Some(Tile::new(1)))]).is_empty());
}

#[test]
fn empty_fill_is_bounded_four_connected_and_undoable() {
    let mut layer = Layer::new("ground");
    let bounds = TileRect::new(ivec2(-2, -1), ivec2(2, 1));
    for p in [ivec2(0, -1), ivec2(0, 0), ivec2(-1, 1)] {
        layer.set(p, Tile::solid(0));
    }
    let seed = ivec2(-1, 0);
    let paint = Some(Tile::new(0));
    assert_eq!(
        layer.flood_fill(seed, paint, bounds, 4),
        Err(TileError::FillLimit(4))
    );
    assert_eq!(layer.len(), 3);
    assert_eq!(layer.get(seed), None);
    let fill = layer.flood_fill(seed, paint, bounds, 5).unwrap();
    assert_eq!(fill.changes().len(), 5);
    assert_eq!(layer.get(ivec2(0, 1)), None);
    assert_eq!(layer.get(ivec2(-3, 0)), None);
    assert!(layer.flood_fill(seed, paint, bounds, 0).unwrap().is_empty());
    assert_eq!(
        layer.flood_fill(seed, None, TileRect::EMPTY, 5),
        Err(TileError::OutsideFill(seed))
    );
    fill.undo(&mut layer).unwrap();
    assert_eq!(layer.len(), 3);
    fill.redo(&mut layer).unwrap();
    let erase = layer.flood_fill(seed, None, TileRect::ALL, 5).unwrap();
    assert_eq!(erase.changes().len(), 5);
    assert_eq!(layer.len(), 3);
}

#[test]
fn fill_does_not_wrap_at_integer_limits() {
    let mut layer = Layer::default();
    for p in [IVec2::MIN, IVec2::MAX] {
        let edit = layer
            .flood_fill(p, Some(Tile::new(2)), TileRect::around(p), 4)
            .unwrap();
        assert_eq!(edit.changes().len(), 4);
        assert_eq!(
            layer
                .neighbor_mask(p, Neighbors::Gated, |_| true)
                .count_ones(),
            3
        );
    }
    assert_eq!(layer.len(), 8);
}

#[test]
fn autotile_masks_gate_corners_and_match_variants_across_chunks() {
    let mut layer = Layer::default();
    let center = ivec2(31, -1);
    for offset in [IVec2::ZERO, IVec2::X, IVec2::Y, IVec2::ONE, IVec2::NEG_ONE] {
        layer.set(center + offset, Tile::solid(10).with_flip(Flip::DIAGONAL));
    }
    let family = |t: Tile| t.id == 10;
    assert_eq!(
        layer.neighbor_mask(center, Neighbors::Cardinal, family),
        0b0110
    );
    assert_eq!(
        layer.neighbor_mask(center, Neighbors::Eight, family),
        0b1010_0110
    );
    assert_eq!(
        layer.neighbor_mask(center, Neighbors::Gated, family),
        0b0010_0110
    );
    let mut rules = Autotile::new(10, Neighbors::Gated);
    rules.insert(0b0010_0110, 11);
    rules.insert(0b0100_1100, 12);
    let edit = rules.apply(&mut layer, TileRect::ALL);
    assert_eq!(edit.changes().len(), 2);
    assert_eq!(
        layer.get(center),
        Some(Tile::solid(11).with_flip(Flip::DIAGONAL))
    );
    assert_eq!(layer.get(center + IVec2::X).unwrap().id, 12);
    assert!(rules.apply(&mut layer, TileRect::ALL).is_empty());
    edit.undo(&mut layer).unwrap();
    assert!(layer.iter().all(|(_, t)| family(t)));
    rules.apply(&mut layer, TileRect::new(center, center));
    assert_eq!(layer.get(center).unwrap().id, 11);
    assert_eq!(layer.get(center + IVec2::X).unwrap().id, 10);
    layer.remove(center + IVec2::Y);
    rules.apply(&mut layer, TileRect::around(center));
    assert_eq!(layer.get(center).unwrap().id, 10);
}

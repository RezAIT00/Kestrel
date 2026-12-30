use glam::{UVec2, Vec2, uvec2, vec2};
use kestrel_tiles::*;

#[test]
fn all_eight_flips_invert_the_forward_corner_transform() {
    let mut results = Vec::new();
    let sheet = Sheet::new(UVec2::splat(32), UVec2::splat(32)).unwrap();
    for flags in 0..8 {
        let flip = Flip {
            horizontal: flags & 1 != 0,
            vertical: flags & 2 != 0,
            diagonal: flags & 4 != 0,
        };
        let uvs = sheet.uvs(0, flip).unwrap();
        assert!(!results.contains(&uvs));
        results.push(uvs);
        for (mut source, target) in uvs
            .into_iter()
            .zip([Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y])
        {
            if flip.diagonal {
                source = vec2(source.y, source.x);
            }
            if flip.horizontal {
                source.x = 1. - source.x;
            }
            if flip.vertical {
                source.y = 1. - source.y;
            }
            assert_eq!(source, target);
        }
    }
}

#[test]
fn padded_sheet_can_be_truncated_and_overlaps_are_rejected() {
    let sheet = Sheet::with_padding(uvec2(23, 15), uvec2(6, 6), 1, 1).unwrap();
    assert_eq!(sheet.columns(), 3);
    assert_eq!(sheet.count(), 6);
    let uv = sheet.uvs(4, Flip::NONE).unwrap();
    assert_eq!(uv[0], vec2(8., 8.) / vec2(23., 15.));
    assert_eq!(uv[2], vec2(14., 14.) / vec2(23., 15.));
    let short = sheet.with_count(4).unwrap();
    assert_eq!(short.uvs(4, Flip::NONE), None);
    let mut atlas = Atlas::default();
    atlas.insert(10, short).unwrap();
    assert_eq!(atlas.insert(5, sheet), Err(TileError::OverlappingSheets));
    assert_eq!(atlas.insert(13, short), Err(TileError::OverlappingSheets));
    atlas.insert(14, sheet).unwrap();
    assert_eq!(atlas.sheet_for(9), None);
    assert_eq!(atlas.sheet_for(13), Some((10, short)));
    assert_eq!(atlas.sheet_for(14), Some((14, sheet)));
    assert_eq!(atlas.insert(u32::MAX, sheet), Err(TileError::InvalidSheet));
    atlas
        .insert(u32::MAX, sheet.with_count(1).unwrap())
        .unwrap();
    assert_eq!(
        Sheet::new(UVec2::MAX, UVec2::ONE),
        Err(TileError::InvalidSheet)
    );
    assert_eq!(
        Sheet::new(UVec2::ONE, UVec2::ZERO),
        Err(TileError::InvalidSheet)
    );
    assert_eq!(
        Sheet::with_padding(UVec2::ONE, UVec2::ONE, u32::MAX, 0),
        Err(TileError::InvalidSheet)
    );
}

#[test]
fn atlas_animation_wraps_samples_across_sheets_and_rejects_bad_replacements() {
    let mut atlas = Atlas::new(uvec2(16, 8), UVec2::splat(8)).unwrap();
    atlas
        .insert(4, Sheet::new(UVec2::ONE, UVec2::ONE).unwrap())
        .unwrap();
    atlas
        .set_animation(0, &[Frame::new(1, 0.25), Frame::new(4, 0.75)])
        .unwrap();
    atlas.set_animation(1, &[Frame::new(0, 0.5)]).unwrap(); // no recursive lookup
    for seconds in [0., -1., f32::NAN, f32::INFINITY] {
        assert_eq!(
            atlas.set_animation(0, &[Frame::new(1, seconds)]),
            Err(TileError::InvalidAnimation)
        );
    }
    assert_eq!(
        atlas.set_animation(0, &[]),
        Err(TileError::InvalidAnimation)
    );
    assert_eq!(
        atlas.set_animation(0, &[Frame::new(3, 0.5)]),
        Err(TileError::UnknownTile(3))
    );
    let tile = Tile::new(0).with_flip(Flip::HORIZONTAL);
    for time in [0., 0.249, 1., -1., f32::NAN] {
        let sample = atlas.sample(tile, time).unwrap();
        assert_eq!((sample.frame, sample.sheet), (1, 0));
        assert_eq!(sample.uv[0], Vec2::X);
    }
    for time in [0.25, 0.999, 30.75, -0.1] {
        let sample = atlas.sample(tile, time).unwrap();
        assert_eq!((sample.frame, sample.sheet), (4, 4));
    }
    assert!(atlas.remove_animation(0));
    assert_eq!(atlas.sample(tile, 0.).unwrap().frame, 0);
    assert!(atlas.sample(Tile::new(2), 0.).is_none());
}

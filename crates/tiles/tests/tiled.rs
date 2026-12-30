#![cfg(feature = "tiled")]

use glam::{IVec2, UVec2, Vec2, Vec4, ivec2, vec2};
use kestrel_tiles::{
    Flip, Orientation, Tile, WorldRect,
    tiled::{self, ImportError},
};

#[test]
fn flagged_gids_and_empty_cells() {
    assert_eq!(tiled::decode_gid(0), None);
    assert_eq!(tiled::decode_gid(0xf000_0000), None);
    assert_eq!(tiled::decode_gid(0x1000_0001), Some(Tile::new(0)));
    assert_eq!(
        tiled::decode_gid(0xe000_0002),
        Some(Tile::new(1).with_flip(Flip {
            horizontal: true,
            vertical: true,
            diagonal: true,
        }))
    );
}

#[test]
fn finite_map_flattens_groups_and_resolves_animation() {
    let json = r##"{
        "orientation":"orthogonal","width":3,"height":1,"tilewidth":16,"tileheight":8,
        "tilesets":[
            {"firstgid":1,"image":"stone.png","imagewidth":16,"imageheight":8,"tilewidth":16,"tileheight":8},
            {"firstgid":2,"image":"water.png","imagewidth":32,"imageheight":8,"tilewidth":16,"tileheight":8,
             "columns":2,"tilecount":2,"tiles":[
                {"id":0,"properties":[{"name":"solid","type":"bool","value":true}],
                 "animation":[{"tileid":0,"duration":250},{"tileid":1,"duration":750}]}
             ]}
        ],
        "layers":[{"type":"objectgroup"},{"type":"group","offsetx":2,"offsety":3,
           "tintcolor":"#80ff0000","opacity":0.5,"layers":[
            {"type":"tilelayer","name":"water","width":3,"height":1,"opacity":0.5,
             "offsetx":1,"tintcolor":"#ffffff","data":[1,0,2147483650]},
            {"type":"group","visible":false,"layers":[
               {"type":"tilelayer","width":1,"height":1,"data":[1]}
            ]}
        ]}]
    }"##;
    let scene = tiled::from_json(json).unwrap();
    assert_eq!(scene.size, UVec2::new(3, 1));
    assert_eq!(scene.tilesets[1].image.as_deref(), Some("water.png"));
    assert_eq!(scene.map.layers.len(), 2);
    assert!(!scene.map.layers[1].visible);
    let layer = &scene.map.layers[0];
    assert_eq!(layer.name, "water");
    assert_eq!(layer.get(IVec2::X), None);
    assert_eq!(
        layer.get(ivec2(2, 0)),
        Some(Tile::solid(1).with_flip(Flip::HORIZONTAL))
    );
    assert_eq!(layer.tint, Vec4::new(1., 0., 0., 32. / 255.));
    assert_eq!(layer.offset, vec2(3., 3.));
    assert!(scene.map.solid_at(vec2(36., 4.)));
    let view = WorldRect::new(Vec2::ZERO, Vec2::splat(64.));
    let sprites: Vec<_> = scene
        .map
        .visible_sprites(view, &scene.atlas, 0.25)
        .collect();
    assert_eq!(sprites.len(), 2);
    assert_eq!(sprites[1].sample.sheet, 1);
    assert_eq!(sprites[1].sample.frame, 2);
    assert_eq!(sprites[1].sample.uv[0], Vec2::X);
}

#[test]
fn negative_infinite_chunks_can_use_external_json_tilesets() {
    let json = r#"{
        "infinite":true,"width":8,"height":5,"orientation":"isometric","tilewidth":32,"tileheight":16,
        "tilesets":[{"firstgid":1,"source":"art/tree.tsj"}],
        "layers":[{"type":"tilelayer","encoding":"csv","compression":"",
            "properties":[{"name":"solid","value":true}],
            "chunks":[{"x":-33,"y":-1,"width":2,"height":1,"data":[1,1]},
                      {"x":31,"y":45,"width":1,"height":1,"data":[0]}]}]
    }"#;
    let unloaded = tiled::from_json(json).unwrap();
    assert!(unloaded.atlas.sheet_for(0).is_none());
    assert_eq!(unloaded.tilesets[0].source.as_deref(), Some("art/tree.tsj"));
    let scene = tiled::from_json_with(json, |path| {
        assert_eq!(path, "art/tree.tsj");
        Some(r#"{"tilewidth":32,"tileheight":16,"imagewidth":32,"imageheight":16,"image":"tree.png"}"#)
    }).unwrap();
    assert!(scene.infinite);
    assert_eq!(scene.map.grid.orientation(), Orientation::Isometric);
    assert_eq!(scene.map.grid.origin(), vec2(80., 0.));
    assert_eq!(scene.tilesets[0].image.as_deref(), Some("tree.png"));
    assert!(scene.atlas.sheet_for(0).is_some());
    let layer = &scene.map.layers[0];
    assert_eq!(layer.chunk_count(), 2);
    assert_eq!(layer.len(), 2);
    assert_eq!(layer.get(ivec2(-32, -1)), Some(Tile::solid(0)));
}

#[test]
fn malformed_maps_fail_without_unbounded_extent_allocation() {
    let valid = r#"{"orientation":"orthogonal","tilewidth":1,"tileheight":1,"width":2,"height":1,
        "layers":[{"type":"tilelayer","width":2,"height":1,"data":[0,1]}]}"#;
    assert!(matches!(tiled::from_json("{"), Err(ImportError::Json(_))));
    assert!(matches!(
        tiled::from_json(&valid.replace("[0,1]", "[0]")),
        Err(ImportError::Length {
            expected: 2,
            actual: 1
        })
    ));
    for malformed in [
        valid.replace("orthogonal", "hexagonal"),
        valid.replace("[0,1]", "[0,-1]"),
        valid.replace("[0,1]", "[0,4294967296]"),
        valid.replace("[0,1]", "[0,1.5]"),
        valid.replace(r#""width":2"#, r#""width":4294967295"#),
        valid.replace(r#""data""#, r#""x":2147483647,"data""#),
        valid.replace(r#""data""#, r#""compression":"zlib","data""#),
        valid.replace(r#""data""#, r#""encoding":"base64","data""#),
        valid.replace(r#""data""#, r##""tintcolor":"#00zzff","data""##),
        valid.replace(r#""data""#, r#""opacity":1.1,"data""#),
        valid.replace(r#""tilewidth":1"#, r#""tilewidth":0"#),
    ] {
        assert!(
            tiled::from_json(&malformed).is_err(),
            "accepted {malformed}"
        );
    }
}

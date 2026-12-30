use glam::{IVec2, UVec2, Vec2, Vec3};
use kestrel_geometry::{Mesh, Vertex};
use kestrel_terrain::{
    Brush, Generator, HeightField, Instance, MeshOptions, Preset, Scatter, TerrainError,
};
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

fn edge(mesh: &Mesh, axis: usize, value: f32) -> Vec<Vertex> {
    let mut vertices: Vec<_> = mesh
        .vertices
        .iter()
        .copied()
        .filter(|v| v.position[axis] == value)
        .collect();
    vertices.sort_by(|a, b| a.position[2 - axis].total_cmp(&b.position[2 - axis]));
    vertices
}

#[test]
fn streamed_lods_share_all_border_attributes_at_fractional_spacing() {
    let world = Generator::new(0xa86b, Preset::Alpine);
    let options = world.preset.mesh_options();
    let coord = IVec2::new(-7, 5);
    let base = world.chunk_mesh(coord, 23, 0.37, options).unwrap();
    for (axis, offset) in [(0, IVec2::X), (2, IVec2::Y)] {
        let seam = base
            .vertices
            .iter()
            .map(|v| v.position[axis])
            .fold(f32::NEG_INFINITY, f32::max);
        let expected = edge(&base, axis, seam);
        assert_eq!(expected.len(), 24);
        for lod in [0, 1, 2, 3, 5, 23] {
            let neighbor = world
                .chunk_mesh(coord + offset, 23, 0.37, MeshOptions { lod, ..options })
                .unwrap();
            assert_eq!(
                edge(&neighbor, axis, seam),
                expected,
                "axis {axis}, level {lod}"
            );
            if lod > 0 {
                assert!(neighbor.indices.len() < base.indices.len());
            }
        }
    }
}

#[test]
fn partitioned_field_covers_each_cell_once_after_editing() {
    let mut field =
        HeightField::from_fn(UVec2::new(20, 11), Vec2::ZERO, 1.0, |p| p.x - 0.7 * p.y).unwrap();
    field
        .apply_brush(Vec2::new(8.0, 3.0), 4.0, Brush::Raise(2.0))
        .unwrap();
    let chunks: Vec<_> = field.chunks(8).unwrap().collect();
    assert_eq!(chunks.len(), 6);
    assert_eq!(chunks.last().unwrap().cells, UVec2::new(3, 2));
    let mut coverage = [0; 19 * 10];
    for chunk in &chunks {
        for z in chunk.start.y..chunk.start.y + chunk.cells.y {
            for x in chunk.start.x..chunk.start.x + chunk.cells.x {
                coverage[(z * 19 + x) as usize] += 1;
            }
        }
    }
    assert!(coverage.iter().all(|&count| count == 1));
    let first = field.chunk_mesh(chunks[0], Default::default()).unwrap();
    let second = field
        .chunk_mesh(
            chunks[1],
            MeshOptions {
                lod: 3,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edge(&first, 0, 8.0), edge(&second, 0, 8.0));
}

#[test]
fn lod_surfaces_have_no_holes_degenerates_or_t_junctions() {
    for size in [
        UVec2::splat(2),
        UVec2::new(2, 19),
        UVec2::new(5, 2),
        UVec2::new(18, 12),
        UVec2::splat(33),
    ] {
        let field = HeightField::from_fn(size, Vec2::ZERO, 1.0, |p| p.x.sin() + p.y.cos()).unwrap();
        for lod in [0, 1, 2, 3, 4, 5, 23] {
            let mesh = field
                .mesh(MeshOptions {
                    lod,
                    ..Default::default()
                })
                .unwrap();
            mesh.validate().unwrap();
            let mut edges = HashMap::new();
            let pos = |i: u32| mesh.vertices[i as usize].position;
            let mut area = 0.0;
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]];
                let up = (pos(b) - pos(a)).cross(pos(c) - pos(a)).y;
                assert!(up > 0.0);
                area += up * 0.5;
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    *edges.entry((i.min(j), i.max(j))).or_insert(0u8) += 1;
                }
            }
            assert_eq!(area, ((size.x - 1) * (size.y - 1)) as f32);
            let mut boundary = 0;
            for ((i, j), n) in edges {
                assert!(n == 1 || n == 2);
                if n == 1 {
                    boundary += 1;
                    let a = pos(i);
                    let b = pos(j);
                    let on_x = a.x == b.x && (a.x == 0.0 || a.x == field.max().x);
                    let on_z = a.z == b.z && (a.z == 0.0 || a.z == field.max().y);
                    assert!(on_x || on_z);
                    assert_eq!((a.x - b.x).abs() + (a.z - b.z).abs(), 1.0);
                }
            }
            assert_eq!(boundary, 2 * (size.x + size.y - 2));
        }
    }
}

#[test]
fn skirts_are_outward_facing_and_extend_exactly_the_requested_depth() {
    let field =
        HeightField::from_fn(UVec2::new(8, 4), Vec2::splat(-2.0), 1.0, |p| p.x + p.y).unwrap();
    let options = MeshOptions {
        lod: 2,
        ..Default::default()
    };
    let base = field.mesh(options).unwrap();
    let mesh = field
        .mesh(MeshOptions {
            skirt_depth: 2.25,
            ..options
        })
        .unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.indices.len(), base.indices.len() + 20 * 6);
    assert_eq!(mesh.vertices[..base.vertices.len()], base.vertices);
    for pair in mesh.vertices[base.vertices.len()..].chunks_exact(2) {
        assert_eq!(pair[0].position - pair[1].position, Vec3::Y * 2.25);
    }
    for tri in mesh.indices[base.indices.len()..].chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
        let outward = (b.position - a.position)
            .cross(c.position - a.position)
            .normalize();
        assert!(outward.abs_diff_eq(a.normal, 1e-5));
        assert_eq!(outward.y, 0.0);
        assert!(outward.dot(a.position - Vec3::new(1.5, 0.0, -0.5)) > 0.0);
    }
}

fn ordered(mut instances: Vec<Instance>) -> Vec<Instance> {
    instances.sort_by(|a, b| {
        a.position
            .x
            .total_cmp(&b.position.x)
            .then(a.position.z.total_cmp(&b.position.z))
    });
    instances
}

#[test]
fn scatter_is_reproducible_and_chunk_order_independent() {
    let field = Generator::new(56, Preset::Meadow)
        .generate(UVec2::new(52, 35), Vec2::splat(-10.0), 0.55)
        .unwrap();
    let options = Scatter {
        seed: 55,
        spacing: 1.15,
        min_height: 0.0,
        max_height: 6.0,
        max_slope: 0.7,
        ..Default::default()
    };
    let expected = ordered(field.scatter(options).unwrap());
    assert!(expected.len() > 25);
    let mut chunks: Vec<_> = field.chunks(11).unwrap().collect();
    chunks.reverse();
    let scattered: Vec<_> = chunks
        .into_iter()
        .flat_map(|chunk| field.scatter_chunk(chunk, options).unwrap())
        .collect();
    assert_eq!(ordered(scattered), expected);
    let mut prev = None;
    for instance in expected {
        assert_ne!(prev, Some(instance.position));
        prev = Some(instance.position);
        let p = Vec2::new(instance.position.x, instance.position.z);
        assert!(p.cmpge(field.origin()).all() && p.cmplt(field.max()).all());
        let sample = field.sample(p).unwrap();
        assert_eq!(sample.height, instance.position.y);
        assert_eq!(sample.normal, instance.normal);
        assert!(sample.slope() <= options.max_slope);
        assert!((options.min_height..=options.max_height).contains(&sample.height));
        assert!((options.min_scale..=options.max_scale).contains(&instance.scale));
    }
}

#[test]
fn scatter_rejects_invalid_and_overlarge_candidate_sets() {
    let field = HeightField::from_fn(UVec2::splat(4), Vec2::ZERO, 1.0, |_| 3.0).unwrap();
    let options = Scatter {
        probability: 1.0,
        spacing: 1.0,
        max_slope: FRAC_PI_2,
        ..Default::default()
    };
    assert_eq!(field.scatter(options).unwrap().len(), 9);
    assert!(
        field
            .scatter(Scatter {
                probability: 0.0,
                ..options
            })
            .unwrap()
            .is_empty()
    );
    assert!(
        field
            .scatter(Scatter {
                min_height: 4.0,
                ..options
            })
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        field.scatter(Scatter {
            spacing: 0.0,
            ..options
        }),
        Err(TerrainError::InvalidScatter)
    );
    assert_eq!(
        field.scatter(Scatter {
            spacing: 0.0001,
            ..options
        }),
        Err(TerrainError::TooLarge)
    );
    assert_eq!(
        field.scatter(Scatter {
            max_slope: f32::NAN,
            ..options
        }),
        Err(TerrainError::InvalidScatter)
    );
}

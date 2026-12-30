use glam::{IVec2, UVec2, Vec2, Vec3, Vec4};
use kestrel_geometry::{Bvh, Ray};
use kestrel_terrain::{
    Brush, Chunk, Generator, HeightField, MeshOptions, Noise, Preset, TerrainError,
};
use std::f32::consts::FRAC_PI_2;

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} != {b}");
}

#[test]
fn seed_and_noise_ranges_hold_across_negative_coordinates() {
    let noise = Noise::new(0x3993_cdef_f040_aabb);
    let mut range = (1.0f32, -1.0f32);
    for i in -200..200 {
        let p = Vec2::new(i as f32 * 0.136, -2.43);
        let n = noise.sample(p);
        assert!((-1.0..=1.0).contains(&n));
        assert_eq!(n, Noise::new(noise.seed).sample(p));
        assert!((-1.0..=1.0).contains(&noise.fbm(p, 12)));
        assert!((0.0..=1.0).contains(&noise.ridged(p, 6)));
        range = (range.0.min(n), range.1.max(n));
    }
    assert!(range.0 < -0.3 && range.1 > 0.3);
    let p = Vec2::new(-1.0, 0.3);
    assert_ne!(noise.fbm(p, 5), Noise::new(1).fbm(p, 5));
    close(
        noise.sample(p - Vec2::X * 1e-6),
        noise.sample(p + Vec2::X * 1e-6),
    );
    assert_eq!(noise.fbm(p, 0), 0.0);
    assert_eq!(noise.fbm(p, 255), noise.fbm(p, 16));
    assert_eq!(noise.sample(Vec2::NAN), 0.0);
}

#[test]
fn landscapes_are_reproducible_and_color_varies_with_height_and_slope() {
    for preset in [
        Preset::Meadow,
        Preset::Alpine,
        Preset::Archipelago,
        Preset::Badlands,
    ] {
        let world = Generator::new(42, preset);
        let generate = |g: Generator| {
            g.generate(UVec2::splat(33), Vec2::splat(-32.0), 2.0)
                .unwrap()
        };
        let field = generate(world);
        assert_eq!(field, generate(world));
        assert_ne!(field, generate(Generator::new(43, preset)));
        let (min, max) = field.height_range();
        assert!(max - min > 3.0);
        let mesh = field.mesh(preset.mesh_options()).unwrap();
        mesh.validate().unwrap();
        assert_eq!(mesh.vertices.len(), 33 * 33);
        for vertex in mesh.vertices {
            assert!(vertex.color.cmpge(Vec4::ZERO).all() && vertex.color.cmple(Vec4::ONE).all());
            close(vertex.color.w, 1.0);
            close(vertex.normal.length(), 1.0);
            close(vertex.tangent.truncate().dot(vertex.normal), 0.0);
            close(vertex.tangent.truncate().length(), 1.0);
            assert_eq!(vertex.tangent.w, -1.0);
        }
        let palette = preset.palette();
        let high = Vec3::Y * 40.0;
        let upper = palette.color(high, Vec3::Y);
        assert_ne!(upper, palette.color(-high, Vec3::Y));
        assert_ne!(upper, palette.color(high, Vec3::X));
    }
}

#[test]
fn validates_grid_shape_transform_and_samples_before_use() {
    let size = UVec2::splat(2);
    assert_eq!(
        HeightField::new(size, Vec2::ZERO, 1.0, vec![0.0; 3]),
        Err(TerrainError::InvalidDimensions)
    );
    assert_eq!(
        HeightField::new(size, Vec2::ZERO, 1.0, vec![f32::NAN; 4]),
        Err(TerrainError::InvalidHeight)
    );
    assert_eq!(
        HeightField::from_fn(UVec2::MAX, Vec2::ZERO, 1.0, |_| unreachable!()),
        Err(TerrainError::TooLarge)
    );
    assert_eq!(
        HeightField::from_fn(UVec2::ONE, Vec2::ZERO, 1.0, |_| unreachable!()),
        Err(TerrainError::InvalidDimensions)
    );
    for spacing in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e-12] {
        assert_eq!(
            HeightField::from_fn(size, Vec2::ZERO, spacing, |_| unreachable!()),
            Err(TerrainError::InvalidTransform)
        );
    }
    for origin in [Vec2::splat(1e10), Vec2::NAN] {
        assert_eq!(
            HeightField::from_fn(size, origin, 1.0, |_| unreachable!()),
            Err(TerrainError::InvalidTransform)
        );
    }
    let mut field = HeightField::from_fn(size, Vec2::ZERO, 1.0, |_| 0.0).unwrap();
    assert_eq!(field.get(UVec2::MAX), None);
    assert_eq!(field.set(UVec2::MAX, 1.0), Err(TerrainError::OutOfBounds));
    assert_eq!(
        field.set(UVec2::ZERO, f32::NEG_INFINITY),
        Err(TerrainError::InvalidHeight)
    );
    assert!(field.chunks(0).is_err());
    for chunk in [
        Chunk {
            start: UVec2::MAX,
            cells: size,
        },
        Chunk {
            start: UVec2::ZERO,
            cells: UVec2::MAX,
        },
        Chunk {
            start: size,
            cells: UVec2::ZERO,
        },
    ] {
        assert_eq!(
            field.chunk_mesh(chunk, Default::default()),
            Err(TerrainError::OutOfBounds)
        );
    }
    assert!(Generator::default().tile(IVec2::MAX, 64, 1.0).is_err());
    assert!(
        Generator::default()
            .tile(IVec2::ZERO, u32::MAX, 1.0)
            .is_err()
    );
    for mut options in [
        MeshOptions {
            lod: 24,
            ..Default::default()
        },
        MeshOptions {
            skirt_depth: -1.0,
            ..Default::default()
        },
        MeshOptions {
            uv_scale: f32::NAN,
            ..Default::default()
        },
    ] {
        assert_eq!(field.mesh(options), Err(TerrainError::InvalidMeshOptions));
        options.palette.cliff = Vec4::splat(2.0);
        assert_eq!(field.mesh(options), Err(TerrainError::InvalidColor));
    }
}

#[test]
fn interpolation_matches_triangle_diagonal_and_closed_edges() {
    let field = HeightField::new(
        UVec2::splat(2),
        Vec2::new(-2.0, 1.0),
        2.0,
        vec![0.0, 0.0, 0.0, 8.0],
    )
    .unwrap();
    assert_eq!(field.height_at(Vec2::new(-1.0, 2.0)), Some(0.0));
    assert_eq!(field.height_at(Vec2::new(-0.5, 2.5)), Some(4.0));
    assert_eq!(field.height_at(field.max()), Some(8.0));
    assert_eq!(field.height_at(field.origin()), Some(0.0));
    assert!(field.sample(field.max() + Vec2::X * 0.001).is_none());
    assert!(field.sample(Vec2::NAN).is_none());
    let slope = HeightField::from_fn(UVec2::new(4, 7), Vec2::splat(-3.0), 0.7, |p| {
        2.0 * p.x - p.y
    })
    .unwrap();
    let normal = Vec3::new(-2.0, 1.0, 1.0).normalize();
    for p in [slope.origin(), slope.max(), Vec2::new(-2.2, -1.8)] {
        let sample = slope.sample(p).unwrap();
        close(sample.height, 2.0 * p.x - p.y);
        assert!(sample.normal.abs_diff_eq(normal, 1e-5));
        close(sample.slope(), normal.y.acos());
    }
}

#[test]
fn brushes_clip_to_the_field_and_smooth_from_a_snapshot() {
    let mut field = HeightField::from_fn(UVec2::splat(5), Vec2::splat(-2.0), 1.0, |_| 0.0).unwrap();
    assert_eq!(field.apply_brush(Vec2::ZERO, 2.0, Brush::Raise(4.0)), Ok(9));
    assert_eq!(field.height_at(Vec2::ZERO), Some(4.0));
    assert_eq!(field.height_at(Vec2::X), Some(2.0));
    assert_eq!(field.height_at(Vec2::X * 2.0), Some(0.0));
    field
        .apply_brush(
            Vec2::ZERO,
            1.0,
            Brush::Flatten {
                height: 0.0,
                strength: 0.25,
            },
        )
        .unwrap();
    assert_eq!(field.height_at(Vec2::ZERO), Some(3.0));
    field
        .apply_brush(Vec2::ZERO, 4.0, Brush::Smooth(1.0))
        .unwrap();
    for x in 0..5 {
        for z in 0..5 {
            assert_eq!(
                field.get(UVec2::new(x, z)),
                field.get(UVec2::new(4 - x, 4 - z))
            );
        }
    }
    assert_eq!(
        field.apply_brush(Vec2::splat(50.0), 1.0, Brush::Raise(-2.0)),
        Ok(0)
    );
    assert_eq!(
        field.apply_brush(field.origin(), 1.0, Brush::Raise(-1.0)),
        Ok(1)
    );
    field.set(UVec2::splat(3), 1e12).unwrap();
    let before = field.clone();
    assert_eq!(
        field.apply_brush(Vec2::ZERO, 4.0, Brush::Raise(1e12)),
        Err(TerrainError::InvalidHeight)
    );
    assert!(
        field
            .apply_brush(Vec2::ZERO, 1.0, Brush::Smooth(-1.0))
            .is_err()
    );
    assert!(
        field
            .apply_brush(Vec2::ZERO, f32::NAN, Brush::Raise(2.0))
            .is_err()
    );
    assert_eq!(field, before);
}

#[test]
fn thermal_erosion_conserves_mass_and_respects_talus() {
    let mut field = HeightField::from_fn(UVec2::splat(9), Vec2::ZERO, 1.0, |_| 2.0).unwrap();
    field.set(UVec2::splat(4), 20.0).unwrap();
    let original = field.clone();
    assert!(field.erode(1, FRAC_PI_2, 1.0).is_err());
    assert!(field.erode(1, 0.0, 1.1).is_err());
    field.erode(1, 1.52, 1.0).unwrap();
    assert_eq!(field, original);
    field.erode(12, 0.2, 1.0).unwrap();
    assert!(field.height_range().1 < 10.0 && field.height_range().0 >= 2.0);
    let mass = |field: &HeightField| field.heights().iter().map(|&h| h as f64).sum::<f64>();
    assert!((mass(&field) - mass(&original)).abs() < 1e-4);
}

#[test]
fn raycast_covers_multiple_crossings_contacts_and_distance_bounds() {
    let field =
        HeightField::new(UVec2::splat(2), Vec2::ZERO, 1.0, vec![0.0, 2.0, 2.0, 0.0]).unwrap();
    let origin = Vec3::new(-1.0, 1.0, -1.0);
    let dir = Vec3::new(3.0, 0.0, 3.0);
    let hit = field.raycast(origin, dir, 10.0).unwrap();
    assert!(hit.position.abs_diff_eq(Vec3::new(0.25, 1.0, 0.25), 1e-5));
    close(hit.distance, 1.25 * 2f32.sqrt());
    assert!(
        hit.normal
            .abs_diff_eq(Vec3::new(-2.0, 1.0, -2.0).normalize(), 1e-5)
    );
    assert!(field.raycast(origin, dir, 1.76).is_none());
    let top = Vec3::new(1.0, 8.0, 1.0);
    assert_eq!(field.raycast(top, Vec3::NEG_Y, 8.0).unwrap().distance, 8.0);
    assert_eq!(
        field
            .raycast(top - Vec3::Y * 9.0, Vec3::Y, 1.0)
            .unwrap()
            .distance,
        1.0
    );
    assert_eq!(
        field.raycast(Vec3::ZERO, Vec3::Y, 0.0).unwrap().distance,
        0.0
    );
    assert!(field.raycast(origin, Vec3::ZERO, 1.0).is_none());
    assert!(field.raycast(origin, Vec3::X, f32::NAN).is_none());
    assert!(field.raycast(origin, Vec3::NEG_Y, 20.0).is_none());
    let flat = HeightField::from_fn(UVec2::splat(5), Vec2::ZERO, 1.0, |_| 0.0).unwrap();
    assert_eq!(
        flat.raycast(Vec3::NEG_X, Vec3::X, 1.0).unwrap().distance,
        1.0
    );
}

#[test]
fn rays_touching_a_diagonal_crest_return_the_grazing_contact() {
    let field =
        HeightField::new(UVec2::splat(2), Vec2::ZERO, 1.0, vec![0.0, 2.0, 2.0, 0.0]).unwrap();
    for x in 1..16 {
        for z in 1..16 {
            let dir = Vec3::new(x as f32, 0.0, z as f32);
            let origin = Vec3::new(-dir.x, 2.0, -dir.z);
            let hit = field.raycast(origin, dir, 100.0);
            assert!(hit.is_some(), "direction {dir}");
            let p = hit.unwrap().position;
            close(p.x + p.z, 1.0);
        }
    }
}

#[test]
fn grid_raycast_agrees_with_geometry_bvh_for_oblique_rays() {
    let field = Generator::new(67, Preset::Badlands)
        .generate(UVec2::new(38, 27), Vec2::new(-10.0, -6.0), 0.73)
        .unwrap();
    let mesh = field.mesh(Preset::Badlands.mesh_options()).unwrap();
    let bvh = Bvh::build(&mesh).unwrap();
    let mut hits = 0;
    for i in 0..240 {
        let t = i as f32 * 0.422;
        let origin = Vec3::new(t.cos() * 20.0, 23.0, t.sin() * 16.0);
        let target = Vec3::new((t * 5.5).cos() * 11.0, 6.0, (t * 4.1).sin() * 8.0);
        let ray = Ray::new(origin, target - origin).unwrap();
        let actual = field.raycast(origin, target - origin, 80.0);
        let expected = bvh.cast(ray, 80.0);
        assert_eq!(actual.is_some(), expected.is_some(), "ray {i}");
        if let (Some(a), Some(b)) = (actual, expected) {
            hits += 1;
            close(a.distance, b.distance);
            close(
                a.position.y,
                field
                    .height_at(Vec2::new(a.position.x, a.position.z))
                    .unwrap(),
            );
        }
    }
    assert!(hits > 70);
}

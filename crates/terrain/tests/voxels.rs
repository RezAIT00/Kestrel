use glam::{IVec3, UVec3, Vec3, Vec4};
use kestrel_geometry::{Bvh, Ray};
use kestrel_terrain::{TerrainError, VoxelGrid};

const PALETTE: [Vec4; 3] = [Vec4::ZERO, Vec4::ONE, Vec4::new(0.8, 0.1, 0.2, 1.0)];

#[test]
fn solid_volume_merges_to_six_outward_quads() {
    let mut grid = VoxelGrid::new(UVec3::new(3, 7, 5), Vec3::splat(-1.0), 0.5).unwrap();
    assert!(grid.greedy_mesh(&[]).unwrap().vertices.is_empty());
    grid.materials_mut().fill(1);
    let mesh = grid.greedy_mesh(&PALETTE).unwrap();
    mesh.validate().unwrap();
    assert_eq!((mesh.vertices.len(), mesh.indices.len()), (24, 36));
    let mut area = 0.0;
    let center = grid.origin() + 0.5 * grid.size().as_vec3() * grid.voxel_size();
    for tri in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
        let cross = (b.position - a.position).cross(c.position - a.position);
        assert!(cross.normalize().abs_diff_eq(a.normal, 1e-6));
        assert!(cross.dot(a.position - center) > 0.0);
        assert_eq!(a.color, PALETTE[1]);
        assert_eq!(a.normal.dot(a.tangent.truncate()), 0.0);
        area += cross.length() * 0.5;
    }
    assert_eq!(area, 2.0 * (3.0 * 7.0 + 7.0 * 5.0 + 3.0 * 5.0) * 0.25);
}

#[test]
fn materials_split_faces_and_solid_neighbors_cull_shared_borders() {
    let mut grid = VoxelGrid::new(UVec3::new(2, 1, 1), Vec3::ZERO, 1.0).unwrap();
    grid.set(UVec3::ZERO, 1).unwrap();
    grid.set(UVec3::X, 2).unwrap();
    let mesh = grid.greedy_mesh(&PALETTE).unwrap();
    assert_eq!(mesh.indices.len(), 10 * 6);
    assert_eq!(
        mesh.vertices
            .iter()
            .filter(|v| v.color == PALETTE[2])
            .count(),
        5 * 4
    );
    let joined = grid
        .greedy_mesh_with_neighbors(&PALETTE, |p| p.x == 2 || p.z == -1)
        .unwrap();
    assert_eq!(joined.indices.len(), 7 * 6);
    assert!(
        joined
            .vertices
            .iter()
            .all(|v| v.normal != Vec3::X && v.normal != Vec3::NEG_Z)
    );
    assert_eq!(
        grid.greedy_mesh(&PALETTE[..2]),
        Err(TerrainError::MissingMaterial(2))
    );
    assert_eq!(
        grid.greedy_mesh(&[Vec4::ZERO, Vec4::NAN, Vec4::ONE]),
        Err(TerrainError::InvalidColor)
    );
}

fn patterned() -> VoxelGrid {
    let mut grid = VoxelGrid::new(UVec3::new(7, 6, 5), Vec3::splat(-3.0), 1.0).unwrap();
    for (i, id) in grid.materials_mut().iter_mut().enumerate() {
        *id = ((i * 1597 + i * i * 17) % 13 % 3) as u8;
    }
    grid
}

#[test]
fn greedy_rectangles_cover_every_exposed_unit_face_once() {
    let grid = patterned();
    let mesh = grid.greedy_mesh(&PALETTE).unwrap();
    mesh.validate().unwrap();
    let mut faces = std::collections::HashSet::new();
    for quad in mesh.vertices.chunks_exact(4) {
        let [a, b, c, d] = [quad[0], quad[1], quad[2], quad[3]];
        let u = (b.position - a.position).normalize();
        let v = (d.position - a.position).normalize();
        assert_eq!(a.normal.cross(a.tangent.truncate()) * a.tangent.w, v);
        for y in 0..c.uv.y as u32 {
            for x in 0..c.uv.x as u32 {
                let center = a.position + u * (x as f32 + 0.5) + v * (y as f32 + 0.5);
                let cell = (center - grid.origin() - a.normal * 0.5).floor().as_uvec3();
                let neighbor = (cell.as_ivec3() + a.normal.as_ivec3()).as_uvec3();
                let id = grid.get(cell).unwrap();
                assert_ne!(id, 0);
                assert_eq!(a.color, PALETTE[id as usize]);
                assert_eq!(grid.get(neighbor).unwrap_or(0), 0);
                assert!(faces.insert((cell, a.normal.as_ivec3())));
            }
        }
    }
    for z in 0..grid.size().z {
        for y in 0..grid.size().y {
            for x in 0..grid.size().x {
                let cell = UVec3::new(x, y, z);
                if grid.get(cell) == Some(0) {
                    continue;
                }
                for n in [
                    IVec3::X,
                    IVec3::Y,
                    IVec3::Z,
                    IVec3::NEG_X,
                    IVec3::NEG_Y,
                    IVec3::NEG_Z,
                ] {
                    let neighbor = (cell.as_ivec3() + n).as_uvec3();
                    if grid.get(neighbor).unwrap_or(0) == 0 {
                        assert!(faces.remove(&(cell, n)));
                    }
                }
            }
        }
    }
    assert!(faces.is_empty());
}

#[test]
fn axial_hits_support_inside_origins_negative_rays_and_max_distance() {
    let mut grid = VoxelGrid::new(UVec3::new(4, 2, 2), Vec3::new(-2.0, 3.0, -4.0), 0.5).unwrap();
    let cell = UVec3::new(1, 1, 0);
    grid.set(cell, 2).unwrap();
    let origin = Vec3::new(1.0, 3.75, -3.75);
    assert!(grid.raycast(origin, Vec3::NEG_X, 1.999).is_none());
    let hit = grid.raycast(origin, Vec3::NEG_X * 4.0, 2.0).unwrap();
    assert_eq!(hit.distance, 2.0);
    assert_eq!(hit.normal, IVec3::X);
    assert_eq!(hit.position, Vec3::new(-1.0, 3.75, -3.75));
    assert_eq!(hit.cell, cell);
    assert_eq!(hit.material, 2);
    let inside = grid
        .raycast(hit.position - Vec3::X * 0.25, Vec3::Y, 0.0)
        .unwrap();
    assert_eq!(inside.distance, 0.0);
    assert_eq!(inside.normal, IVec3::ZERO);
    assert_eq!(
        grid.raycast(hit.position, Vec3::NEG_X, 0.0).unwrap().cell,
        cell
    );
    assert!(grid.raycast(hit.position, Vec3::X, 10.0).is_none());
    assert!(
        grid.raycast(origin + Vec3::Y * 0.25, Vec3::NEG_X, 10.0)
            .is_none()
    );
}

#[test]
fn tied_corner_crossings_skip_grazed_cells() {
    let mut grid = VoxelGrid::new(UVec3::splat(4), Vec3::ZERO, 1.0).unwrap();
    grid.set(UVec3::X, 1).unwrap();
    grid.set(UVec3::splat(2), 2).unwrap();
    let steps: Vec<_> = grid.traverse(Vec3::NEG_ONE, Vec3::ONE, 20.0).collect();
    assert_eq!(steps.len(), 4);
    for (i, step) in steps.iter().enumerate() {
        assert_eq!(step.cell, UVec3::splat(i as u32));
        assert_eq!(step.normal, IVec3::NEG_X);
        assert!((step.exit_distance - step.distance - 3f32.sqrt()).abs() < 1e-5);
    }
    let hit = grid.raycast(Vec3::NEG_ONE, Vec3::ONE, 20.0).unwrap();
    assert_eq!(hit.material, 2);
    assert!(hit.position.abs_diff_eq(Vec3::splat(2.0), 1e-5));
    assert_eq!(
        grid.traverse(Vec3::new(-1.0, 1.0, 0.5), Vec3::new(1.0, -1.0, 0.0), 10.0)
            .count(),
        0
    );
}

#[test]
fn oblique_entries_on_internal_planes_skip_zero_length_contacts() {
    let grid = VoxelGrid::new(UVec3::splat(16), Vec3::ZERO, 1.0).unwrap();
    for x in 1..16 {
        for y in 1..16 {
            let origin = Vec3::new(-(x as f32), 0.0, 0.25);
            let dir = Vec3::new(x as f32, y as f32, 0.0);
            let first = grid.traverse(origin, dir, 100.0).next().unwrap();
            assert_eq!(first.cell, UVec3::new(0, y, 0), "entry at {x}, {y}");
            let origin = Vec3::new(-(x as f32), 16.0, 0.25);
            let dir = Vec3::new(x as f32, -(y as f32), 0.0);
            let first = grid.traverse(origin, dir, 100.0).next().unwrap();
            assert_eq!(
                first.cell,
                UVec3::new(0, 15 - y, 0),
                "negative entry at {x}, {y}"
            );
        }
    }
}

#[test]
fn traversal_matches_greedy_mesh_intersections() {
    let grid = patterned();
    let mesh = grid.greedy_mesh(&PALETTE).unwrap();
    let bvh = Bvh::build(&mesh).unwrap();
    let mut hits = 0;
    for i in 0..300 {
        let t = i as f32 * 0.2567;
        let origin = Vec3::new(12.0 * t.cos(), 8.0 * (0.1 + t).sin(), 10.0 * t.sin());
        let target = Vec3::new(3.6 * (3.2 * t).sin(), 2.9 * (4.7 * t).cos(), 2.5 * t.cos());
        let ray = Ray::new(origin, target - origin).unwrap();
        let expected = bvh.cast(ray, 30.0);
        let actual = grid.raycast(origin, target - origin, 30.0);
        assert_eq!(expected.is_some(), actual.is_some(), "ray {i}");
        if let (Some(a), Some(b)) = (actual, expected) {
            assert!((a.distance - b.distance).abs() < 1e-4);
            let vertex = mesh.vertices[mesh.indices[b.triangle as usize * 3] as usize];
            assert_eq!(a.normal.as_vec3(), vertex.normal);
            assert_eq!(PALETTE[a.material as usize], vertex.color);
            hits += 1;
        }
    }
    assert!(hits > 150);
}

#[test]
fn malformed_voxel_inputs_and_rays_are_safe() {
    assert_eq!(
        VoxelGrid::new(UVec3::ZERO, Vec3::ZERO, 1.0),
        Err(TerrainError::InvalidDimensions)
    );
    assert_eq!(
        VoxelGrid::new(UVec3::MAX, Vec3::ZERO, 1.0),
        Err(TerrainError::TooLarge)
    );
    assert_eq!(
        VoxelGrid::new(UVec3::ONE, Vec3::ZERO, -1.0),
        Err(TerrainError::InvalidTransform)
    );
    let mut grid = VoxelGrid::new(UVec3::ONE, Vec3::ZERO, 1.0).unwrap();
    assert_eq!(grid.get(UVec3::MAX), None);
    assert_eq!(grid.set(UVec3::X, 1), Err(TerrainError::OutOfBounds));
    for (direction, distance) in [
        (Vec3::NAN, 1.0),
        (Vec3::ZERO, 1.0),
        (Vec3::ONE, -1.0),
        (Vec3::X, f32::INFINITY),
    ] {
        assert_eq!(grid.traverse(Vec3::ZERO, direction, distance).count(), 0);
    }
}

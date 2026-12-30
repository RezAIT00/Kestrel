# Kestrel terrain

Headless world generation and editing in metres, with Y up. Terrain and voxel meshes use
`kestrel_geometry::Mesh` with counterclockwise triangles, normals, UVs, tangents, and straight RGBA colors.

```rust
use glam::{UVec2, Vec2, Vec3};
use kestrel_terrain::{Brush, Generator, Preset, Scatter, TerrainError};

let world = Generator::new(42, Preset::Alpine);
let mut field = world.generate(UVec2::splat(129), Vec2::splat(-64.0), 1.0)?;
field.apply_brush(Vec2::ZERO, 6.0, Brush::Flatten { height: 4.0, strength: 1.0 })?;
field.erode(2, 0.65, 0.4)?;
let ground = field.raycast(Vec3::Y * 100.0, Vec3::NEG_Y, 120.0).unwrap();
let trees = field.scatter(Scatter { seed: 7, ..Default::default() })?;
let mut options = world.preset.mesh_options();
options.lod = 1;
for chunk in field.chunks(32)? {
    let mesh = field.chunk_mesh(chunk, options)?;
    mesh.validate().unwrap();
}
# Ok::<(), TerrainError>(())
```

## World layout

- `Preset` pairs each height function with a palette. Meadow has stream cuts, Alpine has
  snow and ridges, Archipelago has beaches and lagoons, and Badlands has sandstone terraces.
  Water color tints the bed. A separate water surface is up to the renderer.
- `HeightField::new` accepts row-major samples with X varying fastest. `Vec2` means XZ.
  A 65 by 65 field contains 64 by 64 cells. Height queries include the outer edge.
  Interpolation matches the full-resolution triangles. Slope uses the smooth shading normal.
  Raycasts return face normals, ignore skirts and coarse LOD, and require a finite length.
- A chunk is a rectangle in cell coordinates. Interior stride is `2^lod`, from LOD 0 through 23.
  Full-resolution borders cost extra triangles but allow arbitrary adjacent LODs.
  `skirt_depth` extrudes all four edges. UVs repeat in world space.
- For streaming, `Generator::tile` returns a field and its inner chunk. Integer tile
  coordinates and a one-sample halo keep shared positions, colors, and normals identical.
  `Generator::chunk_mesh` combines these steps. Edit and erode a common field before splitting,
  or synchronize duplicated samples and halos yourself. Erosion uses closed boundaries.
- Scatter uses one jittered candidate per world grid square with slope and height filters.
  Chunk ownership is half-open on both axes. Changing tile order leaves placements unchanged.

```rust
use glam::IVec2;
use kestrel_terrain::{Generator, Preset, TerrainError};

let world = Generator::new(77, Preset::Archipelago);
let mut options = world.preset.mesh_options();
let near = world.chunk_mesh(IVec2::ZERO, 64, 0.75, options)?;
options.lod = 2;
let far = world.chunk_mesh(IVec2::X, 64, 0.75, options)?;
assert!(far.indices.len() < near.indices.len());
# Ok::<(), TerrainError>(())
```

## Voxels

```rust
use glam::{UVec3, Vec3, Vec4};
use kestrel_terrain::{TerrainError, VoxelGrid};

let mut volume = VoxelGrid::new(UVec3::splat(16), Vec3::ZERO, 0.5)?;
volume.set(UVec3::ZERO, 1)?;
let mesh = volume.greedy_mesh(&[Vec4::ZERO, Vec4::ONE])?;
assert_eq!(mesh.indices.len(), 36);
# Ok::<(), TerrainError>(())
```

Material zero is air. Other IDs index the palette directly and occlude adjacent faces,
including between different materials. UVs repeat per cell. Use
`greedy_mesh_with_neighbors` to hide shared borders. `traverse` enumerates cells including
air and `raycast` stops at the first solid. On corner crossings traversal advances every
tied axis together. A ray on an internal plane starts in the cell it points into.

## Limits

Dense grids and scatter candidate rectangles are capped at 2²⁴ elements and meshes at
2²² vertices. Large worlds should be tiled. Grid spacing must be at least 10⁻⁶ m and
large enough to distinguish adjacent f32 coordinates. Heights and grid coordinates are
limited to ±10¹² m. Keep positions near the origin for fine noise detail.
Generation, brush operations, erosion, and meshing are synchronous CPU work.
Invalid inputs return `TerrainError`, out-of-range queries return `None`, and invalid
rays yield no hits.

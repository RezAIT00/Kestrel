# kestrel-import

Load OBJ, glTF 2.0, GLB, PNG, and JPEG from byte slices on native or WebAssembly targets. The crate performs no file, network, or GPU operations.

```rust
use kestrel_import::{import_obj, Mesh};

let scene = import_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3")?;
let node = &scene.nodes[scene.roots[0]];
let primitive = &scene.meshes[node.mesh.unwrap()].primitives[0];
let mesh: &Mesh = &primitive.mesh;
assert_eq!(mesh.indices, [0, 1, 2]);
# Ok::<(), kestrel_import::ImportError>(())
```

Use `import_gltf(bytes)` for self-contained JSON or GLB. For external files, provide a resolver backed by preloaded resources. The resolver receives the original glTF URI, or an OBJ material library path and texture paths relative to that library. Treat paths as untrusted input and enforce access rules and download limits in the resolver.

```rust
use kestrel_import::{import_gltf_with, ImportError, Scene};
use std::collections::HashMap;

fn load(json: &[u8], files: &HashMap<String, Vec<u8>>) -> Result<Scene, ImportError> {
    import_gltf_with(json, |uri| files.get(uri).cloned())
}
```

## Output

- Walk `Scene::roots` and each node's `children` to visit the default scene. All nodes retain their original indices. Shared mesh primitives contain local-space `kestrel_geometry::Mesh` values. Apply `world_transform` at draw time or use `Mesh::transformed` to bake a static instance.
- Positions use right-handed Y-up coordinates. OBJ units pass through unchanged. Missing normals are area-weighted across shared vertices. With UVs, missing tangents use the geometry crate's tangent generator. OBJ V coordinates are flipped to Kestrel's top-left UV origin.
- Material texture fields index `Scene::images`. `decode_image` returns a top-down, straight-alpha RGBA8 `kestrel_geometry::Image`. PNG samples above eight bits are reduced to eight. No EXIF rotation or color-profile conversion is applied.
- Joint indices select entries in `Skin::joints`. Key times are seconds. Rotation values are XYZW quaternions. Cubic channels preserve each key's incoming tangent, value, and outgoing tangent. World matrices describe the rest pose. Playback and skin deformation are left to the caller.

## Supported subsets

- glTF and GLB support packed, interleaved, sparse and zero-initialized accessors, external buffers, data URIs, embedded images, triangle lists, strips and fans, vertex colors, metallic-roughness materials, matrix/TRS nodes, four influences per vertex and linear, step or cubic TRS tracks. The importer rejects required extensions, morph targets, non-triangle modes and material texture coordinates beyond UV0. It skips optional extensions, sampler state, cameras and extra attribute sets.
- `import_obj` preserves material names. `import_obj_with` also loads MTL files and images. Supported records include vertices with optional colors, relative indices, UVs, normals, smoothing groups, objects, groups and simple planar polygons including concave faces. UV seams, material changes and group boundaries split generated normals. MTL supports `Kd`, `Ke`, `d`, `Tr`, `Pm`, `Pr`, `map_Kd`, `map_Ke` and `norm`. Map options, quoted library paths, line continuations and free-form surfaces are outside this subset.

## Limits

Per import, the input and resolved resources each have a 256 MiB budget. JSON is limited to 64 MiB, 400,000 containers and four million separators. Other caps include 100,000 nodes and primitives each, two million vertices, 12 million triangle indices, one million joint entries and two million animation values. OBJ faces allow 1,024 corners with a separate work limit on ear clipping. Up to 4,096 images share a 256 MiB encoded and 33,554,432 pixel decoded budget. Each side is limited to 16,384 pixels. Decoder scratch space, source bytes and caller allocations are additional.

The importer checks byte ranges, component types, finite attributes, indices, hierarchy and animation consistency. It is a loader for the supported subset and does not perform full schema validation of unused fields.

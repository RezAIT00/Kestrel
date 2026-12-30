# Painting 3D surfaces

Open **Impact Yard** in Studio. Select **Floor** and expand **Material** in the inspector. Pick **Alloy panels** and try changing the seed, tint, UV scale or glow. The small sphere shows the material in neutral lighting. The viewport shows the scene's actual lights and geometry. Use **Copy**, select a box and **Paste**. Play the scene to see how highlights follow its motion.

To start on another mesh or imported model, use **Add component → Material**. An override affects all parts of the object and keeps the source UVs, skeleton and animations. Removing it restores the original materials. Save from the Material section to make a portable `.material.json` file. Open or drop that file onto another selected 3D mesh. Instances are independent copies. For an import that needs several distinct surfaces, author the per-part materials in the glTF instead.

## A reusable finish

The file below is a complete material. A scene stores just the inner object under `components.material`. The same object can be passed to a scene patch or saved with a prefab.

```json
{
  "version": 1,
  "material": {
    "color": "#e1efff",
    "metallic": 0.85,
    "roughness": 0.51,
    "emission_color": "#34dae7",
    "glow": 0.75,
    "uv_scale": [3.5, 2.75],
    "maps": { "pattern": "panel", "seed": 1 }
  }
}
```

`checker`, `panel`, `brick`, `wood`, `basalt` and `carbon` generate five 256 × 256 maps in Rust. `none` gives a plain surface. A seed is an unsigned 32-bit integer. Presets choose initial shading values that can be edited separately. Positive UV scales above one tile the image. Negative scales flip the axis. `uv_offset` shifts it.

## Supply your own maps

Click a texture slot or drop a PNG or JPEG on it. An image replaces the corresponding procedural map. Clear it to use the underlying preset again. In JSON each image is an object with `format` set to `png`, `jpg` or `jpeg` and `data` containing standard base64 without a URL prefix.

| Slot | Channels | Control |
| --- | --- | --- |
| `albedo` | Base RGB and alpha | `color` and `opacity` |
| `normal` | Tangent-space XYZ in RGB | `normal_scale` from 0 to 8 |
| `metal_rough` | Green roughness, blue metallic | `roughness` and `metallic` factors from 0 to 1 |
| `emission` | RGB | `emission_color` times `glow` from 0 to 100 |
| `occlusion` | Red | Dims indirect lighting |

Use white tint for the image's own colors and a factor of one for the full metallic or roughness range. Glow starts at zero. Enable bloom in the world effects for a halo. `alpha` accepts `opaque`, `mask` with a `cutoff` from 0 to 1, or `blend`. Use mask for leaves and cutouts. Transparent layers are sorted per draw and can intersect imperfectly. `double_sided`, `unlit`, `cast` and `receive` control face culling, lighting and shadows.

`maps.repeat` defaults to true. For WebGL 1 repeating and mipmaps, use power-of-two dimensions on both axes, such as 256 × 512. Other sizes clamp at the edge. `maps.pixel_art` selects nearest filtering.

## Memory and tooling

Identical map sets share decoded images and GPU textures. Scalar edits and changing the UV transform reuse the set. The player releases its textures when the last user disappears. Scene JSON still includes the bytes on every copy. Keep the compact scene under 15 MiB. Material images have a 4,096-pixel side limit, with up to 96 distinct sets and 16,777,216 retained texels across the scene. Generated maps count toward that budget.

In the browser, `await Kestrel.invoke("swatch", {id: 2})` returns preview pixels and map metadata. Inspection redacts embedded bytes. `python tools/check_materials.py` exercises shared GPU resources, edits, saved material transfer and exported WebGL pixels.

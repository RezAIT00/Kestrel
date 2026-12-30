# kestrel-draw3d

Use `Renderer3D::billboard` to queue an unlit, camera-facing quad in world space. Optional textures use atlas UVs with top-left origin. A softness value of zero draws a rectangle. Positive values turn it into a feathered disc. Sprites are frustum culled, ordered back to front, depth-tested against meshes and submitted in shared buffers of up to 4,096 quads per upload. A change of texture or blend mode starts another draw. Billboard rendering runs after the transparent mesh queue and does not cast shadows.

Forward renderer for miniquad OpenGL and WebGL 1. The host owns the backend,
the default pass and frame presentation. Keep the renderer and its handles
alive across frames.

```rust,no_run
use glam::{Mat4, Vec3, Vec4};
use kestrel_draw3d::*;
use kestrel_geometry::Mesh;
use miniquad::{PassAction, RenderingBackend};

fn example(ctx: &mut dyn RenderingBackend, mesh: &Mesh, aspect: f32)
    -> Result<(), RenderError>
{
    // Once at load time
    let mut renderer = Renderer3D::new(ctx)?;
    let id = renderer.upload_mesh(ctx, mesh)?;
    let material = Material {
        base_color: Vec4::new(0.9, 0.46, 0.24, 1.0),
        metallic: 0.2, roughness: 0.45, ..Default::default()
    };
    let camera = Camera3D::perspective(
        Vec3::new(5., 4., 7.), Vec3::ZERO, 55_f32.to_radians(), aspect, 0.05, 500.);
    let lights = Lighting {
        shadows: Some(ShadowSettings { center: Vec3::ZERO, radius: 10., ..Default::default() }),
        ..Default::default()
    };

    // Each frame, queue instances and run the optional offscreen shadow pass.
    renderer.draw(id, Mat4::IDENTITY, material);
    renderer.render_shadows(ctx, &lights)?;
    ctx.begin_default_pass(PassAction::clear_color(0.55, 0.7, 0.85, 1.));
    let report = renderer.render(ctx, &camera, &lights);
    // Draw 2D overlays here.
    ctx.end_render_pass();
    ctx.commit_frame();

    // At teardown, while the backend still exists
    renderer.destroy(ctx);
    let stats = report?;
    println!("{} draws, {} triangles", stats.draw_calls, stats.triangles);
    Ok(())
}
```

## Integration

- `Renderer3D::upload_texture(ctx, &Image) -> Result<TextureId, RenderError>`.
  Set `Material::base_color_map`, `normal_map`, `metallic_roughness_map`,
  `emissive_map`, or `occlusion_map` to `Some(id)`. Materials are Copy.
  Other fields include `emissive: Vec3`, `alpha_mode: AlphaMode`
  (Opaque, Mask(f32), Blend), `double_sided: bool` and `unlit: bool`.
- `Lighting` has `sun: DirectionalLight` (direction of travel, color and
  intensity), `ambient: Vec3`, `points: Vec<PointLight>` (position, color,
  intensity and range), `exposure: f32`, `fog: Option<Fog>` (color, density)
  and `shadows: Option<ShadowSettings>`. Shadows default to off.
- `Camera3D::orthographic(eye, target, height, aspect, near, far)` takes a
  vertical span in world units. `camera.view_projection()` returns a Mat4.
  `camera.world_to_screen(world: Vec3, viewport: Vec2) -> Option<Vec3>`
  returns top-left pixels and depth in 0..1. `camera.screen_to_world(pixel_depth,
  viewport)` reverses this. `camera.screen_ray(pixel: Vec2, viewport: Vec2)
  -> Option<Ray>` returns an origin on the near plane and a unit direction.
  For triangle picking, build `Bvh::build(&mesh)?` once and call
  `camera.pick(pixel, viewport, &bvh, model)`. Hits include the triangle index,
  barycentric weights and world distance from the near plane. Picking ignores alpha.
- `render` consumes the queue even on error. `clear` discards pending draws.
  `RenderStats` includes `submitted`, `culled`, `visible`, `draw_calls`,
  `triangles`, `shadow_draw_calls` and `shadow_triangles`.

## Rendering and limits

Upload each mesh and texture once. Uploading identical data twice creates two
independent handles. Reuse a handle with `draw` or `draw_instances`. Use
`replace_mesh` for topology changes and `update_texture` for same-size edits.
For deforming geometry, `upload_dynamic_mesh` allocates streaming vertex buffers
and fixed index buffers. `update_vertices(ctx, id, &vertices)` refreshes the
original vertex order and returns new culling bounds. Even meshes split over
multiple 16-bit index buffers keep their topology. The renderer reuses a
single staging allocation. Every queued instance of a handle sees its final
pose for that frame. Use separate handles for independent poses.
`remove_mesh` and `remove_texture` release resources early. Use one backend
throughout. GPU allocations and device texture limits are managed by miniquad.

Opaque and cutout instances are culled using transformed bounds, grouped by
mesh and material, and drawn in batches of up to 1,024 on instancing backends.
Base tint can vary within a batch. The fallback uses uniform transforms per
draw. Large meshes split at triangle boundaries into 16-bit index buffers.
Blends draw last, sorted by bounds center, and skip shadow casting. Miniquad
0.4.11 couples GL depth testing and depth writes, so intersecting transparent
surfaces can occlude each other. Prefer cutouts for foliage.

Base color, vertex colors, emissive textures and fog color use display RGB.
The shader approximates gamma with 2.2, evaluates GGX lighting in linear RGB,
then tone maps to a standard RGBA8 display target. Emissive factors, lights,
normal maps, occlusion and metallic/roughness textures are linear. Metallic
uses blue, roughness green and occlusion red. Supply tangents for normal maps.
Set the corresponding multiplier to one for texture-only metallic or emission.
Power-of-two images default to repeating trilinear sampling. Other dimensions
use clamped bilinear sampling for WebGL 1. `upload_texture_with` accepts
`TextureOptions` for nearest filtering or explicit clamping.

The first four point lights in `Lighting::points` contribute. The sun uses
one optional texel-snapped orthographic shadow volume with a 3×3 filter and
depth packed in the red and green channels of an RGBA8 target. Keep its
radius tight around the action. Rebuild the shadow pass after submissions
and before the host pass each frame. Skipping it disables shadows that frame.
WebGL 1 needs miniquad's standard extension support, including
`ANGLE_instanced_arrays` for drawing and `WEBGL_depth_texture` for the
shadow depth attachment. Only the color attachment is sampled. Shaders use
GLSL ES 1.00 on WebGL/GLES and GLSL 1.20 or 1.50 on desktop GL. Metal is unsupported.

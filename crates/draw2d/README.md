# kestrel-draw2d

Record a frame on the CPU, then submit it after 3D in the host's default pass.
Positions use framebuffer pixels, top left origin, +Y down. Colors are straight
RGBA `glam::Vec4`. Positive angles turn clockwise in radians.

```rust
use glam::{Vec2, Vec4, vec2, vec4};
use kestrel_draw2d::{DrawList, Rect, Renderer2D, DrawError, DrawStats};

fn hud(list: &mut DrawList) {
    list.clear(); // resets state and reuses storage
    let panel = Rect::new(12., 12., 220., 64.);
    list.rounded_rect(panel, 10., vec4(0.04, 0.07, 0.13, 0.95));
    list.text("KESTREL", vec2(24., 24.), 2., Vec4::ONE);
    list.gradient_rect(Rect::new(24., 50., 180., 8.),
                       vec4(0., 0.65, 1., 1.), Vec4::ONE);
}

fn overlay(ctx: &mut dyn miniquad::RenderingBackend, gpu: &mut Renderer2D,
           list: &DrawList, framebuffer_size: Vec2) -> Result<DrawStats, DrawError> {
    gpu.draw(ctx, list, framebuffer_size)
}

let mut list = DrawList::new();
hud(&mut list);
assert_eq!(list.stats().draw_calls, 1);
```

Construct once with `Renderer2D::new(ctx)?`, use `gpu.draw(ctx, &list, size)?`
inside the active pass, then call `gpu.destroy(ctx)` before dropping the backend.
No window, pass management, presentation, or system font access. Headless callers
can inspect `list.stats()` (vertices, indices, triangles, draw_calls, chunks),
`list.vertices()`, `list.indices()`, `list.batches()`, and `list.chunks()`.

## Recording reference

- `Rect::new(x, y, w, h)` uses public `f32` fields. Use `list.rect(rect, color)`,
  `rounded_rect(rect, radius, color)`, `rect_outline(rect, width, color)`,
  `gradient_rect(rect, top, bottom)`, `rounded_gradient(rect, radius, top, bottom)`,
  or `gradient_quad(rect, [tl, tr, br, bl])` for per-corner colors.
- `circle(center, radius, color)`, `circle_outline(center, radius, width, color)`,
  `ellipse(center, radii, color)`, `triangle(a, b, c, color)`,
  `line(a, b, width, color)`, `polyline(&points, closed, width, color)`,
  `polygon(&points, color)?`. Points and ellipse radii use `Vec2`. Circle
  radii and widths use `f32`. Use `mesh(&mesh, Some(id))?` to draw a shared
  Kestrel mesh projected onto XY, or pass `None` for just its vertex colors.
- `text("Hello", top_left, scale, color)` and `measure_text("Hello", scale)`
  use a 6×8 pixel cell at scale 1. Prefer integer scales. Use
  `list.text_with(&font, text, top_left, scale, color)` for a `BitmapFont`.
- `push_clip(rect)` intersects a screen-space scissor, `pop_clip()` restores.
  `push_transform(glam::Affine2)` composes a local transform, `pop_transform()`
  restores. `set_transform(matrix)` replaces the current transform.
  `Camera2D::new(center, zoom).transform(size)` gives a world-to-screen matrix.
  `set_blend(BlendMode::Additive)` switches from the default `BlendMode::Alpha`.
- `let id = gpu.upload(ctx, &image, Filter::Nearest)?;` accepts a
  `kestrel_geometry::Image`. Record with `list.sprite(Sprite::new(id, dest))`.
  Chain `.with_uv(normalized_rect).with_rotation(radians).with_pivot(vec2(0.5, 0.5)).with_tint(color)`.
  `Atlas::new(id, image.width, image.height).sprite(source_pixels, dest)?`
  validates and normalizes an atlas region. Use `gpu.update_texture(ctx, id, &image)?`
  for a same-sized replacement and `gpu.remove_texture(ctx, id)?` to free it.
  Keys are renderer-local. Drawing a list referencing a removed upload fails
  before submission. Pad atlas regions for `Filter::Linear` to prevent bleeding.

## Paths and custom fonts

```rust
use glam::{Vec4, vec2};
use kestrel_draw2d::{Atlas, BitmapFont, DrawError, DrawList, Glyph, Path, Rect, TextureId};

# fn record(id: TextureId) -> Result<(), DrawError> {
let mut list = DrawList::new();
let mut path = Path::new(vec2(0., 24.));
path.quadratic_to(vec2(16., 0.), vec2(32., 24.))
    .line_to(vec2(16., 32.)).close();
list.fill_path(&path, Vec4::ONE)?;
list.stroke_path(&path, 1.5, Vec4::new(0., 0., 0., 1.));

let mut font = BitmapFont::new(Atlas::new(id, 128, 128), 12., 4.)?;
font.insert('A', Glyph {
    source: Rect::new(8., 0., 7., 10.),
    offset: vec2(0., 1.),
    advance: 8.,
})?;
list.text_with(&font, "A A", vec2(40., 0.), 1., Vec4::ONE);
# Ok(())
# }
# record(TextureId(1)).unwrap();
```

## Behavior and limits

- Shapes and built-in text sample one nearest-filtered atlas. Batches merge
  adjacent draws with the same texture, clip and blend. A stream chunk fits
  65,535 vertices and 196,605 indices. Each chunk uses two buffer uploads.
  Batch ranges address the full index list. Index values are local to a chunk.
  `draw` counts uploaded vertices and indices, plus submitted triangles and
  calls. Scissors round outwards and clamp to the framebuffer.
- Anti-aliased strokes, ellipses and rounded corners use a one-pixel fade.
  Lines have butt caps. Polyline miters are limited to four times the half-width.
  Very tight bends and overlapping strokes may accumulate alpha. Plain
  rectangles, triangles, sprites and polygon fills use the host's rasterization.
- Cubic and quadratic curves flatten to 0.25 local units by default, up to
  1,024 segments per curve. Adjust `Path::set_tolerance` before adding curves.
  Filled paths accept one simple contour of up to 2,048 input points, either
  winding. Self-intersections and holes are unsupported. Cache complex static
  shapes as meshes to avoid repeated triangulation.
- Text measures advances and line heights. Tabs advance four spaces. Unsupported
  characters use `?` or a space when the custom font has no fallback glyph.
  Custom fonts use one atlas and do no shaping or kerning.
- Backends use GLSL 120 or 150 on desktop GL and GLSL ES 100 for GLES/WebGL1.
  Metal is unsupported. Viewport and scissor are full-frame after drawing.
  Use the same backend for resource creation, submission and destruction.

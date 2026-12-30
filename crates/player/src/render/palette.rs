//! Render all library previews in a single offscreen pass with the actual
//! game shaders. The browser keeps the atlas while the upload handles stay
//! resident for live instantiation.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use kestrel::{
    math::Affine2,
    platform as mq,
    project::{Glyph, SpriteStyle},
};
use serde_json::{Value, json};

const TILE: u32 = 112;
const COLS: u32 = 8;

impl Painter {
    pub(super) fn palette(&mut self, g: &mut Graphics) -> Result<(), String> {
        let schema = kestrel::project::describe();
        let shapes = schema["shapes"].as_array().unwrap();
        let sprites = schema["sprites"].as_array().unwrap();
        let count = (shapes.len() + sprites.len()) as u32;
        let rows = count.div_ceil(COLS);
        let width = COLS * TILE;
        let height = rows * TILE;
        let mut names = Vec::<String>::new();
        let mut overlays = DrawList::new();
        let mut submit = Vec::new();
        for (i, name) in shapes.iter().chain(sprites).enumerate() {
            let key = name.as_str().unwrap();
            names.push(key.to_owned());
            let cx = (i as u32 % COLS) as f32 + 0.5;
            let cy = (i as u32 / COLS) as f32 + 0.5;
            if i < shapes.len() {
                let shape: Shape = serde_json::from_value(name.clone()).unwrap();
                let entry = match self.shapes.entry(shape) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        let mesh = gallery::mesh(shape);
                        let id = g.upload_mesh(&mesh).map_err(|e| e.to_string())?;
                        let bvh = Bvh::build(&mesh).map_err(|e| e.to_string())?;
                        e.insert(Shared { id, bvh })
                    }
                };
                let bounds = entry.bvh.bounds().unwrap();
                let q = Quat::from_rotation_x(0.36) * Quat::from_rotation_y(-0.55);
                let extent = bounds.transformed(Mat4::from_quat(q)).size();
                let scale = 0.87 / extent.x.max(extent.y);
                let pos = vec3(cx - COLS as f32 * 0.5, rows as f32 * 0.5 - cy, 0.);
                let m = Mat4::from_scale_rotation_translation(Vec3::splat(scale), q, pos)
                    * Mat4::from_translation(-bounds.center());
                let tint = match shape {
                    Shape::Crystal => 0xffb934,
                    Shape::Torus => 0x77bcec,
                    Shape::Cube
                    | Shape::Sphere
                    | Shape::Cone
                    | Shape::Cylinder
                    | Shape::Capsule
                    | Shape::Plane => 0xbec9db,
                    _ => 0xffffff,
                };
                submit.push((entry.id, m, Material::color(Color::rgb(tint).rgba(1.))));
            } else {
                let shape: Glyph = serde_json::from_value(name.clone()).unwrap();
                let color = Color::rgb(match shape {
                    Glyph::Star => 0xffce4e,
                    Glyph::Planet | Glyph::Asteroid => 0xb18de5,
                    Glyph::Comet => 0xff91a9,
                    _ => 0x62cdcb,
                });
                let scale = match shape {
                    Glyph::Planet | Glyph::Comet => 0.57,
                    _ => 0.78,
                };
                let transform = Affine2::from_scale_angle_translation(
                    Vec2::splat(scale * TILE as f32),
                    0.,
                    vec2(cx, cy) * TILE as f32,
                );
                gallery::sprite(
                    &mut overlays,
                    SpriteStyle {
                        shape,
                        color,
                        ..Default::default()
                    },
                    transform,
                    0.,
                    2,
                );
            }
        }
        let params = mq::TextureParams {
            width,
            height,
            format: mq::TextureFormat::RGBA8,
            ..Default::default()
        };
        let gpu = &mut *g.backend;
        let color = gpu.new_render_texture(params);
        let depth = gpu.new_render_texture(mq::TextureParams {
            format: mq::TextureFormat::Depth,
            ..params
        });
        let pass = gpu.new_render_pass(color, Some(depth));
        let cam = Camera3D::orthographic(
            Vec3::Z * 10.,
            Vec3::ZERO,
            rows as f32,
            COLS as f32 / rows as f32,
            0.1,
            50.,
        );
        for (id, m, mat) in submit {
            g.scene.draw(id, m, mat);
        }
        gpu.begin_pass(Some(pass), mq::PassAction::clear_color(0., 0., 0., 0.));
        let result = g
            .scene
            .render(gpu, &cam, &Lighting::default())
            .map_err(|e| e.to_string())
            .and_then(|_| {
                g.sprites
                    .draw(gpu, &overlays, vec2(width as f32, height as f32))
                    .map_err(|e| e.to_string())
            });
        gpu.end_render_pass();
        let mut bytes = vec![0u8; (width * height * 4) as usize];
        gpu.texture_read_pixels(color, &mut bytes);
        gpu.delete_render_pass(pass);
        result?;
        // GL readback starts at the lower left, ImageData at the upper left.
        let row = width as usize * 4;
        for i in 0..height as usize / 2 {
            let (a, b) = bytes.split_at_mut((height as usize - 1 - i) * row);
            a[i * row..(i + 1) * row].swap_with_slice(&mut b[..row]);
        }
        let mut msg =
            json!({"type":"atlas","keys":names,"width":width,"height":height,"tile":TILE});
        msg["data"] = Value::String(STANDARD.encode(bytes));
        bridge::send(msg);
        // The tile swatches have no lighting. Extract one connected variant
        // per terrain type from the same generated texture used in play.
        let image = gallery::tile_atlas();
        let tile = image.width / 16;
        let mut swatches = Vec::new();
        for row in image.rgba.chunks_exact(image.width as usize * 4) {
            swatches.extend_from_slice(&row[15 * tile as usize * 4..]);
        }
        bridge::send(
            json!({"type":"swatches","names":kestrel::project::TILE_NAMES,
            "codes":kestrel::project::TILE_CODES,"tile":tile,"data":STANDARD.encode(swatches)}),
        );
        Ok(())
    }
}

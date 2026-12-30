use crate::{Atlas, DrawError, DrawList, Rect, TextureId, list::rgba};
use glam::{Vec2, Vec4, vec2};
use kestrel_geometry::Image;
use std::collections::HashMap;

// 16 columns of 8 x 8 cells, 5 x 7 ink. The spare last texel batches
// untextured geometry with text using the same pipeline and sampler.
const WIDTH: usize = 128;
const HEIGHT: usize = 64;
pub(crate) const WHITE_UV: Vec2 = vec2(127.5 / WIDTH as f32, 63.5 / HEIGHT as f32);

/// Rebuilds the renderer's nearest-filtered atlas for headless consumers.
pub fn builtin_image() -> Image {
    let mut bytes = vec![0; WIDTH * HEIGHT * 4];
    for (i, rows) in GLYPHS.iter().enumerate() {
        for (y, row) in rows.iter().enumerate() {
            for x in 0..5 {
                if row & (16 >> x) != 0 {
                    let pixel = (i / 16 * 8 + y) * WIDTH + i % 16 * 8 + x;
                    bytes[pixel * 4..pixel * 4 + 4].fill(255);
                }
            }
        }
    }
    bytes[(WIDTH * HEIGHT - 1) * 4..].fill(255);
    Image {
        width: WIDTH as u32,
        height: HEIGHT as u32,
        rgba: bytes,
    }
}

/// A glyph in a custom bitmap atlas. All metrics use pixels at scale 1.
/// Offset is relative to the pen position at the top of the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub source: Rect,
    pub offset: Vec2,
    pub advance: f32,
}

#[derive(Clone, Copy, Debug)]
struct LayoutGlyph {
    uv: Rect,
    size: Vec2,
    offset: Vec2,
    advance: f32,
}

/// Single-page, variable-width bitmap font. Missing characters use the '?'
/// glyph if present, otherwise a blank advance. No shaping or kerning.
#[derive(Clone, Debug)]
pub struct BitmapFont {
    atlas: Atlas,
    line_height: f32,
    space: f32,
    glyphs: HashMap<char, LayoutGlyph>,
}

impl BitmapFont {
    pub fn new(atlas: Atlas, line_height: f32, space_advance: f32) -> Result<Self, DrawError> {
        if atlas.width == 0
            || atlas.height == 0
            || !line_height.is_finite()
            || line_height <= 0.
            || !space_advance.is_finite()
            || space_advance < 0.
        {
            return Err(DrawError::InvalidFont);
        }
        Ok(Self {
            atlas,
            line_height,
            space: space_advance,
            glyphs: HashMap::new(),
        })
    }

    /// Adds or replaces a glyph after validating its metrics and source region.
    pub fn insert(&mut self, ch: char, glyph: Glyph) -> Result<(), DrawError> {
        if !glyph.offset.is_finite()
            || !glyph.advance.is_finite()
            || glyph.advance < 0.
            || matches!(ch, ' ' | '\r' | '\n' | '\t')
        {
            return Err(DrawError::InvalidFont);
        }
        let uv = self.atlas.uv(glyph.source)?;
        self.glyphs.insert(
            ch,
            LayoutGlyph {
                uv,
                size: glyph.source.size(),
                offset: glyph.offset,
                advance: glyph.advance,
            },
        );
        Ok(())
    }

    pub fn atlas(&self) -> Atlas {
        self.atlas
    }
    pub fn line_height(&self) -> f32 {
        self.line_height
    }

    pub fn measure(&self, text: &str, scale: f32) -> Vec2 {
        layout(Some(self), text, scale, |_, _, _| {})
    }
}

/// Advances of the built-in monospace font, including trailing spaces and
/// empty lines. The empty string measures (0, 0).
pub fn measure_text(text: &str, scale: f32) -> Vec2 {
    layout(None, text, scale, |_, _, _| {})
}

impl DrawList {
    /// Draws the built-in 5×7 bitmap font in 6×8 cells. Returns the layout size.
    pub fn text(&mut self, text: &str, top_left: Vec2, scale: f32, color: Vec4) -> Vec2 {
        self.draw_text(None, text, top_left, scale, color)
    }

    pub fn text_with(
        &mut self,
        font: &BitmapFont,
        text: &str,
        top_left: Vec2,
        scale: f32,
        color: Vec4,
    ) -> Vec2 {
        self.draw_text(Some(font), text, top_left, scale, color)
    }

    fn draw_text(
        &mut self,
        font: Option<&BitmapFont>,
        text: &str,
        origin: Vec2,
        scale: f32,
        color: Vec4,
    ) -> Vec2 {
        let texture = font.map_or(TextureId::BUILTIN, |f| f.atlas.texture);
        let visible = color.is_finite() && color.w > 0. && origin.is_finite();
        let packed = rgba(color);
        layout(font, text, scale, |p, size, uv| {
            if visible {
                self.quad(
                    texture,
                    Rect::from_min_size(origin + p, size).corners(),
                    uv.corners(),
                    [packed; 4],
                );
            }
        })
    }
}

fn layout(
    font: Option<&BitmapFont>,
    text: &str,
    scale: f32,
    mut emit: impl FnMut(Vec2, Vec2, Rect),
) -> Vec2 {
    if text.is_empty() || scale <= 0. || !scale.is_finite() {
        return Vec2::ZERO;
    }
    let (line_height, space) = font.map_or((8., 6.), |f| (f.line_height, f.space));
    let mut pen = Vec2::ZERO;
    let mut width: f32 = 0.;
    for ch in text.chars() {
        match ch {
            '\r' => continue,
            '\n' => {
                width = width.max(pen.x);
                pen.x = 0.;
                pen.y += line_height;
            }
            ' ' => pen.x += space,
            '\t' => pen.x += 4. * space,
            _ => {
                let glyph = if let Some(f) = font {
                    let Some(&g) = f.glyphs.get(&ch).or_else(|| f.glyphs.get(&'?')) else {
                        pen.x += space;
                        continue;
                    };
                    g
                } else {
                    let b = if ch.is_ascii_graphic() {
                        ch as u8
                    } else {
                        b'?'
                    } - b' ';
                    LayoutGlyph {
                        uv: Rect::new(
                            (b % 16) as f32 / 16.,
                            (b / 16) as f32 / 8.,
                            5. / 128.,
                            7. / 64.,
                        ),
                        size: vec2(5., 7.),
                        offset: Vec2::ZERO,
                        advance: 6.,
                    }
                };
                emit((pen + glyph.offset) * scale, glyph.size * scale, glyph.uv);
                pen.x += glyph.advance;
            }
        }
    }
    vec2(width.max(pen.x), pen.y + line_height) * scale
}

// Printable ASCII, order 32..=126. Each row is five bits, MSB on the left.
#[rustfmt::skip]
const GLYPHS: [[u8;7];95] = [
    [0,0,0,0,0,0,0],       // space
    [4,4,4,4,4,0,4],       // !
    [10,10,10,0,0,0,0],    // "
    [10,10,31,10,31,10,10],// #
    [4,15,20,14,5,30,4],   // $
    [24,25,2,4,8,19,3],    // %
    [12,18,20,8,21,18,13], // &
    [4,4,8,0,0,0,0],       // '
    [2,4,8,8,8,4,2],       // (
    [8,4,2,2,2,4,8],       // )
    [0,4,21,14,21,4,0],    // *
    [0,4,4,31,4,4,0],      // +
    [0,0,0,0,0,4,8],       // ,
    [0,0,0,31,0,0,0],      // -
    [0,0,0,0,0,0,4],       // .
    [0,1,2,4,8,16,0],      // /
    [14,17,19,21,25,17,14],// 0
    [4,12,4,4,4,4,14],
    [14,17,1,2,4,8,31],
    [30,1,1,14,1,1,30],
    [2,6,10,18,31,2,2],
    [31,16,16,30,1,1,30],
    [6,8,16,30,17,17,14],
    [31,1,2,4,8,8,8],
    [14,17,17,14,17,17,14],
    [14,17,17,15,1,2,12],  // 9
    [0,0,4,0,0,4,0],       // :
    [0,0,4,0,0,4,8],       // ;
    [2,4,8,16,8,4,2],      // <
    [0,0,31,0,31,0,0],     // =
    [8,4,2,1,2,4,8],       // >
    [14,17,1,2,4,0,4],     // ?
    [14,17,23,21,23,16,14],// @
    [14,17,17,31,17,17,17],// A
    [30,17,17,30,17,17,30],
    [15,16,16,16,16,16,15],
    [30,17,17,17,17,17,30],
    [31,16,16,30,16,16,31],
    [31,16,16,30,16,16,16],
    [15,16,16,23,17,17,15],
    [17,17,17,31,17,17,17],
    [14,4,4,4,4,4,14],
    [7,2,2,2,2,18,12],
    [17,18,20,24,20,18,17],
    [16,16,16,16,16,16,31],
    [17,27,21,21,17,17,17],
    [17,17,25,21,19,17,17],
    [14,17,17,17,17,17,14],
    [30,17,17,30,16,16,16],
    [14,17,17,17,21,18,13],
    [30,17,17,30,20,18,17],
    [15,16,16,14,1,1,30],
    [31,4,4,4,4,4,4],
    [17,17,17,17,17,17,14],
    [17,17,17,17,17,10,4],
    [17,17,17,21,21,21,10],
    [17,17,10,4,10,17,17],
    [17,17,10,4,4,4,4],
    [31,1,2,4,8,16,31],    // Z
    [14,8,8,8,8,8,14],     // [
    [0,16,8,4,2,1,0],      // backslash
    [14,2,2,2,2,2,14],     // ]
    [4,10,17,0,0,0,0],     // ^
    [0,0,0,0,0,0,31],      // _
    [8,4,2,0,0,0,0],       // grave
    [0,0,14,1,15,17,15],   // a
    [16,16,30,17,17,17,30],
    [0,0,15,16,16,16,15],
    [1,1,15,17,17,17,15],
    [0,0,14,17,31,16,15],
    [6,9,8,30,8,8,8],
    [0,15,17,17,15,1,14],
    [16,16,30,17,17,17,17],
    [4,0,12,4,4,4,14],
    [2,0,6,2,2,18,12],
    [16,16,18,20,24,20,18],
    [12,4,4,4,4,4,14],
    [0,0,26,21,21,21,21],
    [0,0,30,17,17,17,17],
    [0,0,14,17,17,17,14],
    [0,30,17,17,30,16,16],
    [0,15,17,17,15,1,1],
    [0,0,22,25,16,16,16],
    [0,0,15,16,14,1,30],
    [8,8,30,8,8,9,6],
    [0,0,17,17,17,19,13],
    [0,0,17,17,17,10,4],
    [0,0,17,17,21,21,10],
    [0,0,17,10,4,10,17],
    [0,17,17,17,15,1,14],
    [0,0,31,2,4,8,31],     // z
    [3,4,4,8,4,4,3],       // {
    [4,4,4,4,4,4,4],       // |
    [24,4,4,2,4,4,24],     // }
    [0,0,8,21,2,0,0],      // ~
];

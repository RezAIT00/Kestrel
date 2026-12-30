use glam::{Affine2, Mat2, Vec2, Vec4, vec2};
use std::{error::Error, fmt};

/// Axis-aligned rectangle, specified by top left and extent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const ZERO: Self = Self::new(0., 0., 0., 0.);
    pub const UNIT: Self = Self::new(0., 0., 1., 1.);

    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn from_min_size(min: Vec2, size: Vec2) -> Self {
        Self::new(min.x, min.y, size.x, size.y)
    }

    pub fn min(self) -> Vec2 {
        vec2(self.x, self.y)
    }
    pub fn size(self) -> Vec2 {
        vec2(self.w, self.h)
    }
    pub fn max(self) -> Vec2 {
        self.min() + self.size()
    }
    pub fn center(self) -> Vec2 {
        self.min() + self.size() * 0.5
    }

    pub fn is_empty(self) -> bool {
        !(self.w > 0. && self.h > 0. && self.min().is_finite() && self.max().is_finite())
    }

    pub fn intersection(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return Self::ZERO;
        }
        let min = self.min().max(other.min());
        let max = self.max().min(other.max());
        if min.cmplt(max).all() {
            Self::from_min_size(min, max - min)
        } else {
            Self::ZERO
        }
    }

    pub(crate) fn corners(self) -> [Vec2; 4] {
        [
            self.min(),
            vec2(self.x + self.w, self.y),
            self.max(),
            vec2(self.x, self.y + self.h),
        ]
    }
}

/// Camera centered on a world point. Zoom is pixels per world unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2D {
    pub center: Vec2,
    pub zoom: f32,
    /// Clockwise camera rotation in radians.
    pub rotation: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self::new(Vec2::ZERO, 1.)
    }
}

impl Camera2D {
    pub const fn new(center: Vec2, zoom: f32) -> Self {
        Self {
            center,
            zoom,
            rotation: 0.,
        }
    }

    pub fn transform(self, size: Vec2) -> Affine2 {
        let linear = Mat2::from_angle(-self.rotation) * self.zoom;
        Affine2::from_mat2_translation(linear, size * 0.5 - linear * self.center)
    }

    pub fn world_to_screen(self, point: Vec2, size: Vec2) -> Vec2 {
        self.transform(size).transform_point2(point)
    }

    /// Returns None for non-invertible cameras or non-finite inputs.
    pub fn screen_to_world(self, point: Vec2, size: Vec2) -> Option<Vec2> {
        if self.zoom == 0. || !self.zoom.is_finite() {
            return None;
        }
        let world =
            self.center + Mat2::from_angle(self.rotation) * ((point - size * 0.5) / self.zoom);
        world.is_finite().then_some(world)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    /// Source over destination, using straight-alpha input.
    #[default]
    Alpha,
    /// Adds source RGB scaled by source alpha, retaining destination alpha.
    Additive,
}

/// A renderer-local key. Zero names the built-in font and white texel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub u64);

impl TextureId {
    pub const BUILTIN: Self = Self(0);
}

/// A textured quad. UVs are normalized, with (0, 0) at the top left.
/// Negative UV extents flip a sprite. Destination extents must be positive.
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub struct Sprite {
    pub texture: TextureId,
    pub dest: Rect,
    pub uv: Rect,
    pub tint: Vec4,
    pub rotation: f32,
    /// Pivot as a fraction of the destination extent, defaulting to its center.
    pub pivot: Vec2,
}

impl Sprite {
    pub fn new(texture: TextureId, dest: Rect) -> Self {
        Self {
            texture,
            dest,
            uv: Rect::UNIT,
            tint: Vec4::ONE,
            rotation: 0.,
            pivot: Vec2::splat(0.5),
        }
    }

    pub fn with_uv(self, uv: Rect) -> Self {
        Self { uv, ..self }
    }
    pub fn with_rotation(self, rotation: f32) -> Self {
        Self { rotation, ..self }
    }
    pub fn with_pivot(self, pivot: Vec2) -> Self {
        Self { pivot, ..self }
    }
    pub fn with_tint(self, tint: Vec4) -> Self {
        Self { tint, ..self }
    }
}

/// Converts pixel regions from a sprite sheet or font atlas to normalized UVs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Atlas {
    pub texture: TextureId,
    pub width: u32,
    pub height: u32,
}

impl Atlas {
    pub const fn new(texture: TextureId, width: u32, height: u32) -> Self {
        Self {
            texture,
            width,
            height,
        }
    }

    pub fn uv(self, source: Rect) -> Result<Rect, DrawError> {
        let size = vec2(self.width as f32, self.height as f32);
        if source.is_empty() || source.min().min_element() < 0. || source.max().cmpgt(size).any() {
            return Err(DrawError::InvalidRegion);
        }
        Ok(Rect::from_min_size(
            source.min() / size,
            source.size() / size,
        ))
    }

    pub fn sprite(self, source: Rect, dest: Rect) -> Result<Sprite, DrawError> {
        Ok(Sprite::new(self.texture, dest).with_uv(self.uv(source)?))
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum DrawError {
    UnsupportedBackend,
    Shader(miniquad::ShaderError),
    InvalidViewport,
    InvalidImage,
    InvalidRegion,
    InvalidFont,
    InvalidPolygon,
    TooManyPoints,
    InvalidMesh,
    UnknownTexture(TextureId),
    ReservedTexture,
    TextureIdsExhausted,
}

impl fmt::Display for DrawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedBackend => "draw2d requires OpenGL, GLES or WebGL",
            Self::Shader(err) => return write!(f, "draw2d shader failed: {err}"),
            Self::InvalidViewport => "framebuffer dimensions must be finite positive pixel counts",
            Self::InvalidImage => "invalid RGBA8 data or mismatched texture dimensions",
            Self::InvalidRegion => "atlas region is empty or outside the image",
            Self::InvalidFont => "invalid font metrics or glyph",
            Self::InvalidPolygon => {
                "expected a simple polygon with finite coordinates and nonzero area"
            }
            Self::TooManyPoints => "polygon exceeds the 2048 point triangulation limit",
            Self::InvalidMesh => "invalid indexed triangle mesh or non-finite vertex",
            Self::UnknownTexture(id) => return write!(f, "unknown draw2d texture {}", id.0),
            Self::ReservedTexture => "the built-in atlas is immutable",
            Self::TextureIdsExhausted => "no unused draw2d texture keys remain",
        })
    }
}

impl Error for DrawError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Shader(err) => Some(err),
            _ => None,
        }
    }
}

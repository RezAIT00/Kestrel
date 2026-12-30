use std::{ops::RangeInclusive, sync::Arc};

use glam::{Vec2, Vec4, vec2};

use crate::{
    UiError,
    edit::{Edit, Measure, width},
};

/// Pixel bounds. Hit testing includes the top and left edges only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    pub fn new(min: Vec2, size: Vec2) -> Self {
        Self {
            min,
            max: min + size.max(Vec2::ZERO),
        }
    }

    pub fn size(self) -> Vec2 {
        self.max - self.min
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmplt(self.max).all()
    }

    pub fn is_empty(self) -> bool {
        self.min.cmpge(self.max).any()
    }

    pub fn intersect(self, other: Self) -> Self {
        let min = self.min.max(other.min);
        Self {
            min,
            max: self.max.min(other.max).max(min),
        }
    }

    pub(crate) fn inset(self, by: Vec2) -> Self {
        let d = by.min(self.size() * 0.5);
        Self {
            min: self.min + d,
            max: self.max - d,
        }
    }

    pub(crate) fn translate(&mut self, by: Vec2) {
        self.min += by;
        self.max += by;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// Use the content's preferred size.
    #[default]
    Auto,
    Px(f32),
    /// A percentage of the parent's inner dimension, from 0 to 100.
    Percent(f32),
    /// Share extra main-axis space by weight. Fills the available cross axis.
    Fill(f32),
}

impl From<f32> for Length {
    fn from(value: f32) -> Self {
        Self::Px(value)
    }
}

impl Length {
    fn valid(self) -> bool {
        match self {
            Self::Auto => true,
            Self::Px(px) => valid_size(px),
            Self::Percent(p) => (0.0..=100.0).contains(&p),
            Self::Fill(w) => w.is_finite() && w > 0.0,
        }
    }
}

/// Cross-axis alignment in rows and columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    /// Stretch children with an automatic cross-axis length.
    #[default]
    Stretch,
}

/// Main-axis distribution after flexible sizes have been resolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Align the matching points of a stack and its child, then apply the offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    pub(crate) fn fraction(self) -> Vec2 {
        use Anchor::*;
        match self {
            TopLeft => Vec2::ZERO,
            Top => vec2(0.5, 0.0),
            TopRight => Vec2::X,
            Left => vec2(0.0, 0.5),
            Center => Vec2::splat(0.5),
            Right => vec2(1.0, 0.5),
            BottomLeft => Vec2::Y,
            Bottom => vec2(0.5, 1.0),
            BottomRight => Vec2::ONE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scroll {
    #[default]
    None,
    Horizontal,
    Vertical,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Background {
    #[default]
    Transparent,
    Panel,
    Color(Vec4),
}

/// Container padding is symmetric on each axis. Controls have their own internal
/// padding from the theme. A scroll container always clips to its inner bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub width: Length,
    pub height: Length,
    pub min_size: Vec2,
    pub max_size: Vec2,
    pub padding: Vec2,
    pub gap: f32,
    pub align: Align,
    pub justify: Justify,
    pub anchor: Anchor,
    pub offset: Vec2,
    pub clip: bool,
    pub scroll: Scroll,
    pub background: Background,
    pub foreground: Option<Vec4>,
    pub font_size: Option<f32>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width: Length::Auto,
            height: Length::Auto,
            min_size: Vec2::ZERO,
            max_size: Vec2::splat(f32::INFINITY),
            padding: Vec2::ZERO,
            gap: 0.0,
            align: Align::Stretch,
            justify: Justify::Start,
            anchor: Anchor::TopLeft,
            offset: Vec2::ZERO,
            clip: false,
            scroll: Scroll::None,
            background: Background::Transparent,
            foreground: None,
            font_size: None,
        }
    }
}

// Keep ample headroom for sums of screen-space lengths.
pub(crate) const MAX_PX: f32 = 1.0e9;

fn valid_size(v: f32) -> bool {
    (0.0..=MAX_PX).contains(&v)
}
fn valid_color(v: Vec4) -> bool {
    v.cmpge(Vec4::ZERO).all() && v.cmple(Vec4::ONE).all()
}
fn valid_font(v: f32) -> bool {
    valid_size(v) && v > 0.0
}

impl Style {
    pub(crate) fn valid(self) -> bool {
        self.width.valid()
            && self.height.valid()
            && self.min_size.to_array().into_iter().all(valid_size)
            && self
                .max_size
                .to_array()
                .into_iter()
                .all(|v| valid_size(v) || v == f32::INFINITY)
            && self.min_size.cmple(self.max_size).all()
            && self.padding.to_array().into_iter().all(valid_size)
            && valid_size(self.gap)
            && self.offset.abs().cmple(Vec2::splat(MAX_PX)).all()
            && self.foreground.is_none_or(valid_color)
            && self.font_size.is_none_or(valid_font)
            && !matches!(self.background, Background::Color(c) if !valid_color(c))
    }

    pub(crate) fn length(self, axis: usize) -> Length {
        if axis == 0 { self.width } else { self.height }
    }
}

/// Straight-alpha RGBA colors and dimensions in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub panel: Vec4,
    pub control: Vec4,
    pub hover: Vec4,
    pub pressed: Vec4,
    pub text: Vec4,
    pub accent: Vec4,
    pub focus: Vec4,
    pub selection: Vec4,
    pub disabled_alpha: f32,
    pub font_size: f32,
    pub control_height: f32,
    pub inset: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            panel: Vec4::new(0.056, 0.082, 0.12, 0.97),
            control: Vec4::new(0.115, 0.166, 0.22, 1.0),
            hover: Vec4::new(0.16, 0.24, 0.31, 1.0),
            pressed: Vec4::new(0.08, 0.14, 0.19, 1.0),
            text: Vec4::new(0.94, 0.96, 0.99, 1.0),
            accent: Vec4::new(0.29, 0.87, 0.78, 1.0),
            focus: Vec4::new(1.0, 0.77, 0.28, 1.0),
            selection: Vec4::new(0.19, 0.53, 0.85, 0.64),
            disabled_alpha: 0.45,
            font_size: 16.0,
            control_height: 32.0,
            inset: 8.0,
        }
    }
}

impl Theme {
    pub(crate) fn valid(self) -> bool {
        [
            self.panel,
            self.control,
            self.hover,
            self.pressed,
            self.text,
            self.accent,
            self.focus,
            self.selection,
        ]
        .into_iter()
        .all(valid_color)
            && (0.0..=1.0).contains(&self.disabled_alpha)
            && valid_font(self.font_size)
            && valid_font(self.control_height)
            && valid_size(self.inset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeValue {
    pub min: f32,
    pub max: f32,
    pub value: f32,
    /// None means continuous pointer input and 1% keyboard increments.
    pub step: Option<f32>,
}

impl RangeValue {
    fn valid(self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self.min < self.max
            && self.value.is_finite()
            && self.step.is_none_or(|s| s > 0.0 && s.is_finite())
    }

    pub(crate) fn fraction(self) -> f32 {
        ((self.value as f64 - self.min as f64) / (self.max as f64 - self.min as f64)) as f32
    }

    pub(crate) fn set(&mut self, value: f64) -> bool {
        let lo = self.min as f64;
        let hi = self.max as f64;
        let mut new = value.clamp(lo, hi);
        if let Some(step) = self.step
            && new < hi
        {
            let step = step as f64;
            let snapped = (lo + ((new - lo) / step).round() * step).clamp(lo, hi);
            // The maximum is itself a stop even for an incomplete final step.
            new = if hi - new < (snapped - new).abs() {
                hi
            } else {
                snapped
            };
        }
        let old = self.value;
        self.value = new as f32;
        self.value != old
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Row,
    Column,
    Stack,
}

/// Most captions are one line and need only the original string. Split multiline
/// captions once so changing hover or scroll doesn't allocate text per frame.
#[derive(Clone, Debug)]
pub(crate) struct Caption {
    text: Arc<str>,
    split: Vec<Arc<str>>,
    pub width: Option<f32>,
}

impl Caption {
    pub fn new(text: Arc<str>) -> Self {
        let split = if text.contains('\n') {
            text.split('\n')
                .map(|line| Arc::from(line.trim_end_matches('\r')))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            text,
            split,
            width: None,
        }
    }

    pub fn lines(&self) -> &[Arc<str>] {
        if self.split.is_empty() {
            std::slice::from_ref(&self.text)
        } else {
            &self.split
        }
    }

    pub fn measure(&mut self, measure: &Measure, font: f32) {
        if self.width.is_none() {
            self.width = Some(
                self.lines()
                    .iter()
                    .map(|s| width(measure, s, font))
                    .fold(0.0, f32::max),
            );
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Group(Flow),
    Label(Caption),
    Button(Caption),
    Slider(RangeValue),
    Input(Edit),
}

impl Kind {
    pub(crate) fn interactive(&self) -> bool {
        matches!(self, Self::Button(_) | Self::Slider(_) | Self::Input(_))
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Button(s) | Self::Label(s) => Some(&s.text),
            Self::Input(edit) => Some(&edit.value),
            _ => None,
        }
    }

    pub(crate) fn invalidate_width(&mut self) {
        if let Self::Button(s) | Self::Label(s) = self {
            s.width = None;
        }
    }
}

/// A widget description. `Ui::add` validates it before changing the tree.
/// Length arguments accept bare `f32` values for pixels.
#[derive(Clone, Debug)]
#[must_use]
pub struct Widget {
    pub style: Style,
    pub(crate) kind: Kind,
    pub(crate) name: Option<Arc<str>>,
    pub(crate) enabled: bool,
    pub(crate) visible: bool,
}

impl Widget {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            style: Style::default(),
            name: None,
            enabled: true,
            visible: true,
        }
    }

    pub fn column() -> Self {
        Self::new(Kind::Group(Flow::Column))
    }
    pub fn row() -> Self {
        Self::new(Kind::Group(Flow::Row))
    }
    pub fn stack() -> Self {
        Self::new(Kind::Group(Flow::Stack))
    }
    pub fn label(text: impl Into<Arc<str>>) -> Self {
        Self::new(Kind::Label(Caption::new(text.into())))
    }
    pub fn button(text: impl Into<Arc<str>>) -> Self {
        Self::new(Kind::Button(Caption::new(text.into())))
    }

    /// The name is for accessibility. Use a label for a visible caption.
    pub fn slider(name: impl Into<Arc<str>>, range: RangeInclusive<f32>, value: f32) -> Self {
        Self::new(Kind::Slider(RangeValue {
            min: *range.start(),
            max: *range.end(),
            value,
            step: None,
        }))
        .named(name)
    }

    /// Set the quantization step for a slider. Both endpoints remain reachable.
    pub fn step(mut self, step: f32) -> Self {
        if let Kind::Slider(s) = &mut self.kind {
            s.step = Some(step);
        }
        self
    }

    /// A single-line UTF-8 input with a separate accessible name.
    pub fn text_input(name: impl Into<Arc<str>>, value: impl AsRef<str>) -> Self {
        Self::new(Kind::Input(Edit::new(value.as_ref()))).named(name)
    }

    pub fn named(mut self, name: impl Into<Arc<str>>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.style.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.style.height = height.into();
        self
    }

    pub fn size(self, width: impl Into<Length>, height: impl Into<Length>) -> Self {
        self.width(width).height(height)
    }

    pub fn fill(self) -> Self {
        self.size(Length::Fill(1.0), Length::Fill(1.0))
    }
    pub fn min_size(mut self, min: Vec2) -> Self {
        self.style.min_size = min;
        self
    }
    pub fn max_size(mut self, max: Vec2) -> Self {
        self.style.max_size = max;
        self
    }
    pub fn padding(self, px: f32) -> Self {
        self.padding_xy(px, px)
    }
    pub fn padding_xy(mut self, x: f32, y: f32) -> Self {
        self.style.padding = vec2(x, y);
        self
    }
    pub fn gap(mut self, px: f32) -> Self {
        self.style.gap = px;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.style.align = align;
        self
    }
    pub fn justify(mut self, justify: Justify) -> Self {
        self.style.justify = justify;
        self
    }

    pub fn anchor(mut self, anchor: Anchor, offset: Vec2) -> Self {
        self.style.anchor = anchor;
        self.style.offset = offset;
        self
    }

    pub fn clip(mut self) -> Self {
        self.style.clip = true;
        self
    }
    pub fn scroll(mut self, scroll: Scroll) -> Self {
        self.style.scroll = scroll;
        self
    }
    pub fn panel(mut self) -> Self {
        self.style.background = Background::Panel;
        self
    }
    pub fn background(mut self, color: Vec4) -> Self {
        self.style.background = Background::Color(color);
        self
    }

    pub fn foreground(mut self, color: Vec4) -> Self {
        self.style.foreground = Some(color);
        self
    }
    pub fn font_size(mut self, size: f32) -> Self {
        self.style.font_size = Some(size);
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub(crate) fn validate_style(&self, style: Style) -> Result<(), UiError> {
        if !style.valid() {
            return Err(UiError::InvalidStyle);
        }
        if !matches!(self.kind, Kind::Group(_)) && style.scroll != Scroll::None {
            return Err(UiError::NotContainer);
        }
        Ok(())
    }

    pub(crate) fn validate(&mut self) -> Result<(), UiError> {
        self.validate_style(self.style)?;
        if let Kind::Slider(s) = &mut self.kind {
            if !s.valid() {
                return Err(UiError::InvalidRange);
            }
            s.set(s.value as f64);
        }
        Ok(())
    }
}

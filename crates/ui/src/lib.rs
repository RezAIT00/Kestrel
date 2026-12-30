#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod edit;
mod event;
mod layout;
mod paint;
mod semantics;
mod widget;

use std::{
    fmt,
    ops::{Index, IndexMut, Range},
    sync::Arc,
};

use glam::Vec2;
use unicode_segmentation::UnicodeSegmentation;

use edit::{Edit, Measure};
use widget::{Kind, MAX_PX};

pub use event::{Action, Event, Key, Modifiers};
pub use paint::DrawCommand;
pub use semantics::{AccessAction, Role, Semantics};
pub use widget::{
    Align, Anchor, Background, Justify, Length, RangeValue, Rect, Scroll, Style, Theme, Widget,
};

/// A stable handle local to its originating `Ui`. Removed handles stay invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    slot: usize,
    generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiError {
    InvalidId,
    Root,
    NotContainer,
    DepthLimit,
    InvalidStyle,
    InvalidRange,
    InvalidValue,
    WrongKind,
    NotFocusable,
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidId => "unknown or removed widget",
            Self::Root => "the viewport root is fixed",
            Self::NotContainer => "expected a stack, row or column",
            Self::DepthLimit => "the UI supports up to 128 levels below the root",
            Self::InvalidStyle => "invalid layout dimensions, theme or colors",
            Self::InvalidRange => {
                "slider needs a finite, increasing range, finite value and positive step"
            }
            Self::InvalidValue => "expected a finite value",
            Self::WrongKind => "operation is unsupported on this widget",
            Self::NotFocusable => "widget is hidden, disabled or not interactive",
        })
    }
}

impl std::error::Error for UiError {}

struct Node {
    widget: Widget,
    parent: Option<Id>,
    children: Vec<Id>,
    depth: u8,
    // Computed during layout.
    shown: bool,
    enabled: bool,
    preferred: Vec2,
    bounds: Rect,
    clip: Rect,
    scroll: Vec2,
    max_scroll: Vec2,
}

impl Node {
    fn new(widget: Widget, parent: Option<Id>, depth: u8) -> Self {
        Self {
            widget,
            parent,
            children: Vec::new(),
            depth,
            shown: false,
            enabled: false,
            preferred: Vec2::ZERO,
            bounds: Rect::default(),
            clip: Rect::default(),
            scroll: Vec2::ZERO,
            max_scroll: Vec2::ZERO,
        }
    }

    fn focusable(&self) -> bool {
        self.shown && self.enabled && self.widget.kind.interactive()
    }

    fn font(&self, theme: &Theme) -> f32 {
        self.widget.style.font_size.unwrap_or(theme.font_size)
    }

    fn control_view(&self, theme: &Theme) -> Rect {
        self.bounds.inset(Vec2::X * theme.inset)
    }

    fn content(&self) -> Rect {
        self.bounds.inset(self.widget.style.padding)
    }

    fn reveal_caret(&mut self, theme: &Theme, measure: &Measure) {
        let view = self.control_view(theme);
        let size = self.font(theme);
        if let Kind::Input(edit) = &mut self.widget.kind {
            edit.reveal(view.size().x, measure, size);
        }
    }
}

#[derive(Default)]
struct Arena {
    slots: Vec<(u32, Option<Node>)>,
    free: Vec<usize>,
}

impl Arena {
    fn insert(&mut self, node: Node) -> Id {
        if let Some(slot) = self.free.pop() {
            self.slots[slot].1 = Some(node);
            Id {
                slot,
                generation: self.slots[slot].0,
            }
        } else {
            let slot = self.slots.len();
            self.slots.push((0, Some(node)));
            Id {
                slot,
                generation: 0,
            }
        }
    }

    fn get(&self, id: Id) -> Option<&Node> {
        let (generation, node) = self.slots.get(id.slot)?;
        if *generation == id.generation {
            node.as_ref()
        } else {
            None
        }
    }

    fn require(&self, id: Id) -> Result<&Node, UiError> {
        self.get(id).ok_or(UiError::InvalidId)
    }

    fn remove_tree(&mut self, id: Id) {
        let (generation, slot) = &mut self.slots[id.slot];
        let node = slot.take().expect("live tree node");
        if let Some(next) = generation.checked_add(1) {
            *generation = next;
            self.free.push(id.slot);
        }
        for child in node.children {
            self.remove_tree(child);
        }
    }
}

// Internal edges are always live. Public handles are checked before indexing.
impl Index<Id> for Arena {
    type Output = Node;
    fn index(&self, id: Id) -> &Node {
        self.get(id).expect("live tree edge")
    }
}

impl IndexMut<Id> for Arena {
    fn index_mut(&mut self, id: Id) -> &mut Node {
        debug_assert!(self.get(id).is_some());
        self.slots[id.slot].1.as_mut().expect("live tree edge")
    }
}

/// Retained tree with one primary pointer and one keyboard focus. Geometry is
/// updated lazily before the next hit test, draw or layout query.
pub struct Ui {
    nodes: Arena,
    root: Id,
    viewport: Vec2,
    theme: Theme,
    measure: Box<Measure>,
    order: Vec<Id>,
    layout_dirty: bool,
    paint_dirty: bool,
    commands: Vec<DrawCommand>,
    actions: Vec<Action>,
    focus: Option<Id>,
    capture: Option<Id>,
    pointer: Option<Vec2>,
    hover: Option<Id>,
}

fn viewport_size(size: Vec2) -> Vec2 {
    let clean = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, MAX_PX)
        } else {
            0.0
        }
    };
    Vec2::new(clean(size.x), clean(size.y))
}

impl Ui {
    /// The fixed root is a transparent, viewport-sized stack.
    pub fn new(viewport: Vec2) -> Self {
        let mut nodes = Arena::default();
        let root = nodes.insert(Node::new(Widget::stack(), None, 0));
        Self {
            nodes,
            root,
            viewport: viewport_size(viewport),
            theme: Theme::default(),
            measure: Box::new(|text, size| text.graphemes(true).count() as f32 * size * 0.75),
            order: Vec::new(),
            layout_dirty: true,
            paint_dirty: true,
            commands: Vec::new(),
            actions: Vec::new(),
            focus: None,
            capture: None,
            pointer: None,
            hover: None,
        }
    }

    pub fn root(&self) -> Id {
        self.root
    }
    pub fn viewport(&self) -> Vec2 {
        self.viewport
    }
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Negative or non-finite axes collapse to zero.
    pub fn resize(&mut self, viewport: Vec2) {
        let size = viewport_size(viewport);
        if size != self.viewport {
            self.viewport = size;
            self.layout_dirty = true;
        }
    }

    pub fn set_theme(&mut self, theme: Theme) -> Result<(), UiError> {
        if !theme.valid() {
            return Err(UiError::InvalidStyle);
        }
        if self.theme.font_size != theme.font_size {
            self.invalidate_widths();
        }
        self.theme = theme;
        self.layout_dirty = true;
        Ok(())
    }

    /// Supply the renderer's single-line advance, including trailing spaces.
    /// Prefix advances should be non-decreasing for caret hit tests.
    pub fn set_text_measure(&mut self, measure: impl Fn(&str, f32) -> f32 + 'static) {
        self.measure = Box::new(measure);
        self.invalidate_widths();
        self.layout_dirty = true;
    }

    fn invalidate_widths(&mut self) {
        for (_, node) in &mut self.nodes.slots {
            if let Some(node) = node {
                node.widget.kind.invalidate_width();
            }
        }
    }

    pub fn add(&mut self, parent: Id, mut widget: Widget) -> Result<Id, UiError> {
        let node = self.nodes.require(parent)?;
        if !matches!(node.widget.kind, Kind::Group(_)) {
            return Err(UiError::NotContainer);
        }
        if node.depth >= 128 {
            return Err(UiError::DepthLimit);
        }
        widget.validate()?;
        let id = self
            .nodes
            .insert(Node::new(widget, Some(parent), node.depth + 1));
        self.nodes[parent].children.push(id);
        self.layout_dirty = true;
        Ok(id)
    }

    fn editable(&self, id: Id) -> Result<&Node, UiError> {
        if id == self.root {
            return Err(UiError::Root);
        }
        self.nodes.require(id)
    }

    fn within(&self, mut child: Option<Id>, ancestor: Id) -> bool {
        while let Some(id) = child {
            if id == ancestor {
                return true;
            }
            child = self.nodes[id].parent;
        }
        false
    }

    fn deactivate(&mut self, id: Id) {
        if self.within(self.focus, id) {
            self.focus = None;
        }
        if self.within(self.capture, id) {
            self.capture = None;
        }
        if self.within(self.hover, id) {
            self.hover = None;
        }
    }

    /// Remove an entire subtree. Queued actions retain their original IDs.
    pub fn remove(&mut self, id: Id) -> Result<(), UiError> {
        let parent = self.editable(id)?.parent.expect("non-root node");
        self.deactivate(id);
        self.nodes[parent].children.retain(|child| *child != id);
        self.nodes.remove_tree(id);
        self.layout_dirty = true;
        Ok(())
    }

    pub fn set_visible(&mut self, id: Id, visible: bool) -> Result<(), UiError> {
        if self.editable(id)?.widget.visible != visible {
            if !visible {
                self.deactivate(id);
            }
            self.nodes[id].widget.visible = visible;
            self.layout_dirty = true;
        }
        Ok(())
    }

    pub fn set_enabled(&mut self, id: Id, enabled: bool) -> Result<(), UiError> {
        if self.editable(id)?.widget.enabled != enabled {
            if !enabled {
                self.deactivate(id);
            }
            self.nodes[id].widget.enabled = enabled;
            self.layout_dirty = true;
        }
        Ok(())
    }

    pub fn style(&self, id: Id) -> Option<Style> {
        Some(self.nodes.get(id)?.widget.style)
    }

    pub fn set_style(&mut self, id: Id, style: Style) -> Result<(), UiError> {
        let widget = &self.editable(id)?.widget;
        widget.validate_style(style)?;
        if widget.style != style {
            if widget.style.font_size != style.font_size {
                self.nodes[id].widget.kind.invalidate_width();
            }
            self.nodes[id].widget.style = style;
            self.layout_dirty = true;
        }
        Ok(())
    }

    pub fn text(&self, id: Id) -> Option<&str> {
        self.nodes.get(id)?.widget.kind.text()
    }

    /// Programmatic updates do not emit actions. Changing an input's value
    /// collapses its selection at the end.
    pub fn set_text(&mut self, id: Id, text: impl AsRef<str>) -> Result<(), UiError> {
        let text = text.as_ref();
        if self.nodes.require(id)?.widget.kind.text() == Some(text) {
            return Ok(());
        }
        match &mut self.nodes[id].widget.kind {
            Kind::Button(s) | Kind::Label(s) => {
                *s = widget::Caption::new(Arc::from(text));
                self.layout_dirty = true;
            }
            Kind::Input(edit) => {
                *edit = Edit::new(text);
                self.refresh_edit(id);
            }
            _ => return Err(UiError::WrongKind),
        }
        Ok(())
    }

    pub fn value(&self, id: Id) -> Option<f32> {
        if let Kind::Slider(range) = &self.nodes.get(id)?.widget.kind {
            Some(range.value)
        } else {
            None
        }
    }

    /// Clamp and quantize a slider value without emitting an action.
    pub fn set_value(&mut self, id: Id, value: f32) -> Result<(), UiError> {
        self.nodes.require(id)?;
        if !value.is_finite() {
            return Err(UiError::InvalidValue);
        }
        let Kind::Slider(range) = &mut self.nodes[id].widget.kind else {
            return Err(UiError::WrongKind);
        };
        self.paint_dirty |= range.set(value as f64);
        Ok(())
    }

    /// Sorted UTF-8 byte indices, always on extended grapheme boundaries.
    pub fn selection(&self, id: Id) -> Option<Range<usize>> {
        if let Kind::Input(edit) = &self.nodes.get(id)?.widget.kind {
            Some(edit.selection())
        } else {
            None
        }
    }

    /// Unclipped screen bounds of a visible node, even if scrolled offscreen.
    pub fn rect(&mut self, id: Id) -> Option<Rect> {
        self.layout();
        let node = self.nodes.get(id)?;
        node.shown.then_some(node.bounds)
    }

    /// Intersection of the node's bounds with its inherited clip.
    pub fn visible_rect(&mut self, id: Id) -> Option<Rect> {
        self.layout();
        let node = self.nodes.get(id)?;
        let rect = node.bounds.intersect(node.clip);
        (node.shown && !rect.is_empty()).then_some(rect)
    }
}

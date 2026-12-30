use std::sync::Arc;

use glam::{Vec2, Vec4, vec2};

use crate::{Arena, Background, Id, Kind, Measure, Node, Rect, Scroll, Theme, Ui};

/// Ordered straight-alpha primitives. Each `clip` is a complete, absolute
/// scissor rectangle in the same top-left coordinate space as the primitive.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    Rect {
        rect: Rect,
        color: Vec4,
        clip: Rect,
    },
    /// Top-left line origin. `size` is the line height in pixels.
    Text {
        position: Vec2,
        text: Arc<str>,
        size: f32,
        color: Vec4,
        clip: Rect,
    },
}

impl DrawCommand {
    pub fn clip(&self) -> Rect {
        match self {
            Self::Rect { clip, .. } | Self::Text { clip, .. } => *clip,
        }
    }
}

impl Ui {
    /// Reuses both the command buffer and text storage. Calling again without
    /// changes returns the same slice without measuring or traversing the tree.
    pub fn draw_commands(&mut self) -> &[DrawCommand] {
        self.layout();
        if self.paint_dirty {
            self.commands.clear();
            Painter {
                commands: &mut self.commands,
                theme: &self.theme,
                measure: &*self.measure,
                focus: self.focus,
                hover: self.hover,
                capture: self.capture,
            }
            .paint(&self.nodes, self.root);
            self.paint_dirty = false;
        }
        &self.commands
    }
}

struct Painter<'a> {
    commands: &'a mut Vec<DrawCommand>,
    theme: &'a Theme,
    measure: &'a Measure,
    focus: Option<Id>,
    hover: Option<Id>,
    capture: Option<Id>,
}

impl Painter<'_> {
    fn rect(&mut self, rect: Rect, color: Vec4, clip: Rect) {
        if color.w > 0.0 && !rect.intersect(clip).is_empty() {
            self.commands.push(DrawCommand::Rect { rect, color, clip });
        }
    }

    fn text(&mut self, position: Vec2, text: &Arc<str>, size: f32, color: Vec4, clip: Rect) {
        if !text.is_empty()
            && color.w > 0.0
            && !clip.is_empty()
            && position.y < clip.max.y
            && position.y + size > clip.min.y
        {
            self.commands.push(DrawCommand::Text {
                position,
                text: text.clone(),
                size,
                color,
                clip,
            });
        }
    }

    fn paint(&mut self, nodes: &Arena, id: Id) {
        let node = &nodes[id];
        if !node.shown || node.clip.is_empty() {
            return;
        }
        let bounds = node.bounds;
        let clip = bounds.intersect(node.clip);
        let style = node.widget.style;
        let theme = self.theme;
        let tint = |mut c: Vec4| {
            if !node.enabled {
                c.w *= theme.disabled_alpha;
            }
            c
        };
        if !clip.is_empty() {
            let bg = match style.background {
                Background::Panel => Some(theme.panel),
                Background::Color(c) => Some(c),
                Background::Transparent if node.widget.kind.interactive() => Some(theme.control),
                _ => None,
            };
            if let Some(mut bg) = bg {
                if node.focusable() {
                    if self.capture == Some(id) {
                        bg = theme.pressed;
                    } else if self.hover == Some(id) {
                        bg = theme.hover;
                    }
                }
                self.rect(bounds, tint(bg), clip);
            }
            let text = tint(style.foreground.unwrap_or(theme.text));
            let font = node.font(theme);
            let center = bounds.min + 0.5 * bounds.size();
            let view = node.control_view(theme);
            let y = center.y - 0.5 * font;
            match &node.widget.kind {
                Kind::Group(_) => {}
                Kind::Label(caption) | Kind::Button(caption) => {
                    let lines = caption.lines();
                    let x = if matches!(node.widget.kind, Kind::Button(_)) {
                        (center.x - 0.5 * caption.width.unwrap_or_default()).max(bounds.min.x)
                    } else {
                        bounds.min.x
                    };
                    let top = (center.y - 0.5 * font * lines.len() as f32).max(bounds.min.y);
                    for (line, s) in lines.iter().enumerate() {
                        self.text(vec2(x, top + font * line as f32), s, font, text, clip);
                    }
                }
                Kind::Slider(range) => {
                    let accent = tint(style.foreground.unwrap_or(theme.accent));
                    let track = vec2(view.min.x, center.y - 2.0);
                    let w = view.size().x;
                    let filled = w * range.fraction();
                    self.rect(Rect::new(track, vec2(w, 4.0)), tint(theme.panel), clip);
                    self.rect(Rect::new(track, vec2(filled, 4.0)), accent, clip);
                    let thumb = vec2(view.min.x + filled - 3.0, center.y - 8.0);
                    self.rect(Rect::new(thumb, vec2(6.0, 16.0)), accent, clip);
                }
                Kind::Input(edit) => {
                    let inner = clip.intersect(view);
                    let x = view.min.x - edit.offset;
                    let advance = |byte| edit.advance(byte, self.measure, font);
                    let selected = edit.selection();
                    if self.focus == Some(id) && !selected.is_empty() {
                        let start = advance(selected.start);
                        let w = advance(selected.end) - start;
                        self.rect(
                            Rect::new(vec2(x + start, y), vec2(w, font)),
                            theme.selection,
                            inner,
                        );
                    }
                    self.text(vec2(x, y), &edit.value, font, text, inner);
                    if self.focus == Some(id) {
                        let caret = vec2(x + advance(edit.caret_byte()), y);
                        self.rect(Rect::new(caret, vec2(1.0, font)), text, inner);
                    }
                }
            }
            if self.focus == Some(id) {
                // A one-pixel outline keeps the backend limited to two primitives.
                for axis in 0..2 {
                    let mut size = bounds.size();
                    size[axis] = size[axis].min(1.0);
                    self.rect(Rect::new(bounds.min, size), theme.focus, clip);
                    self.rect(Rect::new(bounds.max - size, size), theme.focus, clip);
                }
            }
        }
        // Unclipped children may extend outside the parent.
        for &child in &node.children {
            self.paint(nodes, child);
        }
        if style.scroll != Scroll::None {
            self.scroll_indicators(node, clip, tint(theme.accent));
        }
    }

    fn scroll_indicators(&mut self, node: &Node, clip: Rect, color: Vec4) {
        let view = node.content();
        for axis in 0..2 {
            let max = node.max_scroll[axis];
            if max <= 0.0 {
                continue;
            }
            let length = view.size()[axis];
            let mut size = Vec2::splat(2.0);
            size[axis] = (length * length / (length + max)).max(6.0).min(length);
            let mut p = view.min;
            p[1 - axis] = view.max[1 - axis] - 2.0;
            p[axis] += (length - size[axis]) * (node.scroll[axis] / max);
            self.rect(Rect::new(p, size), color, clip.intersect(view));
        }
    }
}

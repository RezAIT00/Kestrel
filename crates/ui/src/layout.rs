use glam::{Vec2, vec2};

use crate::{
    Align, Arena, Id, Justify, Kind, Length, Node, Rect, Scroll, Ui, UiError, widget::Flow,
};

impl Flow {
    fn axis(self) -> Option<usize> {
        match self {
            Self::Row => Some(0),
            Self::Column => Some(1),
            Self::Stack => None,
        }
    }
}

impl Node {
    fn resolve(&self, axis: usize, available: f32, flex: bool, stretch: bool) -> f32 {
        let style = self.widget.style;
        let size = match style.length(axis) {
            Length::Auto if stretch => available,
            Length::Auto => self.preferred[axis],
            Length::Px(px) => px,
            Length::Percent(p) => available * (p / 100.0),
            Length::Fill(_) if flex => 0.0,
            Length::Fill(_) => available,
        };
        size.clamp(style.min_size[axis], style.max_size[axis])
    }

    fn offset_to_reveal(&self, target: Rect) -> Vec2 {
        let view = self.content();
        let mut delta = Vec2::ZERO;
        for axis in 0..2 {
            if target.min[axis] < view.min[axis] || target.size()[axis] > view.size()[axis] {
                delta[axis] = target.min[axis] - view.min[axis];
            } else if target.max[axis] > view.max[axis] {
                delta[axis] = target.max[axis] - view.max[axis];
            }
        }
        (self.scroll + delta).clamp(Vec2::ZERO, self.max_scroll)
    }
}

impl Ui {
    pub(crate) fn layout(&mut self) {
        if !self.layout_dirty {
            return;
        }
        self.layout_dirty = false;
        self.paint_dirty = true;
        for id in self.order.drain(..) {
            if self.nodes.get(id).is_some() {
                self.nodes[id].shown = false;
            }
        }
        self.visit(self.root, true);
        for &id in self.order.iter().rev() {
            let node = &mut self.nodes[id];
            let font = node.font(&self.theme);
            if let Kind::Label(caption) | Kind::Button(caption) = &mut node.widget.kind {
                caption.measure(&*self.measure, font);
            }
            let preferred = self.measure_node(id);
            self.nodes[id].preferred = preferred;
        }
        let viewport = Rect::new(Vec2::ZERO, self.viewport);
        self.nodes[self.root].bounds = viewport;
        self.nodes[self.root].clip = viewport;
        for &id in &self.order {
            if let Kind::Group(flow) = self.nodes[id].widget.kind {
                self.nodes.arrange(id, flow);
            } else if matches!(self.nodes[id].widget.kind, Kind::Input(_)) {
                self.nodes[id].reveal_caret(&self.theme, &*self.measure);
            }
        }
        self.hover = self.pointer.and_then(|p| self.hit(p));
        if self.focus.is_some_and(|id| !self.can_focus(id)) {
            self.focus = None;
        }
    }

    fn visit(&mut self, id: Id, parent_enabled: bool) {
        let node = &mut self.nodes[id];
        if !node.widget.visible {
            return;
        }
        node.shown = true;
        let enabled = parent_enabled && node.widget.enabled;
        node.enabled = enabled;
        self.order.push(id);
        for i in 0..node.children.len() {
            let child = self.nodes[id].children[i];
            self.visit(child, enabled);
        }
    }

    fn measure_node(&self, id: Id) -> Vec2 {
        let node = &self.nodes[id];
        let style = node.widget.style;
        let size = node.font(&self.theme);
        let height = self.theme.control_height.max(size + 4.0);
        let mut natural = match &node.widget.kind {
            Kind::Label(s) => vec2(s.width.unwrap_or_default(), s.lines().len() as f32 * size),
            Kind::Button(s) => vec2(
                s.width.unwrap_or_default() + self.theme.inset * 2.0,
                height.max(s.lines().len() as f32 * size + 4.0),
            ),
            Kind::Input(_) => vec2(12.0 * size + 2.0 * self.theme.inset, height),
            Kind::Slider(_) => vec2(9.0 * size + 2.0 * self.theme.inset, height),
            Kind::Group(flow) => {
                let mut extent = Vec2::ZERO;
                let mut first = true;
                for &child in &node.children {
                    let child = &self.nodes[child];
                    if !child.shown {
                        continue;
                    }
                    if let Some(main) = flow.axis() {
                        extent[main] += child.preferred[main] + if first { 0.0 } else { style.gap };
                        extent[1 - main] = extent[1 - main].max(child.preferred[1 - main]);
                    } else {
                        extent = extent.max(child.preferred);
                    }
                    first = false;
                }
                extent + 2.0 * style.padding
            }
        };
        // Resolve explicit pixels now. Percentages and weights need final parent bounds.
        for axis in 0..2 {
            if let Length::Px(px) = style.length(axis) {
                natural[axis] = px;
            }
        }
        natural.clamp(style.min_size, style.max_size)
    }

    /// Scroll offsets increase toward the bottom right. The requested offset
    /// is clamped to the content extent. Returns the effective offset.
    pub fn scroll_to(&mut self, id: Id, offset: Vec2) -> Result<Vec2, UiError> {
        if !offset.is_finite() {
            return Err(UiError::InvalidValue);
        }
        self.layout();
        let node = self.nodes.require(id)?;
        if node.widget.style.scroll == Scroll::None {
            return Err(UiError::WrongKind);
        }
        if !node.shown {
            return Err(UiError::NotFocusable);
        }
        let offset = offset.clamp(Vec2::ZERO, node.max_scroll);
        self.set_scroll(id, offset);
        Ok(offset)
    }

    pub fn scroll_offset(&mut self, id: Id) -> Option<Vec2> {
        self.scroll_geometry(id).map(|n| n.scroll)
    }

    pub fn max_scroll(&mut self, id: Id) -> Option<Vec2> {
        self.scroll_geometry(id).map(|n| n.max_scroll)
    }

    fn scroll_geometry(&mut self, id: Id) -> Option<&Node> {
        self.layout();
        let n = self.nodes.get(id)?;
        (n.shown && n.widget.style.scroll != Scroll::None).then_some(n)
    }

    fn set_scroll(&mut self, id: Id, offset: Vec2) -> Vec2 {
        let node = &mut self.nodes[id];
        let moved = offset - node.scroll;
        if moved != Vec2::ZERO {
            node.scroll = offset;
            self.layout_dirty = true;
        }
        moved
    }

    /// Bubble unconsumed pixels to enclosing scroll views on each axis.
    pub(crate) fn wheel(&mut self, target: Option<Id>, mut remaining: Vec2) -> bool {
        let mut current = target;
        let mut consumed = false;
        while let Some(id) = current {
            let node = &self.nodes[id];
            current = node.parent;
            if node.enabled && node.widget.style.scroll != Scroll::None {
                let new = (node.scroll + remaining).clamp(Vec2::ZERO, node.max_scroll);
                let moved = self.set_scroll(id, new);
                consumed |= moved != Vec2::ZERO;
                remaining -= moved;
            }
        }
        consumed
    }

    // Exclude completely clipped controls from tab traversal, except when
    // scrolling could bring them into view. The common visible path is O(1).
    pub(crate) fn can_focus(&self, id: Id) -> bool {
        let node = &self.nodes[id];
        if !node.focusable() || node.bounds.is_empty() {
            return false;
        }
        if !node.bounds.intersect(node.clip).is_empty() {
            return true;
        }
        let mut target = node.bounds;
        let mut current = node.parent;
        while let Some(parent) = current {
            let ancestor = &self.nodes[parent];
            current = ancestor.parent;
            let style = ancestor.widget.style;
            if style.scroll != Scroll::None {
                target.translate(ancestor.scroll - ancestor.offset_to_reveal(target));
            }
            if style.clip || style.scroll != Scroll::None || parent == self.root {
                target = target.intersect(ancestor.content());
                if target.is_empty() {
                    return false;
                }
            }
        }
        true
    }

    /// Reveal a focused control from the innermost scroll view outward.
    pub(crate) fn reveal(&mut self, id: Id) {
        let mut target = self.nodes[id].bounds;
        let mut current = self.nodes[id].parent;
        while let Some(parent) = current {
            let node = &self.nodes[parent];
            current = node.parent;
            if node.widget.style.scroll != Scroll::None {
                let view = node.content();
                let offset = node.offset_to_reveal(target);
                target.translate(-self.set_scroll(parent, offset));
                target = target.intersect(view);
            } else if node.widget.style.clip {
                target = target.intersect(node.content());
            }
        }
    }
}

impl Arena {
    fn arrange(&mut self, id: Id, flow: Flow) {
        let style = self[id].widget.style;
        let inner = self[id].content();
        let available = inner.size();
        let axis = flow.axis();
        let len = self[id].children.len();
        let mut count = 0usize;
        let mut used = 0.0;
        let mut flexible = false;

        // Size all children before placement so alignment can use actual slack.
        for i in 0..len {
            let child = self[id].children[i];
            let node = &mut self[child];
            if !node.shown {
                continue;
            }
            count += 1;
            let mut size = Vec2::ZERO;
            for a in 0..2 {
                let stretch = axis == Some(1 - a) && style.align == Align::Stretch;
                size[a] = node.resolve(a, available[a], axis == Some(a), stretch);
            }
            if let Some(main) = axis {
                used += size[main];
                flexible |= matches!(node.widget.style.length(main), Length::Fill(_));
            }
            node.bounds = Rect::new(Vec2::ZERO, size);
        }

        let mut gap = style.gap;
        let mut cursor = 0.0;
        if let Some(main) = axis {
            used += gap * count.saturating_sub(1) as f32;
            let mut slack = (available[main] - used).max(0.0);
            if flexible && slack > 0.0 {
                slack = self.distribute(id, main, slack);
            }
            match style.justify {
                Justify::Start => {}
                Justify::Center => cursor = slack * 0.5,
                Justify::End => cursor = slack,
                Justify::SpaceBetween if count > 1 => gap += slack / (count - 1) as f32,
                Justify::SpaceBetween => {}
            }
        }

        let mut overflow = Vec2::ZERO;
        let mut clip = self[id].clip;
        if style.clip || style.scroll != Scroll::None {
            clip = clip.intersect(inner);
        }
        for i in 0..len {
            let child = self[id].children[i];
            let node = &mut self[child];
            if !node.shown {
                continue;
            }
            let size = node.bounds.size();
            let slack = available - size;
            let offset = if let Some(main) = axis {
                let mut p = Vec2::ZERO;
                p[main] = cursor;
                cursor += size[main] + gap;
                p[1 - main] = slack[1 - main].max(0.0)
                    * match style.align {
                        Align::Start | Align::Stretch => 0.0,
                        Align::Center => 0.5,
                        Align::End => 1.0,
                    };
                p
            } else {
                let child_style = node.widget.style;
                slack * child_style.anchor.fraction() + child_style.offset
            };
            node.bounds = Rect::new(inner.min + offset, size);
            node.clip = clip;
            overflow = overflow.max(offset + size - available);
        }
        let node = &mut self[id];
        node.max_scroll = match style.scroll {
            Scroll::None => Vec2::ZERO,
            Scroll::Vertical => Vec2::Y * overflow.y,
            Scroll::Horizontal => Vec2::X * overflow.x,
            Scroll::Both => overflow,
        };
        node.scroll = node.scroll.min(node.max_scroll);
        let scroll = node.scroll;
        if scroll != Vec2::ZERO {
            for i in 0..len {
                let child = self[id].children[i];
                if self[child].shown {
                    self[child].bounds.translate(-scroll);
                }
            }
        }
    }

    /// Reserve minima first. Each pass freezes at least one capped child
    /// or divides all remaining space without allocating a scratch vector.
    fn distribute(&mut self, id: Id, axis: usize, mut extra: f32) -> f32 {
        let weight = |node: &Node| {
            let style = node.widget.style;
            if node.shown
                && node.bounds.max[axis] < style.max_size[axis]
                && let Length::Fill(w) = style.length(axis)
            {
                return w as f64;
            }
            0.0
        };
        while extra > 0.0 {
            let sum: f64 = self[id]
                .children
                .iter()
                .map(|&child| weight(&self[child]))
                .sum();
            if sum == 0.0 {
                break;
            }
            let unit = extra as f64 / sum;
            let mut capped = false;
            for i in 0..self[id].children.len() {
                let child = self[id].children[i];
                let node = &mut self[child];
                let w = weight(node);
                if w == 0.0 {
                    continue;
                }
                let room = node.widget.style.max_size[axis] - node.bounds.max[axis];
                if room as f64 <= unit * w {
                    node.bounds.max[axis] = node.widget.style.max_size[axis];
                    extra = (extra - room).max(0.0);
                    capped = true;
                }
            }
            if !capped {
                for i in 0..self[id].children.len() {
                    let child = self[id].children[i];
                    let node = &mut self[child];
                    node.bounds.max[axis] += (unit * weight(node)) as f32;
                }
                return 0.0;
            }
        }
        extra
    }
}

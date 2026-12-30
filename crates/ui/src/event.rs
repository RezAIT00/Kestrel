use glam::Vec2;

use crate::{Background, Id, Kind, RangeValue, Scroll, Ui, UiError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    /// Control, or Command on platforms that use it for editing shortcuts.
    pub shortcut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    Enter,
    Space,
    Escape,
    Home,
    End,
    Left,
    Right,
    Up,
    Down,
    Backspace,
    Delete,
    A,
    C,
    X,
}

/// One primary pointer. Forward committed text (including paste) separately
/// from key presses. Send `Blur` on host focus loss.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    PointerMove(Vec2),
    PointerDown(Vec2),
    PointerUp(Vec2),
    PointerCancel,
    /// Pixel delta. Positive values scroll right and down.
    Scroll {
        position: Vec2,
        delta: Vec2,
    },
    KeyDown {
        key: Key,
        modifiers: Modifiers,
    },
    Text(String),
    Blur,
}

impl Event {
    pub fn key(key: Key) -> Self {
        Self::KeyDown {
            key,
            modifiers: Modifiers::default(),
        }
    }
}

/// User-initiated actions in dispatch order. Read the current input value via
/// `Ui::text`. The host owns the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Clicked(Id),
    SliderChanged(Id, f32),
    TextChanged(Id),
    Submitted(Id),
    Copy(String),
}

impl Ui {
    pub fn drain_actions(&mut self) -> impl Iterator<Item = Action> + '_ {
        self.actions.drain(..)
    }

    pub fn focused(&self) -> Option<Id> {
        self.focus
    }
    pub fn captured(&self) -> Option<Id> {
        self.capture
    }

    pub fn hovered(&mut self) -> Option<Id> {
        self.layout();
        self.hover
    }

    pub fn hit_test(&mut self, point: Vec2) -> Option<Id> {
        self.layout();
        self.hit(point)
    }

    // Reverse paint order. Disabled controls and opaque panels shield widgets
    // underneath. Passive labels and transparent layout groups allow passthrough.
    pub(crate) fn hit(&self, point: Vec2) -> Option<Id> {
        self.order.iter().rev().copied().find(|&id| {
            let node = &self.nodes[id];
            let style = node.widget.style;
            (node.widget.kind.interactive()
                || style.scroll != Scroll::None
                || style.background != Background::Transparent)
                && node.bounds.contains(point)
                && node.clip.contains(point)
        })
    }

    pub fn clear_focus(&mut self) {
        self.paint_dirty |= self.focus.take().is_some();
    }

    /// Direct focus and keyboard traversal both reveal the control inside
    /// enclosing scroll views. Pointer focus preserves the view during a drag.
    pub fn focus(&mut self, id: Id) -> Result<(), UiError> {
        self.layout();
        self.nodes.require(id)?;
        if !self.can_focus(id) {
            return Err(UiError::NotFocusable);
        }
        if self.capture != Some(id) {
            self.capture = None;
        }
        self.focus = Some(id);
        self.paint_dirty = true;
        self.reveal(id);
        Ok(())
    }

    fn tab(&mut self, backwards: bool) -> bool {
        let len = self.order.len();
        let start = self
            .focus
            .and_then(|id| self.order.iter().position(|&item| item == id))
            .unwrap_or(0);
        for step in 1..=len {
            let i = if backwards {
                start + len - step
            } else {
                start + step
            };
            let id = self.order[i % len];
            if self.can_focus(id) {
                return self.focus(id).is_ok();
            }
        }
        false
    }

    /// Dispatch immediately, returning whether the UI consumed this event.
    /// Drain actions regularly to reuse the event buffer.
    pub fn handle(&mut self, event: Event) -> bool {
        self.layout();
        match event {
            Event::Blur => {
                let was_focused = self.focus.is_some();
                self.clear_focus();
                self.cancel() || was_focused
            }
            Event::PointerCancel => self.cancel(),
            Event::PointerMove(p) if p.is_finite() => {
                self.point(p);
                if let Some(id) = self.capture {
                    self.drag(id, p, true);
                }
                self.capture.is_some() || self.hover.is_some()
            }
            Event::PointerDown(p) if p.is_finite() => {
                self.point(p);
                self.capture = None;
                self.clear_focus();
                if let Some(id) = self.hover
                    && self.nodes[id].focusable()
                {
                    self.capture = Some(id);
                    self.focus = Some(id);
                    self.paint_dirty = true;
                    self.drag(id, p, false);
                }
                self.hover.is_some()
            }
            Event::PointerUp(p) if p.is_finite() => {
                self.point(p);
                let Some(id) = self.capture.take() else {
                    return false;
                };
                self.paint_dirty = true;
                self.drag(id, p, true);
                if self.hover == Some(id) && matches!(self.nodes[id].widget.kind, Kind::Button(_)) {
                    self.actions.push(Action::Clicked(id));
                }
                true
            }
            Event::Scroll { position, delta } if position.is_finite() && delta.is_finite() => {
                self.point(position);
                self.wheel(self.hover, delta)
            }
            Event::KeyDown { key, modifiers } => self.key(key, modifiers),
            Event::Text(s) => {
                let Some(id) = self.focus else {
                    return false;
                };
                let Kind::Input(edit) = &mut self.nodes[id].widget.kind else {
                    return false;
                };
                if edit.insert(&s) {
                    self.actions.push(Action::TextChanged(id));
                }
                self.refresh_edit(id);
                true
            }
            // Malformed releases must not leave a stuck capture.
            Event::PointerUp(_) => self.cancel(),
            _ => false,
        }
    }

    fn point(&mut self, p: Vec2) {
        let hover = self.hit(p);
        self.paint_dirty |= hover != self.hover;
        self.hover = hover;
        self.pointer = Some(p);
    }

    fn cancel(&mut self) -> bool {
        let captured = self.capture.take().is_some();
        self.pointer = None;
        self.hover = None;
        self.paint_dirty = true;
        captured
    }

    fn drag(&mut self, id: Id, p: Vec2, extend: bool) {
        let node = &mut self.nodes[id];
        let view = node.control_view(&self.theme);
        let font = node.font(&self.theme);
        match &mut node.widget.kind {
            Kind::Slider(range) => {
                if view.size().x > 0.0 {
                    let t = ((p.x - view.min.x) / view.size().x).clamp(0.0, 1.0) as f64;
                    let value = (1.0 - t) * range.min as f64 + t * range.max as f64;
                    self.update_slider(id, value);
                }
            }
            Kind::Input(edit) => {
                edit.pointer(p.x - view.min.x, extend, &*self.measure, font);
                self.refresh_edit(id);
            }
            _ => {}
        }
    }

    fn update_slider(&mut self, id: Id, target: f64) {
        if let Kind::Slider(range) = &mut self.nodes[id].widget.kind
            && range.set(target)
        {
            self.actions.push(Action::SliderChanged(id, range.value));
            self.paint_dirty = true;
        }
    }

    pub(crate) fn refresh_edit(&mut self, id: Id) {
        self.nodes[id].reveal_caret(&self.theme, &*self.measure);
        self.paint_dirty = true;
    }

    fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        if key == Key::Escape {
            let active = self.focus.is_some() || self.capture.is_some();
            self.capture = None;
            self.clear_focus();
            self.paint_dirty |= active;
            return active;
        }
        if key == Key::Tab {
            self.paint_dirty |= self.capture.take().is_some();
            return self.tab(mods.shift);
        }
        let Some(id) = self.focus else {
            return false;
        };
        match &mut self.nodes[id].widget.kind {
            Kind::Button(_) if matches!(key, Key::Enter | Key::Space) => {
                self.actions.push(Action::Clicked(id));
            }
            Kind::Slider(range) => {
                let Some(value) = range.keyboard_target(key) else {
                    return false;
                };
                self.update_slider(id, value);
            }
            Kind::Input(edit) => {
                let changed = if key == Key::Enter {
                    self.actions.push(Action::Submitted(id));
                    false
                } else if mods.shortcut && matches!(key, Key::C | Key::X) {
                    let range = edit.selection();
                    if !range.is_empty() {
                        self.actions.push(Action::Copy(edit.value[range].into()));
                        key == Key::X && edit.replace("")
                    } else {
                        false
                    }
                } else {
                    let (consumed, changed) = edit.key(key, mods);
                    if !consumed {
                        return false;
                    }
                    changed
                };
                if changed {
                    self.actions.push(Action::TextChanged(id));
                }
                self.refresh_edit(id);
            }
            _ => return false,
        }
        true
    }
}

impl RangeValue {
    fn keyboard_target(self, key: Key) -> Option<f64> {
        let value = self.value as f64;
        let lo = self.min as f64;
        let hi = self.max as f64;
        let step = self.step.map_or((hi - lo) * 0.01, f64::from);
        Some(match key {
            Key::Right | Key::Up => value + step,
            // A final partial interval ends exactly at the maximum.
            Key::Left | Key::Down if value == hi && self.step.is_some() => {
                let mut last = ((hi - lo) / step).floor();
                // A decimal step may land just below hi in f64, yet round
                // to the same f32. Skip that duplicate endpoint.
                if (lo + last * step) as f32 >= self.max {
                    last -= 1.0;
                }
                lo + last * step
            }
            Key::Left | Key::Down => value - step,
            Key::Home => lo,
            Key::End => hi,
            _ => return None,
        })
    }
}

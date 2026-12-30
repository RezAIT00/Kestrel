use crate::{Action, Edit, Id, Key, Kind, RangeValue, Rect, Scroll, Ui, UiError};
use glam::Vec2;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Group,
    ScrollView,
    Label,
    Button,
    Slider,
    TextInput,
}

/// Borrowed accessibility node. The parent relation and traversal order
/// describe the tree. Offscreen controls remain available for keyboard focus.
#[derive(Clone, Debug, PartialEq)]
pub struct Semantics<'a> {
    pub id: Id,
    pub parent: Option<Id>,
    pub role: Role,
    pub name: &'a str,
    pub bounds: Rect,
    pub visible_bounds: Option<Rect>,
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    pub pressed: bool,
    pub range: Option<RangeValue>,
    pub text: Option<&'a str>,
    /// Input selection and caret use UTF-8 byte offsets.
    pub selection: Option<Range<usize>>,
    pub caret: Option<usize>,
    /// Current and maximum positive offsets for scroll views.
    pub scroll: Option<(Vec2, Vec2)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AccessAction {
    Focus,
    Activate,
    Increment,
    Decrement,
    SetValue(f32),
    SetText(String),
    ScrollTo(Vec2),
}

impl Ui {
    /// Iterate the visible tree in layout order without allocating a copy.
    pub fn semantics(&mut self) -> impl ExactSizeIterator<Item = Semantics<'_>> {
        self.layout();
        self.order.iter().map(|&id| {
            let node = &self.nodes[id];
            let widget = &node.widget;
            let visible = node.bounds.intersect(node.clip);
            let (role, range, input) = match &widget.kind {
                Kind::Group(_) if widget.style.scroll != Scroll::None => {
                    (Role::ScrollView, None, None)
                }
                Kind::Group(_) => (Role::Group, None, None),
                Kind::Label(_) => (Role::Label, None, None),
                Kind::Button(_) => (Role::Button, None, None),
                Kind::Slider(s) => (Role::Slider, Some(*s), None),
                Kind::Input(edit) => (Role::TextInput, None, Some(edit)),
            };
            let name = widget
                .name
                .as_deref()
                .or_else(|| widget.kind.text())
                .unwrap_or_default();
            Semantics {
                id,
                parent: node.parent,
                role,
                name,
                bounds: node.bounds,
                visible_bounds: (!visible.is_empty()).then_some(visible),
                enabled: node.enabled,
                focusable: self.can_focus(id),
                focused: self.focus == Some(id),
                pressed: self.capture == Some(id),
                text: widget.kind.text(),
                range,
                selection: input.map(Edit::selection),
                caret: input.map(Edit::caret_byte),
                scroll: (role == Role::ScrollView).then_some((node.scroll, node.max_scroll)),
            }
        })
    }

    /// Translate a host accessibility request to the same user actions as input.
    pub fn access(&mut self, id: Id, action: AccessAction) -> Result<(), UiError> {
        self.layout();
        let node = self.nodes.require(id)?;
        if !node.shown || !node.enabled {
            return Err(UiError::NotFocusable);
        }
        match action {
            AccessAction::Focus => self.focus(id)?,
            AccessAction::Activate if matches!(node.widget.kind, Kind::Button(_)) => {
                self.focus(id)?;
                self.actions.push(Action::Clicked(id));
            }
            AccessAction::Increment | AccessAction::Decrement
                if matches!(node.widget.kind, Kind::Slider(_)) =>
            {
                self.focus(id)?;
                let key = if action == AccessAction::Increment {
                    Key::Right
                } else {
                    Key::Left
                };
                self.handle(crate::Event::key(key));
            }
            AccessAction::SetValue(value) => {
                let old = self.value(id).ok_or(UiError::WrongKind)?;
                self.set_value(id, value)?;
                if let Some(new) = self.value(id)
                    && new != old
                {
                    self.actions.push(Action::SliderChanged(id, new));
                }
            }
            AccessAction::SetText(value) if matches!(node.widget.kind, Kind::Input(_)) => {
                let edit = Edit::new(&value);
                if self.text(id) != Some(edit.value.as_ref()) {
                    self.nodes[id].widget.kind = Kind::Input(edit);
                    self.refresh_edit(id);
                    self.actions.push(Action::TextChanged(id));
                }
            }
            AccessAction::ScrollTo(offset) => {
                self.scroll_to(id, offset)?;
            }
            _ => return Err(UiError::WrongKind),
        }
        Ok(())
    }
}

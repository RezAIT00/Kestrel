//! Bridge retained UI widgets to live input and the batched 2D renderer.
use crate::{
    draw2d::{DrawList, Rect, measure_text},
    input::{Button, Event as Source, Input, Key as K, MouseButton, TouchPhase},
    ui::{self, DrawCommand, Event, Key, Modifiers, Ui},
};
use glam::Vec2;

fn convert(r: ui::Rect) -> Rect {
    let s = r.max - r.min;
    Rect::new(r.min.x, r.min.y, s.x, s.y)
}
fn key(k: K) -> Option<Key> {
    Some(match k {
        K::Tab => Key::Tab,
        K::Enter | K::KpEnter => Key::Enter,
        K::Space => Key::Space,
        K::Escape => Key::Escape,
        K::Home => Key::Home,
        K::End => Key::End,
        K::Left => Key::Left,
        K::Right => Key::Right,
        K::Up => Key::Up,
        K::Down => Key::Down,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::A => Key::A,
        K::C => Key::C,
        K::X => Key::X,
        _ => return None,
    })
}

/// Single primary pointer. Send one [Input] frame at a time in arrival order.
#[derive(Default)]
pub struct UiInput {
    cursor: Vec2,
    touch: Option<u64>,
    held: [bool; 6],
}
impl UiInput {
    pub fn dispatch(&mut self, ui: &mut Ui, input: &Input) -> bool {
        let mut handled = false;
        for &event in input.frame().events() {
            let e = match event {
                Source::Focus(false) => {
                    self.touch = None;
                    self.held.fill(false);
                    Event::Blur
                }
                Source::MouseMoved(p) => {
                    self.cursor = p;
                    Event::PointerMove(p)
                }
                Source::Wheel(v) => Event::Scroll {
                    position: self.cursor,
                    delta: -v,
                },
                Source::Button {
                    button: Button::Mouse(MouseButton::Left),
                    down,
                } => {
                    if down {
                        Event::PointerDown(self.cursor)
                    } else {
                        Event::PointerUp(self.cursor)
                    }
                }
                Source::Button {
                    button: Button::Key(k),
                    down,
                } => {
                    if let Some(i) = [
                        K::LeftShift,
                        K::RightShift,
                        K::LeftControl,
                        K::RightControl,
                        K::LeftSuper,
                        K::RightSuper,
                    ]
                    .iter()
                    .position(|&v| v == k)
                    {
                        self.held[i] = down;
                    }
                    let Some(key) = key(k) else {
                        continue;
                    };
                    if !down {
                        continue;
                    }
                    let modifiers = Modifiers {
                        shift: self.held[0] || self.held[1],
                        shortcut: self.held[2..].contains(&true),
                    };
                    Event::KeyDown { key, modifiers }
                }
                Source::Character(c) if !c.is_control() && !self.held[2..].contains(&true) => {
                    Event::Text(c.to_string())
                }
                Source::Touch {
                    id,
                    phase,
                    position,
                } => match phase {
                    TouchPhase::Started if self.touch.is_none() => {
                        self.touch = Some(id);
                        Event::PointerDown(position)
                    }
                    TouchPhase::Moved if self.touch == Some(id) => Event::PointerMove(position),
                    TouchPhase::Ended if self.touch == Some(id) => {
                        self.touch = None;
                        Event::PointerUp(position)
                    }
                    TouchPhase::Cancelled if self.touch == Some(id) => {
                        self.touch = None;
                        Event::PointerCancel
                    }
                    _ => continue,
                },
                _ => continue,
            };
            handled |= ui.handle(e);
        }
        handled
    }
}

pub fn hud(viewport: Vec2) -> Ui {
    let mut ui = Ui::new(viewport);
    ui.set_text_measure(|s, size| measure_text(s, size / 8.).x);
    ui
}

/// Emit commands using the built-in bitmap atlas. UI clips are absolute.
pub fn paint(ui: &mut Ui, list: &mut DrawList) {
    list.push_transform(glam::Affine2::IDENTITY);
    list.set_transform(glam::Affine2::IDENTITY);
    let old_blend = list.blend();
    list.set_blend(crate::draw2d::BlendMode::Alpha);
    for command in ui.draw_commands() {
        list.push_clip(convert(command.clip()));
        match command {
            DrawCommand::Rect { rect, color, .. } => list.rect(convert(*rect), *color),
            DrawCommand::Text {
                position,
                text,
                size,
                color,
                ..
            } => {
                list.text(text, *position, *size / 8., *color);
            }
        }
        list.pop_clip();
    }
    list.set_blend(old_blend);
    list.pop_transform();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn click_and_draw() {
        let mut ui = hud(Vec2::splat(320.));
        let button = ui
            .add(ui.root(), ui::Widget::button("Go").width(100.))
            .unwrap();
        let mut i = Input::new();
        i.push(Source::MouseMoved(Vec2::splat(4.)));
        i.push(Source::press(MouseButton::Left));
        i.push(Source::release(MouseButton::Left));
        i.advance(0.01);
        assert!(UiInput::default().dispatch(&mut ui, &i));
        assert!(ui.drain_actions().any(|a| a == ui::Action::Clicked(button)));
        let mut list = DrawList::new();
        paint(&mut ui, &mut list);
        assert!(!list.is_empty());
        assert!(list.clip().is_none());
    }
}

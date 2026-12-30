use std::{ops::Range, sync::Arc};

use unicode_segmentation::UnicodeSegmentation;

use crate::{Key, Modifiers, widget::MAX_PX};

pub(crate) type Measure = dyn Fn(&str, f32) -> f32;

pub(crate) fn width(measure: &Measure, s: &str, size: f32) -> f32 {
    let w = measure(s, size);
    if w.is_finite() {
        w.clamp(0.0, MAX_PX)
    } else {
        0.0
    }
}

fn single_line(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'))
        .collect()
}

/// Store caret and mark as indices into a table of UTF-8 byte boundaries.
/// Resegment after edits because replacing text can also merge adjacent clusters.
#[derive(Clone, Debug)]
pub(crate) struct Edit {
    pub value: Arc<str>,
    pub offset: f32,
    boundaries: Vec<usize>,
    caret: usize,
    mark: usize,
}

impl Edit {
    pub fn new(text: &str) -> Self {
        let mut edit = Self {
            value: single_line(text).into(),
            boundaries: Vec::new(),
            caret: 0,
            mark: 0,
            offset: 0.0,
        };
        edit.reindex(edit.value.len());
        edit
    }

    fn reindex(&mut self, byte: usize) {
        self.boundaries.clear();
        self.boundaries
            .extend(self.value.grapheme_indices(true).map(|(i, _)| i));
        self.boundaries.push(self.value.len());
        self.caret = self.boundaries.partition_point(|&b| b < byte);
        self.mark = self.caret;
    }

    pub fn caret_byte(&self) -> usize {
        self.boundaries[self.caret]
    }

    pub fn selection(&self) -> Range<usize> {
        self.boundaries[self.mark.min(self.caret)]..self.boundaries[self.mark.max(self.caret)]
    }

    pub fn replace(&mut self, s: &str) -> bool {
        let range = self.selection();
        let mut out = String::with_capacity(self.value.len() - range.len() + s.len());
        out.push_str(&self.value[..range.start]);
        out.push_str(s);
        out.push_str(&self.value[range.end..]);
        let changed = out != self.value.as_ref();
        self.value = out.into();
        self.reindex(range.start + s.len());
        changed
    }

    pub fn insert(&mut self, s: &str) -> bool {
        let text = single_line(s);
        !text.is_empty() && self.replace(&text)
    }

    fn move_to(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.mark = to;
        }
    }

    fn neighbor(&self, right: bool, word: bool) -> usize {
        let end = self.boundaries.len() - 1;
        if !word {
            return if right {
                (self.caret + 1).min(end)
            } else {
                self.caret.saturating_sub(1)
            };
        }
        let here = self.caret_byte();
        let mut words = self.value.unicode_word_indices();
        let byte = if right {
            words
                .find(|(i, _)| *i > here)
                .map_or(self.value.len(), |(i, _)| i)
        } else {
            words.rfind(|(i, _)| *i < here).map_or(0, |(i, _)| i)
        };
        self.boundaries.partition_point(|&b| b < byte)
    }

    /// Returns whether the key was handled and whether the value changed.
    pub fn key(&mut self, key: Key, mods: Modifiers) -> (bool, bool) {
        match key {
            Key::A if mods.shortcut => {
                self.mark = 0;
                self.caret = self.boundaries.len() - 1;
            }
            Key::Home => self.move_to(0, mods.shift),
            Key::End => self.move_to(self.boundaries.len() - 1, mods.shift),
            Key::Left | Key::Right => {
                let right = key == Key::Right;
                let target = if !mods.shift && self.mark != self.caret {
                    if right {
                        self.caret.max(self.mark)
                    } else {
                        self.caret.min(self.mark)
                    }
                } else {
                    self.neighbor(right, mods.shortcut)
                };
                self.move_to(target, mods.shift);
            }
            Key::Backspace | Key::Delete => {
                if self.mark == self.caret {
                    self.mark = self.neighbor(key == Key::Delete, mods.shortcut);
                }
                let changed = self.mark != self.caret && self.replace("");
                return (true, changed);
            }
            // The host supplies committed printable characters through Event::Text.
            Key::Space | Key::A | Key::C | Key::X if !mods.shortcut => {}
            _ => return (false, false),
        }
        (true, false)
    }

    pub fn advance(&self, byte: usize, measure: &Measure, size: f32) -> f32 {
        width(measure, &self.value[..byte], size)
    }

    pub fn reveal(&mut self, view_width: f32, measure: &Measure, size: f32) {
        let x = self.advance(self.caret_byte(), measure, size);
        let last = self.advance(self.value.len(), measure, size);
        let space = (view_width - 1.0).max(0.0);
        self.offset = self
            .offset
            .clamp((x - space).max(0.0), x)
            .min((last - space).max(0.0));
    }

    pub fn pointer(&mut self, local_x: f32, extend: bool, measure: &Measure, size: f32) {
        let x = local_x + self.offset;
        let advance = |&byte: &usize| self.advance(byte, measure, size);
        let right = self.boundaries.partition_point(|b| advance(b) < x);
        let nearest = if right == 0 {
            0
        } else if right == self.boundaries.len()
            || x - advance(&self.boundaries[right - 1]) < advance(&self.boundaries[right]) - x
        {
            right - 1
        } else {
            right
        };
        self.move_to(nearest, extend);
    }
}

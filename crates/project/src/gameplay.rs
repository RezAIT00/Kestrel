//! Authorable interaction channels, objectives and text bindings.
//! A channel is one bit in a fixed bank. Work scales with the number of zones,
//! and a level never has to search for nodes by name to operate a door.
use crate::{Color, HZ, Result, Simulation, require};
use glam::Vec2;
use serde::Deserialize;

pub(crate) fn mask(channel: u8) -> u32 {
    if (1..=32).contains(&channel) {
        1 << (channel - 1)
    } else {
        0
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    /// Set a bit until a script clears it or the level restarts.
    #[default]
    Latch,
    /// Flip a bit on each activation edge.
    Toggle,
    /// Stay active while at least one qualifying pressure plate is pressed.
    Hold,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trigger {
    pub channel: u8,
    pub mode: TriggerMode,
    pub radius: f32,
    pub action: bool,
    /// Zero means no prerequisite. Read at the start of the tick.
    pub requires: u8,
    pub min_collected: u32,
}
impl Default for Trigger {
    fn default() -> Self {
        Self {
            channel: 1,
            mode: TriggerMode::Latch,
            radius: 0.72,
            action: false,
            requires: 0,
            min_collected: 0,
        }
    }
}
impl Trigger {
    pub(crate) fn validate(self) -> Result<()> {
        require(
            mask(self.channel) != 0 && self.requires <= 32,
            "trigger channel must be 1..32 and requires 0..32",
        )?;
        require(
            (0.0001..=1e4).contains(&self.radius),
            "invalid trigger radius",
        )
    }
    pub(crate) fn ready(self, active: u32, collected: u32) -> bool {
        (self.requires == 0 || active & mask(self.requires) != 0) && collected >= self.min_collected
    }
}

/// Visibility is inherited by children. This also gates collision for a
/// blocker and interaction for a pickup or hazard.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Receiver {
    pub channel: u8,
    pub show_when_on: bool,
}
impl Default for Receiver {
    fn default() -> Self {
        Self {
            channel: 1,
            show_when_on: true,
        }
    }
}
impl Receiver {
    pub(crate) fn enabled(self, active: u32) -> bool {
        (active & mask(self.channel) != 0) == self.show_when_on
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ZoneState {
    pub inside: bool,
    pub entered: bool,
    pub exited: bool,
    pub pressed: bool,
}
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Writes {
    pub set: u32,
    pub clear: u32,
}
impl Writes {
    pub fn merge(&mut self, other: Writes) {
        self.set |= other.set;
        self.clear |= other.clear;
    }
}

/// All enabled win conditions must be satisfied. A level without an exit or
/// pickups is a sandbox unless survival is enabled explicitly.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Objective {
    pub channel: u8,
    pub collect_all: bool,
    pub max_hits: u32,
    pub limit_ticks: u32,
    pub survive: bool,
    pub win: String,
    pub lose: String,
    pub show_counter: bool,
    pub show_hints: bool,
}
impl Default for Objective {
    fn default() -> Self {
        Self {
            channel: 0,
            collect_all: true,
            max_hits: 0,
            limit_ticks: 0,
            survive: false,
            win: "ALL SIGNALS FOUND".into(),
            lose: "TRY AGAIN".into(),
            show_counter: true,
            show_hints: true,
        }
    }
}
impl Objective {
    pub(crate) fn validate(&self) -> Result<()> {
        require(self.channel <= 32, "objective channel must be 0..32")?;
        require(
            !self.survive || self.limit_ticks != 0,
            "survival requires a time limit",
        )?;
        for title in [&self.win, &self.lose] {
            require(
                !title.trim().is_empty()
                    && title.len() <= 48
                    && title.bytes().all(|b| b.is_ascii_graphic() || b == b' '),
                "objective messages must use 1..48 printable ASCII characters",
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    Top,
    TopLeft,
    TopRight,
    Bottom,
    BottomLeft,
    BottomRight,
    Center,
    World,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Label {
    pub text: String,
    pub anchor: Anchor,
    /// Offset in framebuffer pixels. Positive Y points down.
    pub offset: Vec2,
    pub size: f32,
    pub color: Color,
    pub panel: bool,
}
impl Default for Label {
    fn default() -> Self {
        Self {
            text: "SCORE {score}".into(),
            anchor: Anchor::Top,
            offset: Vec2::ZERO,
            size: 2.,
            color: Color::default(),
            panel: true,
        }
    }
}

impl Label {
    pub(crate) fn validate(&self) -> Result<()> {
        require(
            !self.text.is_empty()
                && self.text.len() <= 256
                && self.text.lines().count() <= 8
                && self
                    .text
                    .bytes()
                    .all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\n')),
            "labels require 1..256 printable ASCII characters and at most 8 lines",
        )?;
        require(
            (0.5..=12.).contains(&self.size)
                && self.offset.is_finite()
                && self.offset.abs().max_element() <= 1e5,
            "invalid label size or offset",
        )
    }

    /// Substitute only the supported values. Custom braces are left intact.
    pub fn render(&self, sim: &Simulation) -> String {
        use std::fmt::Write;
        let mut text = String::with_capacity(self.text.len() + 16);
        let mut remaining = self.text.as_str();
        while let Some((head, tail)) = remaining.split_once('{') {
            text.push_str(head);
            let Some((key, rest)) = tail.split_once('}') else {
                text.push('{');
                remaining = tail;
                break;
            };
            remaining = rest;
            let ticks = sim.end_tick().unwrap_or(sim.tick);
            let _ = match key {
                "score" => write!(text, "{}", sim.score),
                "collected" => write!(text, "{}", sim.collected),
                "total" => write!(text, "{}", sim.total),
                "hits" => write!(text, "{}", sim.hits),
                "lives" => write!(text, "{}", sim.objective.max_hits.saturating_sub(sim.hits)),
                "time" => write!(text, "{}", ticks / u64::from(HZ)),
                "remaining" => write!(
                    text,
                    "{}",
                    u64::from(sim.objective.limit_ticks)
                        .saturating_sub(ticks)
                        .div_ceil(u64::from(HZ))
                ),
                "active" => write!(text, "{}", sim.channels().count()),
                _ => {
                    if let Some(bit) = key
                        .strip_prefix("signal:")
                        .and_then(|s| s.parse::<u8>().ok())
                        .filter(|&b| mask(b) != 0)
                    {
                        text.push_str(if sim.signal(bit) { "ON" } else { "OFF" });
                    } else {
                        text.push('{');
                        text.push_str(key);
                        text.push('}');
                    }
                    Ok(())
                }
            };
        }
        text.push_str(remaining);
        text
    }
}

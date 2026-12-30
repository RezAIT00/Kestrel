use glam::Vec2;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub start: Vec2,
    pub position: Vec2,
    /// Accumulated since the last tick.
    pub delta: Vec2,
    pub held_seconds: f32,
    moved: bool,
    long_press: bool,
    multi: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureKind {
    Tap,
    DoubleTap,
    LongPress,
    Swipe,
    Pan,
    Pinch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    Tap {
        id: u64,
        position: Vec2,
    },
    DoubleTap {
        id: u64,
        position: Vec2,
    },
    LongPress {
        id: u64,
        position: Vec2,
    },
    Swipe {
        id: u64,
        displacement: Vec2,
        seconds: f32,
    },
    Pan {
        id: u64,
        position: Vec2,
        delta: Vec2,
    },
    /// Incremental transform between two consecutive samples. Positive radians
    /// turn clockwise on the Y-down screen. Multiply scales and add rotations.
    Pinch {
        center: Vec2,
        delta: Vec2,
        scale: f32,
        rotation: f32,
    },
}

impl Gesture {
    pub fn kind(self) -> GestureKind {
        match self {
            Self::Tap { .. } => GestureKind::Tap,
            Self::DoubleTap { .. } => GestureKind::DoubleTap,
            Self::LongPress { .. } => GestureKind::LongPress,
            Self::Swipe { .. } => GestureKind::Swipe,
            Self::Pan { .. } => GestureKind::Pan,
            Self::Pinch { .. } => GestureKind::Pinch,
        }
    }
}

/// Distances in pixels, intervals in seconds. Thresholds must be finite and nonnegative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureConfig {
    pub slop: f32,
    pub tap_seconds: f32,
    pub double_tap_seconds: f32,
    pub double_tap_distance: f32,
    pub long_press_seconds: f32,
    pub swipe_distance: f32,
    pub swipe_seconds: f32,
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self {
            slop: 10.0,
            tap_seconds: 0.25,
            double_tap_seconds: 0.35,
            double_tap_distance: 24.0,
            long_press_seconds: 0.5,
            swipe_distance: 48.0,
            swipe_seconds: 0.5,
        }
    }
}

impl GestureConfig {
    pub fn is_valid(&self) -> bool {
        [
            self.slop,
            self.tap_seconds,
            self.double_tap_seconds,
            self.double_tap_distance,
            self.long_press_seconds,
            self.swipe_distance,
            self.swipe_seconds,
        ]
        .into_iter()
        .all(|value| value.is_finite() && value >= 0.0)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TouchState {
    pub active: BTreeMap<u64, Touch>,
    pub gestures: Vec<Gesture>,
    pub config: GestureConfig,
    last_tap: Option<(f64, Vec2)>,
}

impl TouchState {
    pub fn begin_tick(&mut self, dt: f32) {
        self.gestures.clear();
        for touch in self.active.values_mut() {
            touch.held_seconds += dt;
            touch.delta = Vec2::ZERO;
        }
    }

    pub fn cancel_all(&mut self) {
        self.active.clear();
        self.last_tap = None;
    }

    pub fn event(&mut self, id: u64, phase: TouchPhase, position: Vec2, time: f64) {
        match phase {
            TouchPhase::Started => {
                // A reused ID cancels the old contact without completing it.
                self.active.remove(&id);
                let multi = !self.active.is_empty();
                if multi {
                    self.last_tap = None;
                    // Once two fingers overlap, all contacts are already marked.
                    if self.active.len() == 1
                        && let Some(other) = self.active.values_mut().next()
                    {
                        other.multi = true;
                    }
                }
                self.active.insert(
                    id,
                    Touch {
                        id,
                        start: position,
                        position,
                        delta: Vec2::ZERO,
                        held_seconds: 0.0,
                        moved: false,
                        long_press: false,
                        multi,
                    },
                );
            }
            TouchPhase::Cancelled => {
                self.active.remove(&id);
                self.last_tap = None;
            }
            TouchPhase::Moved | TouchPhase::Ended => {
                let count = self.active.len();
                let Some(touch) = self.active.get_mut(&id) else {
                    return;
                };
                let prev = touch.position;
                touch.position = position;
                let delta = position - prev;
                touch.delta += delta;
                touch.moved |= position.distance(touch.start) > self.config.slop;
                if delta != Vec2::ZERO {
                    if count == 1 && touch.moved {
                        self.gestures.push(Gesture::Pan {
                            id,
                            position,
                            delta,
                        });
                    } else if count == 2 {
                        self.pinch(id, prev, position);
                    }
                }
                if phase == TouchPhase::Ended
                    && let Some(touch) = self.active.remove(&id)
                {
                    self.finish(touch, time);
                }
            }
        }
    }

    fn pinch(&mut self, id: u64, prev: Vec2, position: Vec2) {
        let Some(other) = self.active.values().find(|t| t.id != id) else {
            return;
        };
        let a = prev - other.position;
        let b = position - other.position;
        // Coincident fingers have no meaningful rotation or scale.
        let from = a.length();
        let to = b.length();
        if !from.is_finite() || !to.is_finite() || from <= f32::EPSILON || to <= f32::EPSILON {
            return;
        }
        self.gestures.push(Gesture::Pinch {
            center: position * 0.5 + other.position * 0.5,
            delta: (position - prev) * 0.5,
            scale: to / from,
            rotation: a.perp_dot(b).atan2(a.dot(b)),
        });
    }

    fn finish(&mut self, touch: Touch, time: f64) {
        if touch.multi || touch.long_press {
            return;
        }
        let cfg = self.config;
        let Touch {
            id,
            position,
            held_seconds: seconds,
            ..
        } = touch;
        let displacement = position - touch.start;
        if touch.moved {
            self.last_tap = None;
            if displacement.length() >= cfg.swipe_distance && seconds <= cfg.swipe_seconds {
                self.gestures.push(Gesture::Swipe {
                    id,
                    displacement,
                    seconds,
                });
            }
        } else if seconds >= cfg.long_press_seconds {
            self.last_tap = None;
            self.gestures.push(Gesture::LongPress { id, position });
        } else if seconds <= cfg.tap_seconds {
            self.gestures.push(Gesture::Tap { id, position });
            if let Some((last, pos)) = self.last_tap.take()
                && time - last <= cfg.double_tap_seconds as f64
                && position.distance(pos) <= cfg.double_tap_distance
            {
                self.gestures.push(Gesture::DoubleTap { id, position });
            } else {
                self.last_tap = Some((time, position));
            }
        } else {
            self.last_tap = None;
        }
    }

    // Check after all events, so a cancellation or move this tick wins.
    pub fn end_tick(&mut self) {
        for touch in self.active.values_mut() {
            if !touch.multi
                && !touch.moved
                && !touch.long_press
                && touch.held_seconds >= self.config.long_press_seconds
            {
                touch.long_press = true;
                self.last_tap = None;
                self.gestures.push(Gesture::LongPress {
                    id: touch.id,
                    position: touch.position,
                });
            }
        }
    }
}

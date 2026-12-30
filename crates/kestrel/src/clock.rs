/// One deterministic fixed update. Tick numbers start at one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub tick: u64,
    pub dt: f32,
    pub elapsed: f64,
}

/// Presentation time and progress through the current simulation interval.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Frame {
    pub index: u64,
    /// Wall time since the previous frame, capped at 250 ms.
    pub dt: f32,
    /// Sub-tick interpolation factor in [0,1).
    pub alpha: f32,
    pub steps: u32,
    pub dropped_seconds: f64,
}

/// Fixed step accumulator. A long pause cannot cause an unlimited burst of work.
#[derive(Debug, Clone)]
pub struct Clock {
    dt: f64,
    carry: f64,
    tick: u64,
    frames: u64,
    speed: f64,
    max_steps: u32,
    pending: bool,
    paused: bool,
}

impl Clock {
    pub fn new(hz: u32, max_steps: u32) -> Self {
        Self {
            dt: 1. / f64::from(hz.clamp(1, 10_000)),
            carry: 0.,
            tick: 0,
            frames: 0,
            speed: 1.,
            max_steps: max_steps.clamp(1, 1024),
            pending: false,
            paused: false,
        }
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn elapsed(&self) -> f64 {
        self.tick as f64 * self.dt
    }
    pub fn interval(&self) -> f64 {
        self.dt
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        if !paused {
            self.pending = false;
        }
    }
    pub fn speed(&self) -> f32 {
        self.speed as f32
    }
    /// Game-time multiplier in 0..=16. Nonfinite values are ignored.
    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = f64::from(speed.clamp(0., 16.));
        }
    }
    /// Pause and request exactly one tick on the next frame.
    pub fn single_step(&mut self) {
        self.paused = true;
        self.pending = true;
    }
    pub(crate) fn advance(&mut self, wall: f64) -> Frame {
        let wall = if wall.is_finite() { wall.max(0.) } else { 0. };
        let dt = wall.min(0.25);
        self.frames = self.frames.saturating_add(1);
        let (steps, dropped_seconds) = if self.paused {
            (u32::from(std::mem::take(&mut self.pending)), 0.)
        } else {
            self.carry += dt * self.speed;
            // Compensate for a division a few ulps below a whole tick.
            let ready = (self.carry / self.dt + 1e-10).floor() as u32;
            self.carry = (self.carry - f64::from(ready) * self.dt).max(0.);
            let steps = ready.min(self.max_steps);
            (
                steps,
                (wall - dt) * self.speed + f64::from(ready - steps) * self.dt,
            )
        };
        Frame {
            index: self.frames,
            dt: dt as f32,
            alpha: ((self.carry / self.dt) as f32).min(1. - f32::EPSILON),
            steps,
            dropped_seconds,
        }
    }
    pub(crate) fn next_step(&mut self) -> Step {
        self.tick = self.tick.saturating_add(1);
        Step {
            tick: self.tick,
            dt: self.dt as f32,
            elapsed: self.elapsed(),
        }
    }
}
impl Default for Clock {
    fn default() -> Self {
        Self::new(60, 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presentation_rate_does_not_change_step_count() {
        for hz in [24, 30, 59, 60, 75, 120, 144, 240] {
            let mut c = Clock::default();
            let steps: u32 = (0..hz * 10)
                .map(|_| c.advance(1. / f64::from(hz)).steps)
                .sum();
            assert_eq!(steps, 600);
        }
    }
    #[test]
    fn pause_step_scale_and_overload() {
        let mut c = Clock::default();
        let f = c.advance(2.);
        assert_eq!(f.steps, 8);
        assert!((f.dropped_seconds + 8. / 60. - 2.).abs() < 1e-8);
        c.single_step();
        assert_eq!(c.advance(f64::NAN).steps, 1);
        assert_eq!(c.advance(1.).steps, 0);
        c.pause(false);
        c.set_speed(0.5);
        assert_eq!(c.advance(1. / 60.).steps, 0);
        assert_eq!(c.advance(1. / 60.).steps, 1);
        assert_eq!(c.advance(-9.).steps, 0);
    }
}

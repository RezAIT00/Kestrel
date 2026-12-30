use crate::{AnimationError, Result, duration, time};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Once,
    Loop,
    PingPong,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub time: f32,
    pub name: String,
}

impl Marker {
    pub fn new(time: f32, name: impl Into<String>) -> Self {
        Self {
            time,
            name: name.into(),
        }
    }
}

/// A positive duration and optional named markers shared by any number of playheads.
#[derive(Clone, Debug)]
pub struct Timeline {
    duration: f32,
    markers: Vec<Marker>,
    at_zero: usize,
    at_end: usize,
}

impl Timeline {
    pub fn new(seconds: f32) -> Result<Self> {
        duration(seconds)?;
        Ok(Self {
            duration: seconds,
            markers: Vec::new(),
            at_zero: 0,
            at_end: 0,
        })
    }

    /// Replaces the marker list. Equal timestamps retain their authored order.
    pub fn with_markers(mut self, mut markers: Vec<Marker>) -> Result<Self> {
        if let Some(i) = markers
            .iter()
            .position(|m| !(0.0..=self.duration).contains(&m.time))
        {
            return Err(AnimationError::InvalidMarker(i));
        }
        markers.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap());
        self.at_zero = markers.partition_point(|m| m.time == 0.0);
        self.at_end = markers.len() - markers.partition_point(|m| m.time < self.duration);
        self.markers = markers;
        Ok(self)
    }

    pub fn duration(&self) -> f32 {
        self.duration
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    pub fn play(&self, mode: Playback) -> Playhead<'_> {
        Playhead {
            timeline: self,
            mode,
            phase: 0.0,
        }
    }

    // Index the virtual list for one period without duplicating marker data.
    // Loop moves end markers to the front. PingPong mirrors interior markers.
    fn event_count(&self, mode: Playback) -> usize {
        let n = self.markers.len();
        if mode == Playback::PingPong {
            n + (n - self.at_zero - self.at_end)
        } else {
            n
        }
    }

    fn event_at(&self, mode: Playback, i: usize) -> (f64, &Marker) {
        let n = self.markers.len();
        match mode {
            Playback::Loop if i < self.at_end => (0.0, &self.markers[n - self.at_end + i]),
            Playback::PingPong if i >= n => {
                let m = &self.markers[n - self.at_end - 1 - (i - n)];
                (2.0 * self.duration as f64 - m.time as f64, m)
            }
            _ => {
                let index = if mode == Playback::Loop {
                    i - self.at_end
                } else {
                    i
                };
                let m = &self.markers[index];
                (m.time as f64, m)
            }
        }
    }

    fn boundary(&self, mode: Playback, phase: f64, inclusive: bool) -> i64 {
        let (mut lo, mut hi) = (0, self.event_count(mode));
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let t = self.event_at(mode, mid).0;
            if t < phase || (inclusive && t == phase) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo as i64
    }
}

/// Independent playback state. Internally keeps a bounded double-precision phase.
#[derive(Clone, Copy, Debug)]
pub struct Playhead<'a> {
    timeline: &'a Timeline,
    mode: Playback,
    phase: f64,
}

impl<'a> Playhead<'a> {
    pub fn time(&self) -> f32 {
        self.local_time(self.phase)
    }

    pub fn mode(&self) -> Playback {
        self.mode
    }

    pub fn is_finished(&self) -> bool {
        self.mode == Playback::Once && self.time() == self.timeline.duration
    }

    fn local_time(&self, phase: f64) -> f32 {
        let d = self.timeline.duration as f64;
        if self.mode == Playback::PingPong && phase > d {
            (2.0 * d - phase) as f32
        } else {
            phase as f32
        }
    }

    // Markers are authored at the same precision as keys. Compare against the
    // displayed sample, retaining the accumulated high-precision phase for the next tick.
    fn event_phase(&self) -> f64 {
        let d = self.timeline.duration as f64;
        if self.mode == Playback::PingPong && self.phase > d {
            2.0 * d - self.time() as f64
        } else {
            self.time() as f64
        }
    }

    fn split(&self, seconds: f64) -> (f64, f64) {
        let d = self.timeline.duration as f64;
        if self.mode == Playback::Once {
            return (seconds.clamp(0.0, d), 0.0);
        }
        let period = if self.mode == Playback::PingPong {
            2.0 * d
        } else {
            d
        };
        let mut phase = if (0.0..period).contains(&seconds) {
            seconds
        } else {
            seconds.rem_euclid(period)
        };
        // A loop cannot sample its exclusive endpoint, even after f32 rounding.
        if phase == period
            || (self.mode == Playback::Loop && phase as f32 == self.timeline.duration)
        {
            phase = 0.0;
        }
        let cycles = if seconds == phase {
            0.0
        } else {
            ((seconds - phase) / period).round()
        };
        (phase, cycles)
    }

    /// Absolute time in seconds. Wraps or clamps without emitting events.
    pub fn seek(&mut self, seconds: f32) -> Result<()> {
        time(seconds)?;
        self.phase = self.split(seconds.into()).0;
        Ok(())
    }

    /// Advance by signed seconds. At most a signed 32-bit count of periods per call.
    pub fn advance(&mut self, delta: f32) -> Result<Step<'a>> {
        time(delta)?;
        let (phase, cycles) = self.split(self.phase + delta as f64);
        if !(i32::MIN as f64..=i32::MAX as f64).contains(&cycles) {
            return Err(AnimationError::StepTooLarge);
        }
        let before = *self;
        self.phase = phase;
        Ok(Step {
            before,
            after: *self,
            cycles: cycles as i32,
        })
    }
}

/// A traversal of a timeline. It borrows the asset, so advancing the player again is safe.
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    before: Playhead<'a>,
    after: Playhead<'a>,
    cycles: i32,
}

impl<'a> Step<'a> {
    pub fn previous_time(self) -> f32 {
        self.before.time()
    }

    pub fn time(self) -> f32 {
        self.after.time()
    }

    pub fn mode(self) -> Playback {
        self.after.mode
    }

    /// Signed period boundaries crossed. A ping-pong period includes both legs.
    pub fn cycles(self) -> i32 {
        self.cycles
    }

    pub(crate) fn belongs_to(self, timeline: &Timeline) -> bool {
        std::ptr::eq(self.after.timeline, timeline)
    }

    /// Visit crossed markers in travel order, excluding departure and including arrival.
    /// At a forward loop seam, end markers precede zero markers. Reverse travel reverses
    /// the order. Ping-pong endpoints fire just once. Iteration is lazy even across many laps.
    pub fn events(self) -> impl Iterator<Item = &'a Marker> {
        let mode = self.mode();
        let timeline = self.after.timeline;
        let n = timeline.event_count(mode) as i64;
        let forward =
            self.cycles > 0 || (self.cycles == 0 && self.after.phase >= self.before.phase);
        let start = timeline.boundary(mode, self.before.event_phase(), forward);
        let end =
            timeline.boundary(mode, self.after.event_phase(), forward) + self.cycles as i64 * n;
        (0..(end - start).abs()).map(move |offset| {
            let i = if forward {
                start + offset
            } else {
                start - 1 - offset
            };
            timeline.event_at(mode, i.rem_euclid(n) as usize).1
        })
    }
}

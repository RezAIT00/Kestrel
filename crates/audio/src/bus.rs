use crate::{AudioError, BLOCK, Frame, SILENCE, require};

/// A stable index scoped to one mixer. All other buses feed [`BusId::MASTER`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BusId(pub(crate) usize);

impl BusId {
    /// Final stereo mix, including voices routed directly to the master.
    pub const MASTER: Self = Self(0);
}

/// Settings for one stereo bus insert. Inserts run in the order added.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// One-pole smoothing filter. Cutoff must be in (0, Nyquist].
    LowPass {
        /// Corner frequency in Hz.
        hz: f32,
    },
    /// Subtract a one-pole low-pass signal. Same limits as low-pass.
    HighPass {
        /// Corner frequency in Hz.
        hz: f32,
    },
    /// Dry signal plus delayed copies. Keeps running after voices finish.
    Delay {
        /// Time between repeats, rounded to frames, at least one frame and at most 5 s.
        seconds: f32,
        /// Signal returned to the delay line, -0.99..=0.99.
        feedback: f32,
        /// Gain of the delayed signal, 0..=1.
        wet: f32,
        /// Reverse left and right on each repeat, including the first.
        ping_pong: bool,
    },
}

enum Insert {
    Filter {
        high: bool,
        alpha: f32,
        state: Frame,
    },
    Delay {
        line: Vec<Frame>,
        cursor: usize,
        feedback: f32,
        wet: f32,
        ping_pong: bool,
    },
}

impl Insert {
    fn new(rate: u32, effect: Effect) -> Result<Self, AudioError> {
        match effect {
            Effect::LowPass { hz } | Effect::HighPass { hz } => {
                require(hz > 0.0 && hz <= rate as f32 / 2.0, "filter cutoff")?;
                let alpha = -(-std::f32::consts::TAU * hz / rate as f32).exp_m1();
                Ok(Self::Filter {
                    high: matches!(effect, Effect::HighPass { .. }),
                    alpha,
                    state: SILENCE,
                })
            }
            Effect::Delay {
                seconds,
                feedback,
                wet,
                ping_pong,
            } => {
                let frames = (seconds * rate as f32).round() as usize;
                require(frames > 0 && seconds <= 5.0, "delay duration")?;
                require((-0.99..=0.99).contains(&feedback), "feedback")?;
                require((0.0..=1.0).contains(&wet), "wet gain")?;
                let mut line = Vec::new();
                line.try_reserve_exact(frames)
                    .map_err(|_| AudioError::AllocationFailed)?;
                line.resize(frames, SILENCE);
                Ok(Self::Delay {
                    line,
                    cursor: 0,
                    feedback,
                    wet,
                    ping_pong,
                })
            }
        }
    }

    fn process(&mut self, frames: &mut [Frame]) {
        match self {
            Self::Filter { high, alpha, state } => {
                for frame in frames {
                    for c in 0..2 {
                        state[c] = flush(state[c] + *alpha * (frame[c] - state[c]));
                        frame[c] = if *high { frame[c] - state[c] } else { state[c] };
                    }
                }
            }
            Self::Delay {
                line,
                cursor,
                feedback,
                wet,
                ping_pong,
            } => {
                for frame in frames {
                    let cell = &mut line[*cursor];
                    let mut repeat = *cell;
                    if *ping_pong {
                        repeat.swap(0, 1);
                    }
                    for c in 0..2 {
                        cell[c] = flush(frame[c] + repeat[c] * *feedback);
                        frame[c] += repeat[c] * *wet;
                    }
                    *cursor += 1;
                    if *cursor == line.len() {
                        *cursor = 0;
                    }
                }
            }
        }
    }
}

// Avoid denormals in quiet tails and keep feedback state finite even if
// many high-feedback delays in series exceed f32's dynamic range.
fn flush(value: f32) -> f32 {
    if value.abs() < 1.0e-20 || !value.is_finite() {
        0.0
    } else {
        value
    }
}

/// A linear ramp on the output frame clock. Double precision prevents very
/// slow ramps from stalling when a step is smaller than one f32 ULP.
pub(crate) struct Gain {
    value: f64,
    step: f64,
    remaining: u64,
    target: f32,
}

impl Gain {
    pub(crate) fn new(value: f32) -> Self {
        Self {
            value: value.into(),
            step: 0.0,
            remaining: 0,
            target: value,
        }
    }

    pub(crate) fn fade(&mut self, volume: f32, seconds: f32, rate: u32) -> Result<(), AudioError> {
        require((0.0..=16.0).contains(&volume), "volume")?;
        require(seconds >= 0.0 && seconds.is_finite(), "fade duration")?;
        let frames = (seconds as f64 * rate as f64).round() as u64;
        if frames == 0 {
            *self = Self::new(volume);
        } else {
            self.remaining = frames;
            self.step = (f64::from(volume) - self.value) / frames as f64;
            self.target = volume;
        }
        Ok(())
    }

    pub(crate) fn value(&self) -> f32 {
        self.value as f32
    }

    pub(crate) fn fading(&self) -> bool {
        self.remaining > 0
    }

    pub(crate) fn next(&mut self) -> f32 {
        let value = self.value();
        if self.remaining > 0 {
            self.remaining -= 1;
            self.value = if self.remaining == 0 {
                self.target.into()
            } else {
                self.value + self.step
            };
        }
        value
    }
}

/// Mixer strip with a serial effect chain, then a fader and mute.
pub struct Bus {
    sample_rate: u32,
    gain: Gain,
    muted: bool,
    inserts: Vec<Insert>,
    pub(crate) buffer: [Frame; BLOCK],
}

impl Bus {
    pub(crate) fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            gain: Gain::new(1.0),
            muted: false,
            inserts: Vec::new(),
            buffer: [SILENCE; BLOCK],
        }
    }

    /// Current linear gain, independent of mute.
    pub fn volume(&self) -> f32 {
        self.gain.value()
    }

    /// Set gain in 0..=16 immediately, canceling any fade.
    pub fn set_volume(&mut self, volume: f32) -> Result<(), AudioError> {
        self.fade_to(volume, 0.0)
    }

    /// Ramp to a gain in 0..=16 over a nonnegative duration.
    pub fn fade_to(&mut self, volume: f32, seconds: f32) -> Result<(), AudioError> {
        self.gain.fade(volume, seconds, self.sample_rate)
    }

    /// Silence output without freezing voices, fades or effect tails.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Whether this strip is muted.
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Append an insert, allocating any required delay storage immediately.
    pub fn push_effect(&mut self, effect: Effect) -> Result<(), AudioError> {
        self.inserts.push(Insert::new(self.sample_rate, effect)?);
        Ok(())
    }

    /// Remove all inserts and discard their tails.
    pub fn clear_effects(&mut self) {
        self.inserts.clear();
    }

    pub(crate) fn process(&mut self, len: usize) -> &[Frame] {
        let frames = &mut self.buffer[..len];
        for insert in &mut self.inserts {
            insert.process(frames);
        }
        if self.muted || self.gain.fading() || self.gain.value() != 1.0 {
            for frame in &mut *frames {
                let gain = self.gain.next();
                *frame = if self.muted {
                    SILENCE
                } else {
                    [frame[0] * gain, frame[1] * gain]
                };
            }
        }
        frames
    }
}

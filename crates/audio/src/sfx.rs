use crate::{AudioError, Sound, require, validate_rate};
use std::f64::consts::TAU;

/// A short sound effect with a linear frequency sweep, seeded noise and
/// a linear attack followed by quadratic decay. Render once and reuse.
#[derive(Debug, Clone, Copy)]
pub struct Sfx {
    /// Length in seconds, greater than zero and at most five.
    pub duration: f32,
    /// Attack in seconds, from zero to strictly less than the duration.
    pub attack: f32,
    /// Initial sine frequency in Hz, up to half the sample rate.
    pub start_hz: f32,
    /// Final sine frequency in Hz, up to half the sample rate.
    pub end_hz: f32,
    /// Linear blend from pure sine (0) to white noise (1).
    pub noise: f32,
    /// Peak linear amplitude, 0..=1.
    pub amplitude: f32,
    /// Initial state for deterministic noise.
    pub seed: u32,
}

impl Sfx {
    /// A dry interface tick.
    pub fn click() -> Self {
        Self {
            duration: 0.035,
            attack: 0.001,
            start_hz: 2100.0,
            end_hz: 460.0,
            noise: 0.24,
            amplitude: 0.35,
            seed: 157,
        }
    }

    /// A low, noisy collision thump.
    pub fn impact() -> Self {
        Self {
            duration: 0.22,
            attack: 0.002,
            start_hz: 170.0,
            end_hz: 32.0,
            noise: 0.55,
            amplitude: 0.7,
            seed: 761,
        }
    }

    /// A short descending blaster effect.
    pub fn laser() -> Self {
        Self {
            duration: 0.16,
            attack: 0.003,
            start_hz: 1600.0,
            end_hz: 95.0,
            noise: 0.06,
            amplitude: 0.4,
            seed: 821,
        }
    }

    /// Generate a dual-mono clip. Durations round to the nearest frame.
    pub fn render(self, sample_rate: u32) -> Result<Sound, AudioError> {
        validate_rate(sample_rate)?;
        require(self.duration > 0.0 && self.duration <= 5.0, "duration")?;
        require((0.0..self.duration).contains(&self.attack), "attack")?;
        require((0.0..=1.0).contains(&self.noise), "noise")?;
        require((0.0..=1.0).contains(&self.amplitude), "amplitude")?;
        let hz = 0.0..=sample_rate as f32 * 0.5;
        require(
            hz.contains(&self.start_hz) && hz.contains(&self.end_hz),
            "frequency",
        )?;
        let frames = (self.duration * sample_rate as f32).round() as usize;
        require(frames >= 3, "duration")?;
        let attack = (self.attack * sample_rate as f32)
            .round()
            .clamp(1.0, (frames - 2) as f32);
        let mut random = self.seed;
        let mut phase = 0.0_f64;
        Sound::collect(
            sample_rate,
            (0..frames).map(|i| {
                let x = i as f32;
                let last = (frames - 1) as f32;
                let envelope = if x < attack {
                    x / attack
                } else {
                    ((last - x) / (last - attack)).powi(2)
                };
                random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (random as i32) as f32 / 2147483648.0;
                let wave = phase.sin() as f32;
                let freq = self.start_hz + (self.end_hz - self.start_hz) * x / last;
                phase += TAU * f64::from(freq) / f64::from(sample_rate);
                let sample = (wave + self.noise * (noise - wave)) * envelope * self.amplitude;
                [sample; 2]
            }),
        )
    }
}

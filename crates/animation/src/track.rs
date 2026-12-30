use glam::{Quat, Vec2, Vec3, Vec4};

use crate::{AnimationError, Result, duration, time};

/// The easing belongs to the segment starting at a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ease {
    Hold,
    #[default]
    Linear,
    QuadIn,
    QuadOut,
    QuadInOut,
    CubicIn,
    CubicOut,
    CubicInOut,
    SmoothStep,
    SmootherStep,
    SineInOut,
}

impl Ease {
    /// Ease a normalized fraction. Values outside the segment saturate at the endpoints.
    pub fn apply(self, fraction: f32) -> f32 {
        let t = fraction.clamp(0.0, 1.0);
        let s = 1.0 - t;
        match self {
            Self::Hold => {
                if t == 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Linear => t,
            Self::QuadIn => t * t,
            Self::QuadOut => t * (2.0 - t),
            Self::QuadInOut if t < 0.5 => 2.0 * t * t,
            Self::QuadInOut => 1.0 - 2.0 * s * s,
            Self::CubicIn => t * t * t,
            Self::CubicOut => 1.0 - s * s * s,
            Self::CubicInOut if t < 0.5 => 4.0 * t * t * t,
            Self::CubicInOut => 1.0 - 4.0 * s * s * s,
            Self::SmoothStep => t * t * (3.0 - 2.0 * t),
            Self::SmootherStep => (t * t * t * (t * (6.0 * t - 15.0) + 10.0)).min(1.0),
            Self::SineInOut => 0.5 - 0.5 * (std::f32::consts::PI * t).cos(),
        }
    }
}

/// A value usable in tracks and tweens. Custom types can supply their own validation.
pub trait Interpolate: Copy {
    fn is_valid(self) -> bool;
    /// Both endpoints must be valid, with `t` in `0..=1`.
    fn interpolate(self, end: Self, t: f32) -> Self;
}

macro_rules! linear {
    ($($ty:ty),*) => {
        $(
            impl Interpolate for $ty {
                fn is_valid(self) -> bool { self.is_finite() }
                fn interpolate(self, end: Self, t: f32) -> Self {
                    self * (1.0 - t) + end * t
                }
            }
        )*
    };
}

linear!(f32, Vec2, Vec3, Vec4);

impl Interpolate for Quat {
    fn is_valid(self) -> bool {
        self.is_normalized()
    }

    fn interpolate(self, end: Self, t: f32) -> Self {
        if t == 0.0 {
            self
        } else if t == 1.0 {
            end
        } else {
            self.slerp(end, t).normalize()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe<T> {
    pub time: f32,
    pub value: T,
    pub ease: Ease,
}

impl<T> Keyframe<T> {
    pub fn new(time: f32, value: T) -> Self {
        Self {
            time,
            value,
            ease: Ease::Linear,
        }
    }

    #[must_use]
    pub fn with_ease(self, ease: Ease) -> Self {
        Self { ease, ..self }
    }
}

/// Immutable, shareable keyframe data. Sample outside the key range to hold a boundary value.
#[derive(Clone, Debug, PartialEq)]
pub struct Track<T> {
    keys: Vec<Keyframe<T>>,
}

/// A per-player search hint for one channel. Safe to reuse across tracks, seeks and reversals.
#[derive(Clone, Copy, Debug, Default)]
pub struct TrackCursor(usize);

impl<T: Interpolate> Track<T> {
    /// Times must be finite, nonnegative and strictly increasing. A single key is valid.
    pub fn new(keys: Vec<Keyframe<T>>) -> Result<Self> {
        if keys.is_empty() {
            return Err(AnimationError::Empty("track"));
        }
        let mut previous = -1.0;
        for (i, key) in keys.iter().enumerate() {
            if !key.time.is_finite()
                || key.time < 0.0
                || key.time <= previous
                || !key.value.is_valid()
            {
                return Err(AnimationError::InvalidKey(i));
            }
            previous = key.time;
        }
        Ok(Self { keys })
    }

    pub fn keys(&self) -> &[Keyframe<T>] {
        &self.keys
    }

    pub fn end_time(&self) -> f32 {
        self.keys[self.keys.len() - 1].time
    }

    pub fn sample(&self, seconds: f32) -> Result<T> {
        self.sample_cached(seconds, &mut TrackCursor::default())
    }

    pub fn sample_cached(&self, seconds: f32, cursor: &mut TrackCursor) -> Result<T> {
        time(seconds)?;
        Ok(self.at(seconds, cursor))
    }

    pub(crate) fn at(&self, t: f32, cursor: &mut TrackCursor) -> T {
        let last = self.keys.len() - 1;
        if t <= self.keys[0].time {
            cursor.0 = 0;
            return self.keys[0].value;
        }
        if t >= self.keys[last].time {
            cursor.0 = last.saturating_sub(1);
            return self.keys[last].value;
        }

        // Check the current segment and one neighbor before falling back to binary search.
        let mut i = cursor.0.min(last - 1);
        if t >= self.keys[i + 1].time {
            i += 1;
        } else if t < self.keys[i].time {
            i -= 1;
        }
        if t < self.keys[i].time || t >= self.keys[i + 1].time {
            i = self.keys.partition_point(|key| key.time <= t) - 1;
        }
        cursor.0 = i;
        let a = self.keys[i];
        let b = self.keys[i + 1];
        if a.ease == Ease::Hold || t == a.time {
            return a.value;
        }
        a.value
            .interpolate(b.value, a.ease.apply((t - a.time) / (b.time - a.time)))
    }
}

/// A one-shot tween. Negative deltas rewind, and a zero duration completes immediately.
#[derive(Clone, Copy, Debug)]
pub struct Tween<T> {
    start: T,
    end: T,
    seconds: f32,
    elapsed: f64,
    ease: Ease,
}

impl<T: Interpolate> Tween<T> {
    pub fn new(start: T, end: T, seconds: f32, ease: Ease) -> Result<Self> {
        if seconds != 0.0 {
            duration(seconds)?;
        }
        if !start.is_valid() || !end.is_valid() {
            return Err(AnimationError::InvalidValue);
        }
        Ok(Self {
            start,
            end,
            seconds,
            elapsed: 0.0,
            ease,
        })
    }

    pub fn value(&self) -> T {
        if self.is_finished() {
            self.end
        } else {
            self.start.interpolate(
                self.end,
                self.ease.apply((self.elapsed / self.seconds as f64) as f32),
            )
        }
    }

    pub fn advance(&mut self, delta: f32) -> Result<T> {
        time(delta)?;
        self.elapsed = (self.elapsed + delta as f64).clamp(0.0, self.seconds as f64);
        Ok(self.value())
    }

    pub fn reset(&mut self) {
        self.elapsed = 0.0;
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed as f32 >= self.seconds
    }
}

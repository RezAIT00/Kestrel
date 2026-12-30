use crate::{ParticleError, require};
use glam::Vec4;

/// Piecewise linear size multipliers keyed by normalized age in [0, 1].
/// A single key is constant. Values outside the keys hold the nearest endpoint.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve(Vec<(f32, f32)>);

/// Piecewise linear straight-alpha RGBA colors keyed by normalized age in [0, 1].
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient(Vec<(f32, Vec4)>);

fn check_keys<T>(keys: &[(f32, T)]) -> Result<(), ParticleError> {
    let mut previous = -1.0;
    require(!keys.is_empty(), "at least one key is required")?;
    for (t, _) in keys {
        require(
            (0.0..=1.0).contains(t) && *t > previous,
            "key times must strictly increase within [0, 1]",
        )?;
        previous = *t;
    }
    Ok(())
}

fn sample<T: Copy>(keys: &[(f32, T)], t: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
    if keys.len() == 1 || t <= keys[0].0 || t.is_nan() {
        return keys[0].1;
    }
    let i = keys.partition_point(|(time, _)| *time < t);
    if i == keys.len() {
        return keys[i - 1].1;
    }
    let (a, x) = keys[i - 1];
    let (b, y) = keys[i];
    lerp(x, y, (t - a) / (b - a))
}

impl Curve {
    pub fn new(keys: impl Into<Vec<(f32, f32)>>) -> Result<Self, ParticleError> {
        let keys = keys.into();
        check_keys(&keys)?;
        require(
            keys.iter().all(|(_, v)| v.is_finite() && *v >= 0.0),
            "size keys must be finite and nonnegative",
        )?;
        Ok(Self(keys))
    }

    pub fn sample(&self, t: f32) -> f32 {
        sample(&self.0, t, |a, b, fraction| a + (b - a) * fraction)
    }

    pub fn keys(&self) -> &[(f32, f32)] {
        &self.0
    }
}

impl Default for Curve {
    fn default() -> Self {
        Self(vec![(0.0, 1.0)])
    }
}

impl Gradient {
    pub fn new(keys: impl Into<Vec<(f32, Vec4)>>) -> Result<Self, ParticleError> {
        let keys = keys.into();
        check_keys(&keys)?;
        require(
            keys.iter()
                .all(|(_, v)| v.cmpge(Vec4::ZERO).all() && v.cmple(Vec4::ONE).all()),
            "color channels must lie in [0, 1]",
        )?;
        Ok(Self(keys))
    }

    pub fn sample(&self, t: f32) -> Vec4 {
        sample(&self.0, t, Vec4::lerp)
    }

    pub fn keys(&self) -> &[(f32, Vec4)] {
        &self.0
    }
}

impl Default for Gradient {
    fn default() -> Self {
        Self(vec![(0.0, Vec4::ONE)])
    }
}

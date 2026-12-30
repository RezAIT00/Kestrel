use crate::{Color, DT, Result, require};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParticlePreset {
    #[default]
    Flame,
    Smoke,
    Trail,
    Fountain,
    Fireflies,
    Snow,
}

/// Visual emitter authoring values. Sizes and distances use world units.
/// Positive gravity points down the world's vertical axis. Spread is the
/// launch cone half angle in degrees. Offset is in node-local coordinates.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct ParticleStyle {
    pub preset: ParticlePreset,
    pub rate: f32,
    pub lifetime: f32,
    pub speed: f32,
    pub radius: f32,
    pub size: f32,
    pub gravity: f32,
    pub spread: f32,
    pub seed: u32,
    pub offset: Vec3,
    pub color: Color,
    pub fade: Color,
    pub opacity: f32,
    pub local: bool,
    pub additive: bool,
    pub enabled: bool,
}
impl Default for ParticleStyle {
    fn default() -> Self {
        Self {
            preset: ParticlePreset::Flame,
            rate: 46.,
            lifetime: 1.1,
            speed: 1.25,
            radius: 0.12,
            size: 0.42,
            gravity: -0.5,
            spread: 14.,
            seed: 42,
            offset: Vec3::ZERO,
            color: Color::rgb(0xffd676),
            fade: Color::rgb(0xf05021),
            opacity: 0.82,
            local: false,
            additive: true,
            enabled: true,
        }
    }
}
impl ParticleStyle {
    fn preset(preset: ParticlePreset) -> Self {
        use ParticlePreset::*;
        let base = Self {
            preset,
            ..Default::default()
        };
        match preset {
            Flame => base,
            Smoke => Self {
                rate: 12.,
                lifetime: 3.5,
                speed: 0.72,
                radius: 0.17,
                size: 0.62,
                gravity: -0.12,
                color: Color::rgb(0xd9e4ef),
                fade: Color::rgb(0x8d96ab),
                opacity: 0.46,
                additive: false,
                ..base
            },
            Trail => Self {
                rate: 86.,
                lifetime: 0.45,
                speed: 2.1,
                radius: 0.047,
                size: 0.25,
                gravity: 0.,
                spread: 11.,
                color: Color::rgb(0xb5ffff),
                fade: Color::rgb(0x537dff),
                opacity: 0.84,
                ..base
            },
            Fountain => Self {
                rate: 82.,
                lifetime: 1.6,
                speed: 4.3,
                radius: 0.055,
                size: 0.15,
                gravity: 5.4,
                spread: 18.,
                color: Color::rgb(0xddffff),
                fade: Color::rgb(0x479ade),
                opacity: 0.88,
                additive: false,
                ..base
            },
            Fireflies => Self {
                rate: 18.,
                lifetime: 3.,
                speed: 0.33,
                radius: 2.,
                size: 0.14,
                gravity: 0.,
                spread: 180.,
                color: Color::rgb(0xffed7a),
                fade: Color::rgb(0xe4ff43),
                opacity: 1.,
                ..base
            },
            Snow => Self {
                rate: 96.,
                lifetime: 6.,
                speed: 1.9,
                radius: 10.,
                size: 0.095,
                gravity: 0.12,
                spread: 17.,
                color: Color::rgb(0xffffff),
                fade: Color::rgb(0xddeeff),
                opacity: 0.8,
                additive: false,
                ..base
            },
        }
    }
    pub(crate) fn descriptions() -> serde_json::Value {
        use ParticlePreset::*;
        let mut values = serde_json::Map::new();
        for kind in [Flame, Smoke, Trail, Fountain, Fireflies, Snow] {
            let value = serde_json::json!(Self::preset(kind));
            values.insert(value["preset"].as_str().unwrap().to_owned(), value);
        }
        values.into()
    }
    /// Include an extra simulation step for particles pending retirement.
    pub fn capacity(self) -> usize {
        ((self.rate * (self.lifetime + DT)).ceil() as usize).saturating_add(2)
    }
    pub(crate) fn validate(self) -> Result<()> {
        require(
            (0. ..=2000.).contains(&self.rate)
                && (DT..=30.).contains(&self.lifetime)
                && (0.001..=200.).contains(&self.size)
                && (0. ..=1000.).contains(&self.radius)
                && (0. ..=1000.).contains(&self.speed)
                && (-1000. ..=1000.).contains(&self.gravity)
                && (0. ..=180.).contains(&self.spread)
                && (0. ..=1.).contains(&self.opacity)
                && self.offset.is_finite()
                && self.offset.abs().max_element() <= 10000.,
            "invalid particle settings",
        )?;
        require(
            self.capacity() <= 4096,
            "emitter exceeds 4096 particle slots",
        )
    }
}

impl<'de> Deserialize<'de> for ParticleStyle {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        use serde::de::Error;
        let mut map = serde_json::Map::<String, serde_json::Value>::deserialize(d)?;
        let kind = map
            .remove("preset")
            .map(serde_json::from_value)
            .transpose()
            .map_err(D::Error::custom)?
            .unwrap_or_default();
        let mut style = Self::preset(kind);
        macro_rules! overrides {
            ($($field:ident),*) => {$( if let Some(v)=map.remove(stringify!($field)){
                style.$field=serde_json::from_value(v).map_err(D::Error::custom)?;
            } )*}
        }
        overrides!(
            rate, lifetime, speed, radius, size, gravity, spread, seed, offset, color, fade,
            opacity, local, additive, enabled
        );
        if let Some(k) = map.keys().next() {
            return Err(D::Error::custom(format!("unknown particle field {k}")));
        }
        style.validate().map_err(D::Error::custom)?;
        Ok(style)
    }
}

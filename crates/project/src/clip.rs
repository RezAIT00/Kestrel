//! Fixed-rate local transform clips for scene files. Keep edit frames integral
//! so scrubbing, a long-running loop and headless tools agree at key boundaries.
use crate::{Error, Node, Result, require};
use glam::{Quat, Vec3};
use kestrel_animation::{Ease, Keyframe, Track, Transform};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    Once,
    #[default]
    Loop,
    PingPong,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Linear,
    #[default]
    Smooth,
    Hold,
    EaseIn,
    EaseOut,
    Sine,
}
impl From<Curve> for Ease {
    fn from(value: Curve) -> Self {
        match value {
            Curve::Linear => Self::Linear,
            Curve::Smooth => Self::SmoothStep,
            Curve::Hold => Self::Hold,
            Curve::EaseIn => Self::CubicIn,
            Curve::EaseOut => Self::CubicOut,
            Curve::Sine => Self::SineInOut,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoseKey {
    pub frame: u32,
    #[serde(default)]
    pub ease: Curve,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<Vec3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Quat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Vec3>,
}
impl PoseKey {
    pub fn new(frame: u32, translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self {
            frame,
            translation: Some(translation),
            rotation: Some(rotation),
            scale: Some(scale),
            ease: Curve::Smooth,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Animation {
    pub frames: u32,
    pub playback: Repeat,
    pub keys: Vec<PoseKey>,
}
impl Default for Animation {
    fn default() -> Self {
        Self {
            frames: 120,
            playback: Repeat::Loop,
            keys: Vec::new(),
        }
    }
}
impl Animation {
    pub fn record(&mut self, mut key: PoseKey) {
        self.frames = self.frames.max(key.frame);
        match self.keys.binary_search_by_key(&key.frame, |k| k.frame) {
            Ok(i) => {
                key.ease = self.keys[i].ease;
                self.keys[i] = key;
            }
            Err(i) => self.keys.insert(i, key),
        }
    }
    pub(crate) fn compile(self, n: &Node) -> Result<Channel> {
        require(
            (1..=36000).contains(&self.frames),
            "clip length must be 1..36000 frames",
        )?;
        require(
            (1..=2048).contains(&self.keys.len()),
            "a clip needs 1..2048 keys",
        )?;
        let rest = Transform {
            translation: n.translation,
            rotation: n.rotation,
            scale: n.scale,
        };
        let mut values = Vec::with_capacity(self.keys.len());
        for key in self.keys {
            let transform = Transform {
                translation: key.translation.unwrap_or(rest.translation),
                rotation: key.rotation.unwrap_or(rest.rotation),
                scale: key.scale.unwrap_or(rest.scale),
            };
            require(
                key.frame <= self.frames
                    && transform.translation.abs().max_element() <= 1e5
                    && transform.scale.abs().max_element() <= 1e4
                    && transform.scale.abs().min_element() >= 0.0001
                    && transform.scale.signum() == rest.scale.signum(),
                "key exceeds clip length or would produce an invalid transform",
            )?;
            values.push(Keyframe::new(key.frame as f32, transform).with_ease(key.ease.into()));
        }
        let track = Track::new(values).map_err(|e| Error(e.to_string()))?;
        Ok(Channel {
            track,
            rest,
            frames: self.frames.into(),
            playback: self.playback,
        })
    }
}

pub(crate) struct Channel {
    rest: Transform,
    track: Track<Transform>,
    frames: u64,
    playback: Repeat,
}
impl Channel {
    pub fn at(&self, tick: u64) -> Transform {
        let frame = match self.playback {
            Repeat::Once => tick.min(self.frames),
            Repeat::Loop => tick % self.frames,
            Repeat::PingPong => self.frames - (tick % (self.frames * 2)).abs_diff(self.frames),
        };
        self.sample(Some(frame as u32))
    }
    pub fn sample(&self, frame: Option<u32>) -> Transform {
        match frame {
            None => self.rest,
            Some(f) => self
                .track
                .sample(f.min(self.frames as u32) as f32)
                .expect("finite frame within a validated track"),
        }
    }
}

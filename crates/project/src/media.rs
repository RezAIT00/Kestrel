//! Frame selection and metadata are independent of the rendering backend.
use crate::{Repeat, Result, require};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct ClipInfo {
    pub name: String,
    pub duration: f32,
}
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AssetInfo {
    Image {
        width: u32,
        height: u32,
    },
    Model {
        vertices: usize,
        triangles: usize,
        skins: usize,
        clips: Vec<ClipInfo>,
    },
}

/// Controls the model's internal hierarchy, independently of the node transform.
/// Blend clip indices are zero-based. None blends towards the bind pose.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Animator {
    pub clip: usize,
    pub playback: Repeat,
    pub speed: f32,
    pub offset: f32,
    pub playing: bool,
    pub blend_clip: Option<usize>,
    pub blend: f32,
}
impl Default for Animator {
    fn default() -> Self {
        Self {
            clip: 0,
            playback: Repeat::Loop,
            speed: 1.,
            offset: 0.,
            playing: true,
            blend_clip: None,
            blend: 0.,
        }
    }
}
impl Animator {
    pub(crate) fn validate(self) -> Result<()> {
        require(
            self.speed.abs() <= 64.
                && self.offset.abs() <= 86400.
                && (0. ..=1.).contains(&self.blend),
            "invalid animation rate, offset or blend factor",
        )
    }
    /// Resolve the timeline against one clip length in seconds.
    pub fn sample_time(self, elapsed: f32, duration: f32) -> f32 {
        if !duration.is_finite() || duration <= 0. || !elapsed.is_finite() {
            return 0.;
        }
        let t = self.offset
            + if self.playing {
                elapsed * self.speed
            } else {
                0.
            };
        match self.playback {
            Repeat::Loop => t.rem_euclid(duration),
            Repeat::Once => t.clamp(0., duration),
            Repeat::PingPong => duration - (t.rem_euclid(2. * duration) - duration).abs(),
        }
    }
}

/// Row-major grid on an imported image. A zero frame count selects all
/// remaining cells. Ping-pong playback visits either endpoint only once.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteSheet {
    pub columns: u16,
    pub rows: u16,
    pub first: u32,
    pub frames: u32,
    pub fps: f32,
    pub playback: Repeat,
    pub flip_x: bool,
    pub flip_y: bool,
    pub pixel_art: bool,
}
impl Default for SpriteSheet {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
            first: 0,
            frames: 0,
            fps: 10.,
            playback: Repeat::Loop,
            flip_x: false,
            flip_y: false,
            pixel_art: true,
        }
    }
}
impl SpriteSheet {
    fn cells(self) -> u32 {
        u32::from(self.columns) * u32::from(self.rows)
    }
    pub(crate) fn validate(self) -> Result<()> {
        require(
            (1..=256).contains(&self.columns)
                && (1..=256).contains(&self.rows)
                && self.first < self.cells()
                && self.frames <= self.cells() - self.first
                && (0. ..=240.).contains(&self.fps),
            "invalid sprite sheet grid, frame range or rate",
        )
    }
    pub fn frame(self, seconds: f32) -> u32 {
        let n = if self.frames == 0 {
            self.cells().saturating_sub(self.first)
        } else {
            self.frames
        };
        if n <= 1 {
            return self.first;
        }
        let k = (seconds * self.fps).floor() as u64;
        let end = u64::from(n - 1);
        let index = match self.playback {
            Repeat::Loop => k % u64::from(n),
            Repeat::Once => k.min(end),
            Repeat::PingPong => end - (k % (2 * end)).abs_diff(end),
        };
        self.first.saturating_add(index as u32)
    }
    /// Normalized left, top, width and height. Inset linear samples by a
    /// half texel to prevent a neighboring cell bleeding into the sprite.
    pub fn uv(self, seconds: f32, width: u32, height: u32) -> [f32; 4] {
        let index = self.frame(seconds);
        let cols = u32::from(self.columns).max(1);
        let rows = u32::from(self.rows).max(1);
        let extent = |i: u32, n: u32, pixels: u32, flip: bool| {
            let inset = if self.pixel_art {
                0.
            } else {
                0.5 / pixels.max(1) as f32
            };
            let start = i as f32 / n as f32 + inset;
            let size = 1. / n as f32 - 2. * inset;
            if flip {
                (start + size, -size)
            } else {
                (start, size)
            }
        };
        let (x, w) = extent(index % cols, cols, width, self.flip_x);
        let (y, h) = extent(index / cols, rows, height, self.flip_y);
        [x, y, w, h]
    }
}

impl AssetInfo {
    #[cfg(feature = "import")]
    pub(crate) fn validate(&self, object: &crate::Object) -> Result<()> {
        match self {
            Self::Image { width, height } => {
                if let Some(sheet) = object.sheet {
                    require(
                        width.is_multiple_of(u32::from(sheet.columns))
                            && height.is_multiple_of(u32::from(sheet.rows)),
                        "image dimensions must be divisible by the sprite grid",
                    )?;
                }
            }
            Self::Model { clips, .. } => {
                if let Some(play) = object.animator {
                    require(
                        play.clip < clips.len() && play.blend_clip.is_none_or(|i| i < clips.len()),
                        "model animation index out of range",
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sheet_subsets_endpoints_and_uv_mirroring() {
        let mut s = SpriteSheet {
            columns: 4,
            rows: 2,
            first: 3,
            frames: 3,
            playback: Repeat::PingPong,
            fps: 1.,
            ..Default::default()
        };
        s.validate().unwrap();
        assert_eq!(
            (0..7).map(|i| s.frame(i as f32)).collect::<Vec<_>>(),
            [3, 4, 5, 4, 3, 4, 5]
        );
        assert_eq!(s.uv(1., 32, 16), [0., 0.5, 0.25, 0.5]);
        s.flip_x = true;
        assert_eq!(s.uv(1., 32, 16), [0.25, 0.5, -0.25, 0.5]);
        s.playback = Repeat::Once;
        assert_eq!(s.frame(100.), 5);
        s.frames = 6;
        assert!(s.validate().is_err());
    }
    #[test]
    fn time_may_reverse_hold_loop_or_ping_pong() {
        let mut player = Animator {
            speed: -1.,
            offset: 1.,
            ..Default::default()
        };
        assert_eq!(player.sample_time(1.5, 2.), 1.5);
        player.playback = Repeat::Once;
        assert_eq!(player.sample_time(1.5, 2.), 0.);
        player.playback = Repeat::PingPong;
        assert_eq!(player.sample_time(1.5, 2.), 0.5);
        player.playing = false;
        assert_eq!(player.sample_time(1.5, 2.), 1.);
    }
}

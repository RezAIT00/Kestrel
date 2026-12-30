#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod clip;
mod ik;
mod skeleton;
mod sprite;
mod timeline;
mod track;

pub use clip::{Animator, Clip, JointTrack, RootMotion};
pub use ik::IkSolution;
pub use skeleton::{Joint, LayerMode, Skeleton, Transform};
pub use sprite::{SpriteClip, SpriteFrame, SpritePlayer};
pub use timeline::{Marker, Playback, Playhead, Step, Timeline};
pub use track::{Ease, Interpolate, Keyframe, Track, TrackCursor, Tween};

/// Errors encountered while constructing or evaluating animation data.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnimationError {
    Empty(&'static str),
    InvalidDuration,
    InvalidTime,
    StepTooLarge,
    InvalidKey(usize),
    InvalidValue,
    InvalidMarker(usize),
    InvalidWeight,
    InvalidJoint(usize),
    DuplicateTrack(usize),
    TrackTooLong(usize),
    CyclicHierarchy(usize),
    InvalidBind(usize),
    Length { expected: usize, actual: usize },
    WrongTimeline,
    NotRoot(usize),
    DegenerateBone,
    UnsupportedScale(usize),
}

impl std::fmt::Display for AnimationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use AnimationError::*;
        match self {
            Empty(what) => write!(f, "{what} cannot be empty"),
            InvalidDuration => f.write_str("invalid duration or frame rate"),
            InvalidTime => f.write_str("time must be finite"),
            StepTooLarge => f.write_str("step exceeds the signed 32-bit cycle range"),
            InvalidKey(i) => write!(f, "key {i} has invalid data or is out of order"),
            InvalidValue => f.write_str("expected finite values and unit rotations"),
            InvalidMarker(i) => write!(f, "marker {i} lies outside the timeline"),
            InvalidWeight => f.write_str("expected a weight in 0..=1"),
            InvalidJoint(i) => write!(f, "joint index {i} is out of bounds"),
            DuplicateTrack(i) => write!(f, "joint {i} has multiple tracks"),
            TrackTooLong(i) => write!(f, "joint {i} has a key after the clip ends"),
            CyclicHierarchy(i) => write!(f, "cycle in hierarchy at joint {i}"),
            InvalidBind(i) => write!(f, "invalid or singular bind transform at joint {i}"),
            Length { expected, actual } => write!(f, "expected {expected} elements, got {actual}"),
            WrongTimeline => f.write_str("playback step belongs to another timeline"),
            NotRoot(i) => write!(f, "joint {i} has a parent"),
            DegenerateBone => f.write_str("IK needs two connected nonzero bones"),
            UnsupportedScale(i) => write!(f, "IK needs positive uniform scale at joint {i}"),
        }
    }
}

impl std::error::Error for AnimationError {}

type Result<T> = std::result::Result<T, AnimationError>;

fn duration(seconds: f32) -> Result<()> {
    if seconds.is_finite() && seconds > 0.0 {
        Ok(())
    } else {
        Err(AnimationError::InvalidDuration)
    }
}

fn time(seconds: f32) -> Result<()> {
    seconds
        .is_finite()
        .then_some(())
        .ok_or(AnimationError::InvalidTime)
}

fn weight(value: f32) -> Result<()> {
    (0.0..=1.0)
        .contains(&value)
        .then_some(())
        .ok_or(AnimationError::InvalidWeight)
}

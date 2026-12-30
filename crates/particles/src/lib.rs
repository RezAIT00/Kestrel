#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod config;
mod curve;
mod emitter;
mod pool;
pub mod presets;
mod render;
mod sample;

pub use config::*;
pub use curve::{Curve, Gradient};
pub use emitter::*;
pub use pool::{EmitterId, EmitterPool};
pub use render::{Billboard, RibbonMesh, RibbonVertex, Sprite2d, UvRect};

use std::fmt;

/// Errors are reported before changing the running simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleError {
    /// The field or constraint that failed validation.
    Invalid(&'static str),
    /// The requested storage exceeds address or index limits.
    CapacityOverflow,
    /// Storage could not be reserved.
    AllocationFailed,
}

impl fmt::Display for ParticleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::CapacityOverflow => f.write_str("particle capacity exceeds index limits"),
            Self::AllocationFailed => f.write_str("could not reserve particle storage"),
        }
    }
}

impl std::error::Error for ParticleError {}

fn reserve<T>(count: usize) -> Result<Vec<T>, ParticleError> {
    if count > (isize::MAX as usize) / std::mem::size_of::<T>().max(1) {
        return Err(ParticleError::CapacityOverflow);
    }
    let mut items = Vec::new();
    items
        .try_reserve_exact(count)
        .map_err(|_| ParticleError::AllocationFailed)?;
    Ok(items)
}

fn require(ok: bool, why: &'static str) -> Result<(), ParticleError> {
    if ok {
        Ok(())
    } else {
        Err(ParticleError::Invalid(why))
    }
}

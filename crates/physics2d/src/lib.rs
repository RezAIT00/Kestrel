#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod body;
mod collision;
mod joint;
mod query;
mod shape;
mod solver;
mod world;

pub use body::{Body, BodyId, BodyKind, Layers, Pose};
pub use collision::{Contact, ContactPoint};
pub use joint::{Joint, JointId, JointKind, Motor};
pub use query::{Character, Movement, QueryFilter, RayHit};
pub use shape::{Aabb, Convex, Shape};
pub use world::{Event, EventKind, Settings, StepReport, World};

/// Invalid input is rejected before advancing a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidShape,
    InvalidBody,
    InvalidJoint,
    InvalidSettings,
    InvalidTime,
    InvalidQuery,
    UnknownBody(BodyId),
    NumericalOverflow,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidShape => {
                "expected positive finite dimensions or a nondegenerate convex hull"
            }
            Self::InvalidBody => "invalid body pose, velocity, mass, material or force",
            Self::InvalidJoint => "invalid anchors, endpoints, joint length or motor",
            Self::InvalidSettings => "invalid solver settings or gravity",
            Self::InvalidTime => "frame duration must be finite and nonnegative",
            Self::InvalidQuery => "invalid query bounds, geometry or direction",
            Self::UnknownBody(id) => return write!(f, "unknown body {id:?}"),
            Self::NumericalOverflow => "physics state exceeded the supported numeric range",
        })
    }
}

impl std::error::Error for Error {}

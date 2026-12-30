#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod crowd;
mod flow;
mod grid;
mod mesh;

use std::fmt;

pub use crowd::{Agent, Crowd};
pub use flow::FlowField;
pub use glam::{UVec2 as Cell, Vec2, Vec3};
pub use grid::{Grid, GridEdit, GridPath, GridSearch, Movement};
pub use mesh::{LinkTraversal, NavMesh, NavPath, OffMeshLink, Portal, SurfacePoint};

/// Invalid inputs and failed queries. Indices refer to the input slice or
/// insertion order. Invalid edits leave the navigation data unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NavError {
    InvalidSize,
    OutOfBounds(Cell),
    Blocked(Cell),
    InvalidWeight,
    InvalidHeight,
    NoGoals,
    Unreachable,
    StaleGrid,
    InvalidPolygon(usize),
    NonManifold(usize),
    UnknownPolygon(usize),
    UnknownLink(usize),
    InvalidLink,
    InvalidPoint,
    OutsideMesh,
    InvalidTimeStep,
    InvalidAgent(usize),
    AgentBlocked(usize),
}

impl fmt::Display for NavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSize => write!(f, "empty or oversized grid"),
            Self::OutOfBounds(c) => write!(f, "cell {c} is outside the grid"),
            Self::Blocked(c) => write!(f, "cell {c} is blocked"),
            Self::InvalidWeight => write!(f, "terrain weights must be positive"),
            Self::InvalidHeight => write!(
                f,
                "heights and step limits must be finite, with nonnegative step limits"
            ),
            Self::NoGoals => write!(f, "at least one flow goal is required"),
            Self::Unreachable => write!(f, "no traversable route between endpoints"),
            Self::StaleGrid => write!(f, "path or field belongs to a different grid revision"),
            Self::InvalidPolygon(i) => write!(f, "invalid convex walkable polygon {i}"),
            Self::NonManifold(i) => write!(f, "ambiguous shared edge at polygon {i}"),
            Self::UnknownPolygon(i) => write!(f, "unknown polygon {i}"),
            Self::UnknownLink(i) => write!(f, "unknown off-mesh link {i}"),
            Self::InvalidLink => write!(f, "invalid off-mesh link cost or endpoints"),
            Self::InvalidPoint => write!(f, "invalid position or snap distance"),
            Self::OutsideMesh => write!(f, "no enabled surface within snap distance"),
            Self::InvalidTimeStep => write!(f, "invalid time step or too many substeps"),
            Self::InvalidAgent(i) => write!(f, "invalid parameters for agent {i}"),
            Self::AgentBlocked(i) => write!(f, "agent {i} overlaps an obstacle or grid boundary"),
        }
    }
}

impl std::error::Error for NavError {}

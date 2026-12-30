use crate::NodeId;
use std::{error::Error, fmt};

/// Failures are reported before any changes reach the live scene.
#[derive(Debug)]
pub enum SceneError {
    Json(serde_json::Error),
    UnsupportedVersion(u32),
    DuplicateId(NodeId),
    MissingNode(NodeId),
    MissingParent {
        id: NodeId,
        parent: NodeId,
    },
    Cycle(NodeId),
    InvalidTransform(NodeId),
    EmptyTransformEdit(NodeId),
    MissingComponent {
        id: NodeId,
        key: String,
    },
    PrefabRoots(usize),
    InvalidNextId(u64),
    IdExhausted,
    RevisionConflict {
        expected: u64,
        actual: u64,
    },
    RevisionExhausted,
    NothingToUndo,
    NothingToRedo,
    /// The zero-based operation index within a patch.
    Operation {
        index: usize,
        source: Box<SceneError>,
    },
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "invalid scene or patch JSON: {err}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported scene version {v}"),
            Self::DuplicateId(id) => write!(f, "duplicate node ID {id}"),
            Self::MissingNode(id) => write!(f, "node {id} does not exist"),
            Self::MissingParent { id, parent } => {
                write!(f, "node {id} has missing parent {parent}")
            }
            Self::Cycle(id) => write!(f, "cyclic ancestry for node {id}"),
            Self::InvalidTransform(id) => {
                write!(f, "node {id} has a non-finite transform or zero quaternion")
            }
            Self::EmptyTransformEdit(id) => write!(f, "no transform fields supplied for node {id}"),
            Self::MissingComponent { id, key } => write!(f, "node {id} has no component {key:?}"),
            Self::PrefabRoots(n) => write!(f, "expected one prefab root, found {n}"),
            Self::InvalidNextId(id) => write!(f, "invalid snapshot next_id {id}"),
            Self::IdExhausted => f.write_str("no more automatic node IDs"),
            Self::RevisionConflict { expected, actual } => write!(
                f,
                "expected revision {expected}, current revision is {actual}"
            ),
            Self::RevisionExhausted => f.write_str("scene revision exhausted"),
            Self::NothingToUndo => f.write_str("no changes to undo"),
            Self::NothingToRedo => f.write_str("no changes to redo"),
            Self::Operation { index, source } => write!(f, "ops[{index}]: {source}"),
        }
    }
}

impl Error for SceneError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            Self::Operation { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for SceneError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

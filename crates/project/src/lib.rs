//! Shared headless project model for the player, editor and AI tools.
#![forbid(unsafe_code)]
mod clip;
mod components;
mod design;
mod effects;
#[cfg(feature = "import")]
pub mod embedded;
pub mod files;
#[cfg(all(feature = "import", not(target_arch = "wasm32")))]
pub mod folder;
mod game;
mod gameplay;
mod landscape;
mod logic;
mod material;
mod media;
mod obstacles;
mod physics;
mod platform;
mod playtest;
mod policy;
mod prepared;
use prepared::Prepared;
mod replay;
mod route;
mod rust_script;
mod simulation;
mod tiles;
mod tools;
pub use clip::{Animation, Curve, PoseKey, Repeat};
pub use components::*;
pub use design::{LevelSize, Pace, Recipe, Theme};
pub use effects::{ParticlePreset, ParticleStyle};
pub use game::{BestRun, Campaign, Checkpoint, GameFile, MAX_GAME_BYTES, MAX_LEVELS};
pub use gameplay::{Anchor, Label, Objective, Receiver, Trigger, TriggerMode};
pub use kestrel_scene::{Edit, Node, NodeId, Patch, Prefab, Scene};
pub use landscape::{Ground, Landscape, Sculpt, SculptTool, TerrainLayer, TerrainPreset};
pub use material::{
    MaterialMaps, MaterialPattern, MaterialStyle, Surface, SurfaceAlpha, SurfaceImages,
};
pub use media::{Animator, AssetInfo, ClipInfo, SpriteSheet};
pub use obstacles::Obstacle;
pub use physics::PhysicsStats;
pub use platform::PlatformState;
pub use policy::{Coach, Controller, POLICY_FEATURES, PolicyDomain, PolicyFile, PolicyReport};
pub use replay::{Expectations, MAX_REPLAY_TICKS, Probe, Recorder, Replay};
pub use route::Navigator;
pub use simulation::{Contact, HitKind, Perception, RangeRay, SenseConfig, SenseHit};
pub use simulation::{
    Controls, Cue, DT, HZ, Object, ScriptSnapshot, Simulation, WalkCamera, WalkState,
};
use std::fmt;
pub use tiles::{Board, TILE_CODES, TILE_NAMES, TileLayer};
pub use tools::{Action, Project, Reload, describe};

#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<kestrel_scene::SceneError> for Error {
    fn from(e: kestrel_scene::SceneError) -> Self {
        Self(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self(e.to_string())
    }
}
pub type Result<T> = std::result::Result<T, Error>;

fn require(ok: bool, why: impl Into<String>) -> Result<()> {
    if ok { Ok(()) } else { Err(Error(why.into())) }
}

/// Source documents shipped with Studio, the CLI and the player.
pub const SAMPLES: [(&str, &str); 9] = [
    (
        "beacon",
        include_str!("../../../samples/beacon.kestrel.json"),
    ),
    (
        "starwake",
        include_str!("../../../samples/starwake.kestrel.json"),
    ),
    (
        "mosslight",
        include_str!("../../../samples/mosslight.kestrel.json"),
    ),
    ("yard", include_str!("../../../samples/yard.kestrel.json")),
    (
        "pinfall",
        include_str!("../../../samples/pinfall.kestrel.json"),
    ),
    (
        "sunstep",
        include_str!("../../../samples/sunstep.kestrel.json"),
    ),
    (
        "ridgeline",
        include_str!("../../../samples/ridgeline.kestrel.json"),
    ),
    ("relay", include_str!("../../../samples/relay.kestrel.json")),
    ("vault", include_str!("../../../samples/vault.kestrel.json")),
];

//! Kestrel, a modular native and web game engine.
//!
//! Use the same [Game] in a window or with the headless [Runner] for tests,
//! multiplayer servers and AI simulations. Without default features, the
//! core depends only on math, input and the ECS.
#![forbid(unsafe_code)]
mod clock;
mod runner;
pub use clock::{Clock, Frame, Step};
pub use glam as math;
pub use kestrel_ecs as ecs;
pub use kestrel_ecs::Rng;
pub use kestrel_input as input;
#[cfg(feature = "project")]
pub use kestrel_project as project;
pub use runner::{Config, Engine, Game, Plugin, Runner};

#[cfg(feature = "window")]
mod host;
#[cfg(feature = "window")]
pub use host::{Graphics, RenderMetrics, run};
#[cfg(feature = "window")]
pub use miniquad as platform;
#[cfg(feature = "postfx")]
mod postfx;
#[cfg(feature = "postfx")]
pub use postfx::PostProcess;

#[cfg(feature = "ai")]
pub use kestrel_ai as ai;
#[cfg(feature = "animation")]
pub use kestrel_animation as animation;
#[cfg(feature = "assets")]
pub use kestrel_assets as assets;
#[cfg(feature = "audio")]
pub use kestrel_audio as audio;
#[cfg(feature = "bridge")]
pub use kestrel_bridge as bridge;
#[cfg(feature = "2d")]
pub use kestrel_draw2d as draw2d;
#[cfg(feature = "3d")]
pub use kestrel_draw3d as draw3d;
#[cfg(feature = "geometry")]
pub use kestrel_geometry as geometry;
#[cfg(feature = "import")]
pub use kestrel_import as import;
#[cfg(feature = "nav")]
pub use kestrel_nav as nav;
#[cfg(feature = "net")]
pub use kestrel_net as net;
#[cfg(feature = "particles")]
pub use kestrel_particles as particles;
#[cfg(feature = "physics2d")]
pub use kestrel_physics2d as physics2d;
#[cfg(feature = "physics3d")]
pub use kestrel_physics3d as physics3d;
#[cfg(feature = "scene")]
pub use kestrel_scene as scene;
#[cfg(feature = "script")]
pub use kestrel_script as script;
#[cfg(feature = "sockets")]
pub use kestrel_sockets as sockets;
#[cfg(feature = "tasks")]
pub use kestrel_tasks as tasks;
#[cfg(feature = "terrain")]
pub use kestrel_terrain as terrain;
#[cfg(feature = "tiles")]
pub use kestrel_tiles as tiles;
#[cfg(feature = "ui")]
pub use kestrel_ui as ui;

#[cfg(all(any(feature = "2d", feature = "3d"), feature = "particles"))]
pub mod effects;
#[cfg(all(feature = "ui", feature = "2d"))]
pub mod interface;
#[cfg(all(feature = "import", feature = "3d"))]
pub mod model;

pub mod prelude {
    #[cfg(feature = "2d")]
    pub use crate::draw2d::{Camera2D, DrawList, Rect, Sprite};
    #[cfg(feature = "3d")]
    pub use crate::draw3d::{Camera3D, Lighting, Material, MeshId};
    pub use crate::ecs::{Entity, World};
    #[cfg(feature = "geometry")]
    pub use crate::geometry::{Image, Mesh, Vertex};
    pub use crate::input::{Key, MouseButton};
    pub use crate::{Config, Engine, Frame, Game, Plugin, Rng, Runner, Step};
    #[cfg(feature = "window")]
    pub use crate::{Graphics, run};
    pub use glam::{Mat4, Quat, Vec2, Vec3, Vec4, vec2, vec3, vec4};
}

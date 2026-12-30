#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod body;
mod capsule;
mod character;
mod collision;
mod query;
mod sleep;
mod solver;
mod spatial;
mod sweep;
mod world;

pub use body::{Body, BodyId, BodyKind, Joint, JointId, JointKind, PhysicsError, Shape};
pub use capsule::{Capsule, CapsuleHit};
pub use character::{CharacterController, CharacterMotion};
pub use query::{QueryFilter, RayHit};
pub use sleep::SleepSettings;
pub use spatial::QueryIndex;
pub use sweep::SweepHit;
pub use world::{CollisionEvent, Contact, EventKind, Settings, StepStats, World};

#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod pack;
mod path;
mod store;
mod vfs;
#[cfg(not(target_family = "wasm"))]
mod worker;

pub use pack::{Pack, PackWriter, pack_directory};
pub use path::AssetPath;
pub use store::{Assets, Completion, Handle, LoadContext, LoadRequest, LoadResult, LoadState};
pub use vfs::{FileMount, MemoryMount, Mount, Vfs};
#[cfg(not(target_family = "wasm"))]
pub use worker::AssetWorker;

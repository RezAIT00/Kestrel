//! Arc Rally. One deterministic, fixed-step simulation shared by practice,
//! local versus, headless host and native/browser prediction clients.
#![forbid(unsafe_code)]
pub mod client;
#[cfg(not(target_arch = "wasm32"))]
pub mod host;
mod protocol;
pub mod sim;

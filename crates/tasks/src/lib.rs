#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod graph;
mod pool;
mod profile;
mod scoped;
mod timing;

pub use graph::{GraphError, GraphReport, JobGraph, NodeId, NodeOutcome, NodeReport};
pub use pool::{CancellationToken, Job, JobError, JobResult, SubmitError, TaskPool};
pub use profile::{FrameProfile, FrameProfiler, ProfileError, Span, SpanGuard};
#[cfg(not(target_family = "wasm"))]
pub use timing::InstantClock;
pub use timing::{Clock, Distribution, FrameBudget, FrameTiming, benchmark};

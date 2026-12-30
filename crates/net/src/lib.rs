#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod codec;
mod interpolation;
mod peer;
mod rollback;
mod snapshot;
#[cfg(not(target_family = "wasm"))]
mod udp;
mod wire;

pub use codec::{CodecError, Decoder, Encoder};
pub use interpolation::InterpolationBuffer;
pub use peer::{Message, Peer, ReceiveError, SendError, Stats};
pub use rollback::{PredictionError, Rollback};
pub use snapshot::{MAX_SNAPSHOT_SIZE, Snapshot, SnapshotError};
#[cfg(not(target_family = "wasm"))]
pub use udp::UdpTransport;
pub use wire::{Channel, Datagram, Frame, MAX_DATAGRAM_SIZE, MAX_PAYLOAD_SIZE, WINDOW_SIZE};

/// A simulation step number. Tick zero can represent the initial state.
pub type Tick = u64;

//! Bounded binary WebSocket transport for Kestrel games.
//!
//! Enable the `sockets` feature on Kestrel. The client interface is shared
//! across native and browser games. Native games can also bind a `Listener`
//! (native only). No threads, connections or browser prompts start on import.
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
pub use native::{Listener, Socket};
#[cfg(target_arch = "wasm32")]
pub use web::Socket;

/// Largest allowed payload, in bytes.
pub const MAX_MESSAGE: usize = 16384;
/// Maximum number of unconsumed inbound messages per socket.
pub const QUEUE_CAPACITY: usize = 32;

/// Connection lifecycle, sampled without waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// Resolving an address or performing a handshake.
    Connecting = 0,
    /// The binary stream is ready.
    Open = 1,
    /// Either peer performed an orderly close.
    Closed = 2,
    /// An I/O or protocol error terminated the connection.
    Failed = 3,
}

/// Errors detected before a send or connect can enter the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The endpoint is malformed or unsupported on this target.
    InvalidEndpoint,
    /// The network worker could not start.
    Unavailable,
    /// The connection is not in the open state.
    NotOpen,
    /// The transport has reached its write budget. Try again later.
    Busy,
    /// Payload exceeds [MAX_MESSAGE].
    TooLarge,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidEndpoint => "use a valid WebSocket endpoint",
            Self::Unavailable => "could not start the socket transport",
            Self::NotOpen => "connection is not open",
            Self::Busy => "socket send queue is full",
            Self::TooLarge => "message exceeds 16 KiB",
        })
    }
}
impl std::error::Error for Error {}

fn validate(endpoint: &str) -> Result<(), Error> {
    let rest = endpoint
        .strip_prefix("ws://")
        .or_else(|| {
            if cfg!(target_arch = "wasm32") {
                endpoint.strip_prefix("wss://")
            } else {
                None
            }
        })
        .ok_or(Error::InvalidEndpoint)?;
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if endpoint.len() > 2048
        || endpoint
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
        || authority.is_empty()
        || authority.contains('@')
        || rest.contains(['#', '\\'])
    {
        return Err(Error::InvalidEndpoint);
    }
    Ok(())
}

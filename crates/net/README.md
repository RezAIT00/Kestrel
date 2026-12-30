# kestrel-net

Dependency-free game networking for native and WebAssembly targets. Drive a
`Peer` for each remote endpoint with complete datagrams and monotonic elapsed
time. The simulation tools also work independently of the network protocol.

## Exchanging messages

```rust
use kestrel_net::{Channel, Peer};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Peer::new(17);
    let mut server = Peer::new(17);
    client.send(Channel::ReliableOrdered, b"spawn")?;
    let now = Duration::ZERO;
    while let Some(packet) = client.poll_transmit(now) {
        for event in server.receive(&packet)? {
            assert_eq!(event.payload, b"spawn");
        }
    }
    while let Some(ack) = server.poll_transmit(now) {
        client.receive(&ack)?;
    }
    assert_eq!(client.pending_reliable(), 0);
    Ok(())
}
```

Drain both peers every update, including idle frames, with a fixed time per
drain. `poll_transmit` counts each returned packet as sent. For backpressure,
`try_transmit` commits a send only when its callback returns `Ok(true)`.
On native targets, use `UdpTransport::try_recv_from` and route by source
address. Try a real two-socket exchange with
`cargo run -p kestrel-net --example udp_loopback`. On the web, supply your
own message transport and elapsed time, or use the optional [Kestrel WebSocket transport](../../docs/multiplayer.md#transport-and-prediction).

- Each channel holds 64 outgoing messages. Check `available` or handle
  `SendError::Full`. A reliable sequence gap can pin the send window while
  later messages are already selectively acknowledged.
- `ReliableOrdered` buffers gaps, suppresses duplicates and retries missing
  messages every 100 ms by default. `Unreliable` sends once and delivers in
  arrival order, suppressing duplicates and dropping messages 64 or more
  sequence positions behind the latest. Each channel uses wrapping u32
  sequences. A packet must expire before half the sequence space is reused.
- Datagrams fit 1,200 bytes with an 18-byte header and up to 1,182 bytes of
  payload. There is no fragmentation. `Encoder` and `Decoder` support
  little-endian integers, finite f32 values and u16-length-prefixed bytes or
  UTF-8. Call `Decoder::finish` to reject trailing data.
- Agree on a fresh shared session ID per connection. It only filters stale
  packets. Hosts handle endpoint validation, authentication, congestion
  control, timeouts and reconnection. Retries continue until acknowledged or
  the peer is dropped.

## Fixed-tick prediction

```rust
use kestrel_net::{PredictionError, Rollback, Tick};

fn step(x: &mut i32, _: Tick, local: &i32, remote: &i32) {
    *x += local + remote;
}

fn main() -> Result<(), PredictionError> {
    let mut game = Rollback::new(0, 0, 0, 120);
    game.advance(1, None, step)?;
    game.advance(1, None, step)?;
    assert_eq!(*game.state(), 2);
    assert_eq!(game.confirm_remote(1, 3, step)?, 2);
    assert_eq!(*game.state(), 8);
    game.reconcile(1, 10, 3, step)?;
    assert_eq!(*game.state(), 14);
    Ok(())
}
```

Ticks identify states **after** a simulation step. Missing remote input
repeats the previous value. Keep the step deterministic and separate from
rendering, audio and other side effects. History costs one cloned state per
step plus a baseline. Queue future input in the host and resync from a full
state if a correction predates retained history.

## Snapshots and rendering

`Snapshot::new` accepts up to 1,171 bytes of stable application state.
`encode(None)` sends a full snapshot. `encode(Some(&base))` uses changed
byte ranges only when shorter. Both ends must retain identical baseline
bytes for a given tick. Use confirmed baselines, send periodic full states
and handle `SnapshotError::BaselineRequired` by requesting a fresh one.
`Snapshot::decode_with` looks up baselines by tick.

For remote rendering, insert decoded values into an `InterpolationBuffer`.
Sample a few ticks behind the newest state with a fractional tick and a
custom blend function, such as vector lerp or quaternion slerp. The buffer
accepts out-of-order samples and clamps outside the retained range.

Run `cargo test -p kestrel-net` for deterministic packet loss, delay,
duplication and rollback tests. They use a simulated clock.

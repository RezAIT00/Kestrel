# Arc Rally and multiplayer games

Arc Rally is a complete Rust game with solo practice, two people on one device and a two-seat WebSocket room. The regular scene player and Studio do not require a socket. The arena has its own Rust simulation and UI.

## Play

Open `games/arena.html` from the extracted SDK, launch `kestrel-arena.exe` or run `kestrel arena`. The game stays offline in the menu, practice and local versus modes. First to five goals wins. The clock ends play after 90 seconds of active time. A tied match ends in a draw. A new match begins automatically.

| Action | Keyboard | Touch or pointer |
| --- | --- | --- |
| Practice | 1 or Space | Practice |
| Same device | 2 | Local VS |
| Join a host | J | Join Room |
| Steer | WASD or arrows | Drag toward a point |
| Dash | Space | Dash |
| Two players | WASD and Space, arrows and Enter | Begin one drag on each half. Use P1 Dash and P2 Dash. |
| Pause or restart offline | P or R | Use Menu to start a new game |
| Leave the match | Esc | Menu |

The first two standard gamepads also work. Use the left stick to steer and the south face button to dash. In portrait the rink turns so Azure starts at the bottom. The two segmented bars show dash recharge.

## Host and join

Run these in separate terminals in the Windows SDK folder, or replace `.\kestrel.exe` with `cargo kestrel` in the engine checkout.

```powershell
.\kestrel.exe arena --serve
.\kestrel.exe arena --connect ws://127.0.0.1:3791
```

Open the browser version and choose **Join room**. The default uses this same loopback address. Native clients and file-based browser clients can share the room. Empty seats are filled by bots. A player can leave and another can take over without restarting the match. Once both seats are empty the room resets. The host rejects further players while both seats are occupied.

To play over a trusted LAN, bind the host to the machine's own LAN IP with `--serve IP:3791` and use `ws://IP:3791` from another device. Use a real numeric address in place of IP. Some networks and browsers restrict access from local files. No port forwarding or public hosting is required. Stop the host with Ctrl+C.

The sample uses unencrypted WebSockets and has no user authentication, matchmaking, NAT traversal, public relay, or disconnect recovery for the original identity. Keep it on a trusted network. The native listener accepts clients without a browser Origin header and local HTML files with a null origin. A custom host can call `Listener::set_web_origin` to allow one additional exact web origin. Browser clients also support `wss://` with an appropriate server. Native clients currently accept `ws://`.

## Start a game from this template

```sh
kestrel warm arena
kestrel new my-arena arena
kestrel dev my-arena --build
kestrel dev my-arena --web my-arena.html --release
```

Inside the generated project run `cargo run`, `cargo run -- --serve` and `cargo test`. Change the rules in `src/sim.rs`, input handling in `src/controls.rs` and graphics in `src/paint/`. The host has no graphical window and can run separately. The engine checkout also supports `cargo run --release -p kestrel-arena -- --serve`.

## Transport and prediction

Use the optional `sockets` feature for `kestrel::sockets` and `kestrel::net`. A native listener accepts connections without waiting for their handshakes. Native sockets run one network worker per connection. Browser games use the embedded WebSocket plugin. Every client exposes `connect`, `state`, `try_send`, `try_recv` and `close`. Binary messages are limited to 16 KiB. Each incoming queue holds 32 messages. Handle send backpressure and drain incoming messages each frame. A stalled receiver closes the connection if its queue fills.

```rust
use kestrel::sockets::{Socket, State};

let mut client = Socket::connect("ws://127.0.0.1:3791")?;
// Call this part from your game's update loop.
if client.state() == State::Open {
    while let Some(packet) = client.try_recv() {
        // Decode according to your game's protocol.
        println!("Received {} bytes", packet.len());
    }
}
```

The example host advances a 60 Hz world. Clients send sequenced input. Position, score, dash cooldown and time are all computed by the host. It broadcasts compact snapshots at 30 Hz with the last accepted input sequence. The client keeps a short interpolation history for the disc and remote skater. It predicts the local skater by replaying up to six pending inputs. Stale input stops after 15 ticks and a session expires after 300 ticks without a command. Physics interactions always resolve on the host. The native UDP, acknowledgement and rollback utilities in `kestrel::net` are available separately.

## Test with agents

Use `kestrel arena --probe ws://127.0.0.1:3791 --ticks 300` to join a running room as a headless bot. It emits a JSON summary with seat, acknowledgements, snapshots, score and touches. `--serve 127.0.0.1:0 --ticks 600` chooses a free loopback port, prints the matching URL and exits after ten seconds.

In the browser, `await Kestrel.request("arena")` returns match and connection state. Send `"solo"`, `"local"` or `"menu"` to change the mode, or `await Kestrel.request("join", {endpoint:"ws://127.0.0.1:3791"})` to connect. These commands are specific to the arena. The scene player's separate tooling API uses `Kestrel.invoke`.

Run `python tools/check_arena.py` from the engine checkout after packaging. It tests offline play and four simultaneous contacts, then starts an ephemeral loopback room, connects native and browser peers, replaces a player and checks disconnect handling.

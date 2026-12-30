# Kestrel assets

Typed storage, asynchronous load tickets, hot reload, virtual filesystems and
deterministic KPAK archives with no dependencies.

## Loading and hot reload

Each `Assets<T>` owns its handles. Use `insert` for generated values or
`request` for a cached file. Handles survive reloads. Removal invalidates
them even if a new asset reuses the slot. `revision` advances on successful
publication and mutable access.

```rust
use kestrel_assets::{Assets, LoadContext, MemoryMount, Vfs};
use std::io;

fn decode(ctx: &mut LoadContext<'_>, source: &[u8]) -> io::Result<Vec<u8>> {
    let texture = std::str::from_utf8(source).map_err(io::Error::other)?;
    Ok(ctx.read(texture)?.to_vec())
}

# fn main() -> io::Result<()> {
let files = MemoryMount::new();
files.insert("sprite", b"images/hero")?;
files.insert("images/hero", [1, 2])?;
let mut vfs = Vfs::new();
vfs.mount("", files.clone())?;
vfs.enable_watching();

let mut assets = Assets::new();
let hero = assets.request("sprite")?;
assets.load_pending(&vfs, decode);
assert_eq!(assets.get(hero).unwrap(), &[1, 2]);

files.insert("images/hero", [3, 4])?;
for path in vfs.poll_changes() {
    assets.invalidate(path.as_str())?;
}
assert_eq!(assets.get(hero).unwrap(), &[1, 2]);
assets.load_pending(&vfs, decode);
assert_eq!(assets.get(hero).unwrap(), &[3, 4]);
# Ok(())
# }
```

- `LoadContext::read` records root-relative dependencies, including missing
  files. `depend_on` records an edge without reading. Invalidation queues
  transitive dependents once per store, tolerating cycles. Decoders read raw
  VFS data. There is no ordering barrier between decoded assets.
- `state` describes the latest attempt. During `Queued`, `Loading` or
  `Failed`, `get` still exposes the last good value. Failed reloads watch both
  the last good inputs and the most recent failed attempt's inputs.
- Optional polling retains a snapshot per read path and rereads all watched
  files. Poll at a suitable development interval and send the changes to
  every interested store. `unwatch` releases a snapshot. External file
  events can call `invalidate` directly without enabling polling.

## Background work

On native targets, submit `assets.next_load()` jobs to an `AssetWorker`
created with `AssetWorker::spawn(vfs.clone(), decode)`. The worker decodes
in FIFO order on one thread. Bound submissions per frame as its channels
are unbounded. Poll `worker.try_recv()` and publish each result with
`assets.finish(result)`. Use `worker.recv()` for a blocking wait.

For a custom executor or browser fetch, move each job to the executor,
use `job.path()` and `job.depend_on(...)`, and return `job.complete(result)`
to the owning store. A job can also run a decoder with `job.run(&vfs, decode)`.
Finish every job, or invalidate its path to cancel and retry. Late results
return `Completion::Superseded`. WebAssembly supports memory, packs and this
ticket API. Host filesystem access requires platform support.

## Mounts and archives

Mount a `MemoryMount`, `FileMount::new(root)?`, `Pack::from_vec(bytes)?` or
custom `Mount` at `""` or a prefix such as `"audio"`. The last matching mount
wins. Only `NotFound` falls through. Configure mounts before cloning the VFS.

```text
cargo run -p kestrel-assets --bin kestrel-pack -- pack data game.kpak
cargo run -p kestrel-assets --bin kestrel-pack -- list game.kpak
cargo run -p kestrel-assets --bin kestrel-pack -- unpack game.kpak restored
```

`PackWriter` builds small archives in memory. `pack_directory` streams regular
files, omitting empty directories. KPAK v1 uses `KPAK`, version byte 1, three
zero bytes, then a little-endian u32 count (up to 1,000,000 entries).
Each entry has a little-endian u16 name length and u64 data length, followed
by the UTF-8 name and raw payload. Entries sort strictly by name bytes.
`Pack::open(&bytes)` validates the whole archive and indexes names and
offsets. `get` and `entries` borrow payloads directly. VFS reads of a pack
copy the selected payload into an owned shared buffer. The CLI reads a
whole archive for listing and extraction. There is no payload integrity check.

Names use relative UTF-8 paths with `/`, up to 4,096 bytes and 128 components
of up to 255 bytes each. Empty or dot components, control characters,
Windows device names, reserved punctuation and trailing dots or spaces are
rejected. Logical paths are case-sensitive. Filesystems may impose additional
limits or alias names. Extraction uses exclusive creation and fails on
collisions. Outputs must be new with an existing parent. I/O failures may
leave partial output. Use trusted directory trees and avoid concurrent
filesystem changes. Link and reparse point checks cannot prevent a concurrent
directory swap between validation and opening a file.

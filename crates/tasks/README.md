# Kestrel tasks

A dependency-free job pool, dependency scheduler and wall-time profiler for Rust 2024.
Durations use `std::time::Duration` to preserve sub-millisecond samples.

## Jobs and borrowing

```rust
use kestrel_tasks::{TaskPool, CancellationToken};

let pool = TaskPool::new(2, 32)?;
let token = CancellationToken::new();
let job = pool.spawn_with(token.clone(), |stop| {
    let mut total = 0;
    for i in 0..100 {
        stop.check()?;
        total += i;
    }
    Ok(total)
})?;
let mut positions = [1, 2, 3];
let speed = 2;
pool.parallel_for(&mut positions, |x| *x += speed)?;
let squares = pool.parallel_map(&positions, |x| x * x)?;
assert_eq!(squares, [9, 16, 25]);
assert_eq!(job.join()?, 4950);
# Ok::<(), Box<dyn std::error::Error>>(())
```

* `spawn` waits for queue space. `try_spawn` returns `SubmitError::Full` without waiting for space. Both have `_with` variants for fallible jobs with a shared cancellation token. The queue bound counts waiting jobs. Dropping a job detaches it. Poll `is_finished` before joining on a latency-sensitive thread.
* Cancellation is cooperative. A pending job checks its token before starting. `job.cancel()` also removes that job from the queue if possible. Running code decides when to check the token. Results already produced are preserved. Unwinding panics become `JobError::Panicked`. Abort builds, including typical wasm builds, cannot recover panics.
* A blocking submission from a worker runs inline. A worker joining queued work can execute that job itself. Avoid wait cycles, blocking while holding locks needed by other jobs, and unbounded recursion. `close` rejects new work and drains accepted jobs. Dropping the last owner outside a task joins workers. Inside a task it signals shutdown and lets the workers exit independently.
* Borrowing operations split a slice into contiguous chunks. They use the caller and at most `worker_count() - 1` temporary scoped helpers shared across all simultaneous borrowing calls, **in addition** to the persistent pool. Nested calls run serially. Use coarse batches to amortize thread startup. The fallible variants check cancellation between elements. Started lanes finish before return. A failed lane stops, other lanes continue, and writes are retained.
* On wasm, or with `TaskPool::inline()`, submission executes synchronously on the caller. Keep individual jobs short. The same `Send` bounds apply on all targets.

## Dependencies

```rust
use kestrel_tasks::{JobGraph, TaskPool};
let pool = TaskPool::inline();
let mut graph = JobGraph::new();
let upload = graph.add("upload", |_| Ok(()));
let decode = graph.add("decode", |_| Ok(()));
graph.depends_on(upload, decode)?;
let report = graph.run(&pool)?;
assert!(report.is_success());
# Ok::<(), Box<dyn std::error::Error>>(())
```

`run` and `run_with` consume the graph and wait for completion. The scheduler validates every component before dispatch and releases each node after its own prerequisites succeed. Failed branches block their descendants while independent branches continue. Inspect `report.get(id)` or `report.nodes()` for individual outcomes. Pass data via captures such as `Arc<OnceLock<T>>`. Scheduling order across independent jobs is unspecified.

## Profiling and budgets

```rust
use kestrel_tasks::{FrameBudget, FrameProfiler};
use std::time::Duration;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

let ticks = Arc::new(AtomicUsize::new(0));
let clock = ticks.clone();
let profiler = FrameProfiler::with_clock(120, 256, move || {
    Duration::from_micros(clock.load(Ordering::Relaxed) as u64)
});
profiler.begin_frame()?;
{
    let _span = profiler.span("physics")?;
    ticks.store(2_500, Ordering::Relaxed);
}
let budget = FrameBudget::from_hz(60.0).unwrap();
let timing = profiler.timing(budget)?;
assert!(budget.allows(timing.elapsed, Duration::from_millis(1)));
let frame = profiler.end_frame()?;
assert_eq!(frame.duration, Duration::from_micros(2_500));
assert_eq!(profiler.frame_stats().unwrap().p95, frame.duration);
let trace_json = profiler.chrome_trace();
# Ok::<(), Box<dyn std::error::Error>>(())
```

Native `FrameProfiler::new(max_frames, max_spans_per_frame)` uses `InstantClock`.
For wasm use `with_clock` with a monotonic host clock or simulation time. Clones share a single active frame. Join profiled jobs and drop guards before ending it. `discard_frame` safely invalidates late guards. Span samples include nested work and can overlap. `span_stats` counts each matching occurrence. Trace JSON uses Chrome complete events in microseconds and can be loaded in Perfetto.

Use `benchmark` for warmups and per-iteration distributions with an injected clock. Run `cargo bench -p kestrel-tasks --bench tasks` for the native microbenchmarks. Results include scheduling and synchronization costs and depend on machine load.

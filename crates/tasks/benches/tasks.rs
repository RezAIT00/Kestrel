#[cfg(not(target_family = "wasm"))]
fn main() {
    use kestrel_tasks::{FrameProfiler, InstantClock, JobGraph, TaskPool, benchmark};
    use std::hint::black_box;

    fn measure<T>(label: &str, iterations: usize, work: impl FnMut() -> T) {
        let stats = benchmark(&InstantClock::default(), 10, iterations, work).unwrap();
        println!(
            "{label:24} n={:4}  mean={:>11.3?}  p50={:>11.3?}  p95={:>11.3?}  p99={:>11.3?}",
            stats.count, stats.mean, stats.p50, stats.p95, stats.p99,
        );
    }

    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    let pool = TaskPool::new(workers, 64).unwrap();
    println!("Kestrel tasks ({workers} workers, 64 queue slots)");
    measure("spawn and join", 1000, || {
        pool.spawn(|| black_box(1)).unwrap().join().unwrap()
    });
    measure("64 jobs", 250, || {
        let jobs: Vec<_> = (0..64)
            .map(|i| pool.spawn(move || black_box(i)).unwrap())
            .collect();
        jobs.into_iter().map(|job| job.join().unwrap()).sum::<u32>()
    });

    let points: Vec<_> = (0..65_536).map(|i| i as f32 * 0.01).collect();
    let kernel = |x: &f32| x.sin().mul_add(*x, x.cos());
    measure("serial map 65536", 100, || {
        black_box(&points).iter().map(kernel).collect::<Vec<_>>()
    });
    measure("scoped map 65536", 100, || {
        pool.parallel_map(black_box(&points), kernel).unwrap()
    });

    measure("build and run diamond", 250, || {
        let mut graph = JobGraph::new();
        let a = graph.add("input", |_| Ok(()));
        let b = graph.add("world", |_| Ok(()));
        let c = graph.add("ui", |_| Ok(()));
        let d = graph.add("render", |_| Ok(()));
        for (child, parent) in [(b, a), (c, a), (d, b), (d, c)] {
            graph.depends_on(child, parent).unwrap();
        }
        graph.run(&pool).unwrap()
    });
    let profiler = FrameProfiler::new(120, 64);
    let label: std::sync::Arc<str> = "step".into();
    measure("record 64 spans", 500, || {
        profiler.begin_frame().unwrap();
        for _ in 0..64 {
            drop(profiler.span(label.clone()).unwrap());
        }
        profiler.end_frame().unwrap()
    });
}

#[cfg(target_family = "wasm")]
fn main() {}

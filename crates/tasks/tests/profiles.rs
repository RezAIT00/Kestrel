use kestrel_tasks::{Distribution, FrameBudget, FrameProfiler, ProfileError, benchmark};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn ns(n: u64) -> Duration {
    Duration::from_nanos(n)
}

#[derive(Clone, Default)]
struct Ticks(Arc<AtomicUsize>);

impl Ticks {
    fn set(&self, n: usize) {
        self.0.store(n, Ordering::SeqCst);
    }

    fn profiler(&self, frames: usize, spans: usize) -> FrameProfiler {
        let ticks = self.0.clone();
        FrameProfiler::with_clock(frames, spans, move || {
            ns(ticks.load(Ordering::SeqCst) as u64)
        })
    }
}

#[test]
fn distributions_use_nearest_rank_and_exact_integer_means() {
    assert_eq!(Distribution::from_samples([]), None);
    let d = Distribution::from_samples((1..=100).rev().map(ns)).unwrap();
    assert_eq!(d.count, 100);
    assert_eq!((d.min, d.mean, d.max), (ns(1), ns(50), ns(100)));
    assert_eq!([d.p50, d.p90, d.p95, d.p99], [50, 90, 95, 99].map(ns));
    let d = Distribution::from_samples([ns(123)]).unwrap();
    assert_eq!([d.min, d.mean, d.p95, d.max], [ns(123); 4]);
    let d = Distribution::from_samples([Duration::MAX; 3]).unwrap();
    assert_eq!(d.mean, Duration::MAX);
    let d = Distribution::from_samples([Duration::MAX, Duration::ZERO]).unwrap();
    assert_eq!(d.mean, Duration::MAX / 2);
}

#[test]
fn budget_handles_exact_fits_invalid_periods_and_overflow() {
    for hz in [
        0.0,
        -0.0,
        -60.0,
        f32::NAN,
        f32::INFINITY,
        f32::MAX,
        f32::MIN_POSITIVE,
    ] {
        assert_eq!(FrameBudget::from_hz(hz), None);
    }
    let budget = FrameBudget::from_hz(60.0).unwrap();
    assert_eq!(budget.target, ns(16_666_667));
    assert_eq!(budget.measure(ns(1)).remaining, ns(16_666_666));
    assert_eq!(budget.measure(budget.target).overrun, Duration::ZERO);
    assert_eq!(budget.measure(budget.target + ns(2)).overrun, ns(2));
    assert!(budget.allows(ns(1), budget.target - ns(1)));
    assert!(!budget.allows(ns(1), budget.target));
    assert!(!budget.allows(budget.target + ns(1), Duration::ZERO));
    assert!(!FrameBudget::new(Duration::MAX).allows(Duration::MAX, ns(1)));
}

#[test]
fn benchmark_excludes_warmups_and_result_destruction() {
    struct Output<'a>(&'a Cell<u64>);
    impl Drop for Output<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 100);
        }
    }
    let tick = Cell::new(0);
    let clock = || ns(tick.get());
    let mut calls = 0;
    let mut work = || {
        calls += 1;
        tick.set(tick.get() + calls);
        Output(&tick)
    };
    assert_eq!(benchmark(&clock, 4, 0, &mut work), None);
    let d = benchmark(&clock, 2, 3, &mut work).unwrap();
    assert_eq!(calls, 5);
    assert_eq!((d.count, d.min, d.mean, d.max), (3, ns(3), ns(4), ns(5)));
    assert_eq!(tick.get(), 515);
}

#[test]
fn overlapping_spans_and_frame_state_transitions() {
    let t = Ticks::default();
    let profiler = t.profiler(3, 2);
    let budget = FrameBudget::new(ns(50));
    assert!(matches!(
        profiler.span("outside"),
        Err(ProfileError::NoFrame)
    ));
    assert_eq!(profiler.end_frame(), Err(ProfileError::NoFrame));
    assert_eq!(profiler.timing(budget), Err(ProfileError::NoFrame));
    assert_eq!(profiler.begin_frame(), Ok(0));
    assert_eq!(profiler.begin_frame(), Err(ProfileError::AlreadyRecording));
    t.set(10);
    let a = profiler.span("physics").unwrap();
    t.set(20);
    let b = profiler.span("physics").unwrap();
    let overflow = profiler.span("omitted").unwrap();
    assert_eq!(profiler.end_frame(), Err(ProfileError::OpenSpans(2)));
    t.set(30);
    drop(b);
    assert_eq!(profiler.end_frame(), Err(ProfileError::OpenSpans(1)));
    assert_eq!(profiler.timing(budget).unwrap().remaining, ns(20));
    t.set(40);
    drop(a);
    t.set(70);
    assert_eq!(profiler.timing(budget).unwrap().overrun, ns(20));
    let frame = profiler.end_frame().unwrap();
    drop(overflow);
    assert_eq!(frame.duration, ns(70));
    assert_eq!(frame.dropped_spans, 1);
    assert_eq!(
        (frame.spans[0].offset, frame.spans[0].duration),
        (ns(10), ns(30))
    );
    assert_eq!(
        (frame.spans[1].offset, frame.spans[1].duration),
        (ns(20), ns(10))
    );
    let distribution = profiler.span_stats("physics").unwrap();
    assert_eq!((distribution.count, distribution.mean), (2, ns(20)));
    assert_eq!(profiler.span_stats("omitted"), None);
}

#[test]
fn history_is_bounded_and_discarded_guards_cannot_corrupt_future_frames() {
    let t = Ticks::default();
    let p = t.profiler(2, 1);
    assert!(!p.discard_frame());
    p.begin_frame().unwrap();
    let stale = p.span("stale").unwrap();
    assert!(p.discard_frame());
    assert_eq!(p.begin_frame(), Ok(1));
    let good = p.span("good").unwrap();
    drop(stale);
    assert_eq!(p.end_frame(), Err(ProfileError::OpenSpans(1)));
    t.set(10);
    drop(good);
    let first = p.end_frame().unwrap();
    for n in [12, 16] {
        p.begin_frame().unwrap();
        t.set(n);
        p.end_frame().unwrap();
    }
    assert_eq!(first.spans[0].duration, ns(10));
    assert_eq!(p.frames().iter().map(|f| f.id).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(p.frame_stats().unwrap().mean, ns(3));
    assert_eq!(p.span_stats("good"), None);
    assert!(p.chrome_trace().contains(r#""ts":0.002,"dur":0.004"#));
}

#[test]
fn zero_capacities_and_backwards_ticks_are_safe() {
    let t = Ticks::default();
    let p = t.profiler(0, 0);
    t.set(20);
    p.begin_frame().unwrap();
    drop(p.span("ignored").unwrap());
    t.set(5);
    let frame = p.end_frame().unwrap();
    assert_eq!(frame.duration, Duration::ZERO);
    assert_eq!(frame.dropped_spans, 1);
    assert_eq!(p.frame_stats(), None);
    assert_eq!(p.chrome_trace(), r#"{"traceEvents":[]}"#);

    let p = t.profiler(1, 1);
    p.begin_frame().unwrap();
    t.set(10);
    let span = p.span("skew").unwrap();
    t.set(3);
    drop(span);
    let frame = p.end_frame().unwrap();
    assert_eq!(frame.spans[0].duration, Duration::ZERO);
    assert_eq!(frame.duration, ns(5));
}

#[test]
fn chrome_trace_preserves_sub_microsecond_precision_and_escapes_json() {
    let t = Ticks::default();
    let p = t.profiler(1, 2);
    t.set(750);
    p.begin_frame().unwrap();
    t.set(1125);
    let span = p.span("a\"\\\n\t\u{0}\u{1f}🪶").unwrap();
    t.set(2712);
    drop(span);
    let frame = p.end_frame().unwrap();
    let thread = frame.spans[0].thread;
    let trace = p.chrome_trace();
    let expected = r#"{"traceEvents":[{"name":"Frame","cat":"frame","ph":"X","pid":1,"tid":0,"ts":0.000,"dur":1.962,"args":{"frame":0}},{"name":"a\"\\\u000a\u0009\u0000\u001f🪶","cat":"task","ph":"X","pid":1,"tid":THREAD,"ts":0.375,"dur":1.587,"args":{"frame":0}}]}"#;
    assert_eq!(trace, expected.replace("THREAD", &thread.to_string()));
    println!("{trace}");
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn a_cloned_profiler_records_another_thread_on_a_distinct_lane() {
    let profiler = FrameProfiler::new(1, 2);
    let pool = kestrel_tasks::TaskPool::new(1, 1).unwrap();
    profiler.begin_frame().unwrap();
    let main = profiler.span("main").unwrap();
    let worker = profiler.clone();
    pool.spawn(move || drop(worker.span("job").unwrap()))
        .unwrap()
        .join()
        .unwrap();
    drop(main);
    let frame = profiler.end_frame().unwrap();
    assert_ne!(frame.spans[0].thread, frame.spans[1].thread);
    assert_eq!(&*frame.spans[1].name, "job");
    assert_eq!(profiler.span_stats("job").unwrap().count, 1);
}

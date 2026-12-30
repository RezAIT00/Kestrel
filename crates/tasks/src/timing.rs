use std::hint::black_box;
use std::time::Duration;

/// Monotonic elapsed time from an arbitrary origin. Implementations should
/// never panic. Any closure returning a Duration is a clock.
pub trait Clock {
    fn now(&self) -> Duration;
}

impl<F: Fn() -> Duration> Clock for F {
    fn now(&self) -> Duration {
        self()
    }
}

/// Native wall clock relative to creation.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Debug)]
pub struct InstantClock(std::time::Instant);

#[cfg(not(target_family = "wasm"))]
impl Default for InstantClock {
    fn default() -> Self {
        Self(std::time::Instant::now())
    }
}

#[cfg(not(target_family = "wasm"))]
impl Clock for InstantClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// Nearest-rank percentiles and a mean truncated to whole nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Distribution {
    pub count: usize,
    pub min: Duration,
    pub mean: Duration,
    pub p50: Duration,
    pub p90: Duration,
    pub p95: Duration,
    pub p99: Duration,
    pub max: Duration,
}

impl Distribution {
    /// Returns None for an empty sample set.
    pub fn from_samples(samples: impl IntoIterator<Item = Duration>) -> Option<Self> {
        let mut samples: Vec<_> = samples.into_iter().collect();
        if samples.is_empty() {
            return None;
        }
        samples.sort_unstable();
        let n = samples.len() as u128;
        let rank = |p: u128| samples[(p * n).div_ceil(100) as usize - 1];
        // Split the sum so even a very large collection of Duration::MAX
        // values cannot overflow before the division.
        let mut whole = 0;
        let mut remainder = 0;
        for value in &samples {
            whole += value.as_nanos() / n;
            remainder += value.as_nanos() % n;
        }
        let mean = whole + remainder / n;
        Some(Self {
            count: samples.len(),
            min: samples[0],
            mean: Duration::new((mean / 1_000_000_000) as u64, (mean % 1_000_000_000) as u32),
            p50: rank(50),
            p90: rank(90),
            p95: rank(95),
            p99: rank(99),
            max: samples[samples.len() - 1],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameBudget {
    pub target: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTiming {
    pub elapsed: Duration,
    pub remaining: Duration,
    pub overrun: Duration,
}

impl FrameBudget {
    pub const fn new(target: Duration) -> Self {
        Self { target }
    }

    /// Invalid rates and rates with unrepresentable frame periods return None.
    pub fn from_hz(hz: f32) -> Option<Self> {
        let target = Duration::try_from_secs_f64(1.0 / f64::from(hz)).ok()?;
        (!target.is_zero()).then_some(Self { target })
    }

    pub fn measure(self, elapsed: Duration) -> FrameTiming {
        FrameTiming {
            elapsed,
            remaining: self.target.saturating_sub(elapsed),
            overrun: elapsed.saturating_sub(self.target),
        }
    }

    /// Check whether optional work still fits, including exact fits.
    pub fn allows(self, elapsed: Duration, estimate: Duration) -> bool {
        elapsed
            .checked_add(estimate)
            .is_some_and(|total| total <= self.target)
    }
}

/// Run warmups, then sample one invocation per iteration. Results are passed
/// through black_box. Destruction of each result is outside its sample.
/// A zero sample count performs no work and returns None.
pub fn benchmark<T>(
    clock: &impl Clock,
    warmups: usize,
    iterations: usize,
    mut work: impl FnMut() -> T,
) -> Option<Distribution> {
    if iterations == 0 {
        return None;
    }
    for _ in 0..warmups {
        black_box(work());
    }
    Distribution::from_samples((0..iterations).map(|_| {
        let start = clock.now();
        let result = black_box(work());
        let elapsed = clock.now().saturating_sub(start);
        drop(result);
        elapsed
    }))
}

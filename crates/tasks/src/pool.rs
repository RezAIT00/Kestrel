use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak, mpsc};
use std::thread;

#[derive(Clone, Debug, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Signal every job sharing this token. Cancellation is permanent.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Suitable for use with the question mark operator inside long-running jobs.
    pub fn check(&self) -> JobResult<()> {
        if self.is_cancelled() {
            Err(JobError::Cancelled)
        } else {
            Ok(())
        }
    }
}

pub type JobResult<T> = Result<T, JobError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    Cancelled,
    Panicked(String),
    Failed(String),
    PoolClosed,
    Disconnected,
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("job cancelled"),
            Self::Panicked(message) => write!(f, "job panicked: {message}"),
            Self::Failed(message) => write!(f, "job failed: {message}"),
            Self::PoolClosed => f.write_str("task pool closed"),
            Self::Disconnected => f.write_str("job ended without returning a result"),
        }
    }
}

impl std::error::Error for JobError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    Full,
    Closed,
}

impl fmt::Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full => "task queue full",
            Self::Closed => "task pool closed",
        })
    }
}

impl std::error::Error for SubmitError {}

// Includes scoped lanes. A worker must never wait for space in a pool that
// might need this very thread to drain it.
thread_local! {
    static IN_TASK: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn in_task() -> bool {
    IN_TASK.get()
}

pub(crate) fn guarded<T>(work: impl FnOnce() -> JobResult<T>) -> JobResult<T> {
    let previous = IN_TASK.replace(true);
    let result = match catch_unwind(AssertUnwindSafe(work)) {
        Ok(value) => value,
        Err(payload) => {
            let message = if let Some(s) = payload.downcast_ref::<&str>() {
                s.to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic".to_owned()
            };
            // A custom panic payload may itself panic when dropped.
            if let Err(second) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(second);
            }
            Err(JobError::Panicked(message))
        }
    };
    IN_TASK.set(previous);
    result
}

struct Work {
    run: Box<dyn FnOnce() + Send>,
    finished: Option<Arc<AtomicBool>>,
}

impl Work {
    fn execute(self) {
        // Protect the worker even if disposing a detached job's result panics.
        let _ = guarded(|| {
            (self.run)();
            Ok(())
        });
        if let Some(done) = self.finished {
            done.store(true, Ordering::Release);
        }
    }
}

struct State {
    ready: VecDeque<Work>,
    closed: bool,
}

struct Queue {
    state: Mutex<State>,
    available: Condvar,
    space: Condvar,
    capacity: usize,
}

impl Queue {
    fn submit(&self, work: Work, wait: bool) -> Result<(), SubmitError> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.closed {
                return Err(SubmitError::Closed);
            }
            if self.capacity == 0 || (wait && in_task()) {
                drop(state);
                work.execute();
                return Ok(());
            }
            if state.ready.len() < self.capacity {
                state.ready.push_back(work);
                self.available.notify_one();
                return Ok(());
            }
            if !wait {
                return Err(SubmitError::Full);
            }
            state = self.space.wait(state).unwrap();
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn worker(&self) {
        loop {
            let work = {
                let mut state = self.state.lock().unwrap();
                while state.ready.is_empty() && !state.closed {
                    state = self.available.wait(state).unwrap();
                }
                let Some(work) = state.ready.pop_front() else {
                    return;
                };
                self.space.notify_one();
                work
            };
            work.execute();
        }
    }

    // Take a specific pending job when a worker joins it or a caller cancels
    // it. The same mutex also protects pop_front, so exactly one path wins.
    fn take(&self, id: &Arc<AtomicBool>) -> Option<Work> {
        let mut state = self.state.lock().unwrap();
        let index = state.ready.iter().position(|work| {
            work.finished
                .as_ref()
                .is_some_and(|done| Arc::ptr_eq(done, id))
        })?;
        let work = state.ready.remove(index);
        self.space.notify_one();
        work
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.available.notify_all();
        self.space.notify_all();
    }
}

/// A single result. Dropping the handle detaches the job.
#[must_use = "dropping a job detaches it"]
pub struct Job<T> {
    queue: Weak<Queue>,
    token: CancellationToken,
    finished: Arc<AtomicBool>,
    result: mpsc::Receiver<JobResult<T>>,
}

impl<T> Job<T> {
    /// Request cooperative cancellation and retire this job now if still queued.
    /// Other jobs sharing the token also see the request.
    pub fn cancel(&self) {
        self.token.cancel();
        self.execute_pending();
    }

    pub fn token(&self) -> CancellationToken {
        self.token.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    fn execute_pending(&self) {
        if let Some(work) = self
            .queue
            .upgrade()
            .and_then(|queue| queue.take(&self.finished))
        {
            work.execute();
        }
    }

    /// A worker joining a pending job executes it locally to avoid starvation.
    /// As with thread joins, callers must avoid cyclic waits.
    pub fn join(self) -> JobResult<T> {
        if in_task() && !self.is_finished() {
            self.execute_pending();
        }
        #[cfg(not(target_family = "wasm"))]
        let result = self.result.recv().map_err(|_| JobError::Disconnected)?;
        #[cfg(target_family = "wasm")]
        let result = self.result.try_recv().map_err(|_| JobError::Disconnected)?;
        result
    }
}

// Only pool owners hold Inner. Idle workers retain Queue alone, so the last
// pool handle always initiates shutdown, even if dropped by a running job.
struct Inner {
    queue: Arc<Queue>,
    threads: Vec<thread::JoinHandle<()>>,
    scoped_lanes: AtomicUsize,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.queue.close();
        // Joining here from a worker could join itself or wait on its caller.
        // Detached workers exit once all accepted jobs have drained.
        if !in_task() {
            for thread in self.threads.drain(..) {
                let _ = thread.join();
            }
        }
    }
}

/// Cloneable owner of a fixed worker set and a bounded FIFO queue.
#[derive(Clone)]
pub struct TaskPool {
    inner: Arc<Inner>,
}

impl TaskPool {
    /// Both arguments must be positive. On wasm the pool runs inline.
    pub fn new(workers: usize, queue_capacity: usize) -> io::Result<Self> {
        if workers == 0 || queue_capacity == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "worker count and queue capacity must be positive",
            ));
        }

        #[cfg(target_family = "wasm")]
        return Ok(Self::inline());

        #[cfg(not(target_family = "wasm"))]
        {
            let mut inner = Self::empty(queue_capacity);
            for i in 0..workers {
                let queue = inner.queue.clone();
                // A partial startup error also goes through Inner::drop.
                let worker = thread::Builder::new()
                    .name(format!("kestrel-{i}"))
                    .spawn(move || queue.worker())?;
                inner.threads.push(worker);
            }
            inner.scoped_lanes = AtomicUsize::new(workers - 1);
            Ok(Self {
                inner: Arc::new(inner),
            })
        }
    }

    fn empty(capacity: usize) -> Inner {
        Inner {
            queue: Arc::new(Queue {
                state: Mutex::new(State {
                    ready: VecDeque::new(),
                    closed: false,
                }),
                available: Condvar::new(),
                space: Condvar::new(),
                capacity,
            }),
            threads: Vec::new(),
            scoped_lanes: AtomicUsize::new(0),
        }
    }

    /// Deterministic single-threaded execution, also useful for headless tests.
    pub fn inline() -> Self {
        Self {
            inner: Arc::new(Self::empty(0)),
        }
    }

    /// Effective parallelism, one for the inline backend.
    pub fn worker_count(&self) -> usize {
        self.inner.threads.len().max(1)
    }

    /// Waiting jobs only. The inline backend has no queue.
    pub fn queue_capacity(&self) -> usize {
        self.inner.queue.capacity
    }

    pub fn queued(&self) -> usize {
        self.inner.queue.state.lock().unwrap().ready.len()
    }

    pub fn is_closed(&self) -> bool {
        self.inner.queue.state.lock().unwrap().closed
    }

    /// Reject new submissions across all clones and drain accepted work.
    /// This only signals shutdown. Dropping the final external owner joins workers.
    pub fn close(&self) {
        self.inner.queue.close();
    }

    /// Wait for a free queue slot. Nested calls from jobs run inline.
    pub fn spawn<T, F>(&self, f: F) -> Result<Job<T>, SubmitError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        self.spawn_with(CancellationToken::new(), move |_| Ok(f()))
    }

    /// Return Full immediately if every queue slot is occupied.
    pub fn try_spawn<T, F>(&self, f: F) -> Result<Job<T>, SubmitError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        self.try_spawn_with(CancellationToken::new(), move |_| Ok(f()))
    }

    /// Submit fallible work with a caller-supplied token.
    pub fn spawn_with<T, F>(&self, token: CancellationToken, f: F) -> Result<Job<T>, SubmitError>
    where
        T: Send + 'static,
        F: FnOnce(&CancellationToken) -> JobResult<T> + Send + 'static,
    {
        self.submit(token, f, true)
    }

    pub fn try_spawn_with<T, F>(
        &self,
        token: CancellationToken,
        f: F,
    ) -> Result<Job<T>, SubmitError>
    where
        T: Send + 'static,
        F: FnOnce(&CancellationToken) -> JobResult<T> + Send + 'static,
    {
        self.submit(token, f, false)
    }

    fn submit<T, F>(
        &self,
        token: CancellationToken,
        f: F,
        wait: bool,
    ) -> Result<Job<T>, SubmitError>
    where
        T: Send + 'static,
        F: FnOnce(&CancellationToken) -> JobResult<T> + Send + 'static,
    {
        // One result per handle. The sender never needs to wait for a join.
        let (sender, result) = mpsc::sync_channel(1);
        let finished = Arc::new(AtomicBool::new(false));
        let stop = token.clone();
        let run = Box::new(move || {
            let outcome = guarded(move || {
                stop.check()?;
                f(&stop)
            });
            let _ = sender.send(outcome);
        });
        self.inner.queue.submit(
            Work {
                run,
                finished: Some(finished.clone()),
            },
            wait,
        )?;
        Ok(Job {
            queue: Arc::downgrade(&self.inner.queue),
            finished,
            token,
            result,
        })
    }

    pub(crate) fn schedule(&self, run: impl FnOnce() + Send + 'static) -> Result<(), SubmitError> {
        self.inner.queue.submit(
            Work {
                run: Box::new(run),
                finished: None,
            },
            true,
        )
    }

    pub(crate) fn scoped_lanes(&self) -> &AtomicUsize {
        &self.inner.scoped_lanes
    }
}

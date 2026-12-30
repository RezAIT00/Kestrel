use std::sync::atomic::{AtomicUsize, Ordering};

use crate::pool::{guarded, in_task};
use crate::{CancellationToken, JobError, JobResult, TaskPool};

// Borrowing jobs cannot be stored in the 'static queue. Share a separate,
// fixed allowance of scoped helper threads among concurrent calls.
struct Helpers<'a> {
    slots: &'a AtomicUsize,
    count: usize,
}

impl<'a> Helpers<'a> {
    fn acquire(slots: &'a AtomicUsize, requested: usize) -> Self {
        let count = if in_task() {
            0
        } else {
            let previous = slots
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |free| {
                    Some(free.saturating_sub(requested))
                })
                .unwrap();
            previous.min(requested)
        };
        Self { slots, count }
    }
}

impl Drop for Helpers<'_> {
    fn drop(&mut self) {
        self.slots.fetch_add(self.count, Ordering::Release);
    }
}

impl TaskPool {
    /// Borrow the input and captures. Results retain slice order.
    pub fn parallel_map<T: Sync, U: Send>(
        &self,
        input: &[T],
        f: impl Fn(&T) -> U + Sync,
    ) -> JobResult<Vec<U>> {
        self.try_parallel_map(input, &CancellationToken::new(), |v| Ok(f(v)))
    }

    /// Stop a failing chunk at the first error. All started lanes are joined
    /// before returning, with errors reported in chunk order.
    pub fn try_parallel_map<T: Sync, U: Send>(
        &self,
        input: &[T],
        token: &CancellationToken,
        f: impl Fn(&T) -> JobResult<U> + Sync,
    ) -> JobResult<Vec<U>> {
        let mut chunks = self.chunks(
            input.len(),
            token,
            |n| input.chunks(n),
            |part| {
                part.iter()
                    .map(|v| {
                        token.check()?;
                        f(v)
                    })
                    .collect::<JobResult<Vec<_>>>()
            },
        )?;
        if chunks.len() == 1 {
            return Ok(chunks.pop().unwrap());
        }
        let mut output = Vec::with_capacity(input.len());
        for chunk in chunks {
            output.extend(chunk);
        }
        Ok(output)
    }

    /// Visit disjoint mutable elements. The callback can borrow local data.
    pub fn parallel_for<T: Send>(
        &self,
        input: &mut [T],
        f: impl Fn(&mut T) + Sync,
    ) -> JobResult<()> {
        self.try_parallel_for(input, &CancellationToken::new(), |v| {
            f(v);
            Ok(())
        })
    }

    /// In-place writes made before cancellation or error are retained.
    pub fn try_parallel_for<T: Send>(
        &self,
        input: &mut [T],
        token: &CancellationToken,
        f: impl Fn(&mut T) -> JobResult<()> + Sync,
    ) -> JobResult<()> {
        self.chunks(
            input.len(),
            token,
            |n| input.chunks_mut(n),
            |part| {
                for v in part {
                    token.check()?;
                    f(v)?;
                }
                Ok(())
            },
        )?;
        Ok(())
    }

    fn chunks<I, C, R>(
        &self,
        len: usize,
        token: &CancellationToken,
        split: impl FnOnce(usize) -> I,
        f: impl Fn(C) -> JobResult<R> + Sync,
    ) -> JobResult<Vec<R>>
    where
        I: Iterator<Item = C>,
        C: Send,
        R: Send,
    {
        if self.is_closed() {
            return Err(JobError::PoolClosed);
        }
        token.check()?;
        if len == 0 {
            return Ok(Vec::new());
        }
        let helpers = Helpers::acquire(self.scoped_lanes(), len - 1);
        let width = len.div_ceil(helpers.count + 1);
        let mut parts = split(width);
        let first = parts.next().expect("non-empty slice");
        if helpers.count == 0 {
            return guarded(|| f(first)).map(|result| vec![result]);
        }

        std::thread::scope(|scope| {
            let run = &f;
            let mut threads = Vec::with_capacity(helpers.count);
            for part in parts {
                let handle = std::thread::Builder::new()
                    .name("kestrel-scope".into())
                    .spawn_scoped(scope, move || guarded(|| run(part)))
                    .map_err(|error| JobError::Failed(error.to_string()))?;
                threads.push(handle);
            }
            let mut results = Vec::with_capacity(threads.len() + 1);
            results.push(guarded(|| f(first)));
            for thread in threads {
                results.push(thread.join().unwrap_or(Err(JobError::Disconnected)));
            }
            results.into_iter().collect()
        })
    }
}

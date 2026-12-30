use crate::{LoadContext, LoadRequest, LoadResult, Vfs};
use std::io;
use std::sync::mpsc::{self, Receiver, RecvError, SendError, Sender, TryRecvError};
use std::thread;

/// One native background decoder with FIFO input and output channels.
/// A worker can be shared across stores if results are routed back to the
/// correct store. Limit outstanding jobs at dispatch for bounded memory use.
pub struct AssetWorker<T> {
    requests: Sender<LoadRequest<T>>,
    results: Receiver<LoadResult<T>>,
}

impl<T: Send + 'static> AssetWorker<T> {
    /// Start a worker. Dropping the worker disconnects its channels without
    /// blocking the game thread on an in-progress read.
    pub fn spawn(
        vfs: Vfs,
        mut decoder: impl FnMut(&mut LoadContext<'_>, &[u8]) -> io::Result<T> + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, jobs) = mpsc::channel::<LoadRequest<T>>();
        let (completed, results) = mpsc::channel();
        thread::Builder::new()
            .name("kestrel-assets".into())
            .spawn(move || {
                for job in jobs {
                    if completed.send(job.run(&vfs, &mut decoder)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { requests, results })
    }

    /// On disconnection the caller retains the request inside the error.
    pub fn submit(&self, job: LoadRequest<T>) -> Result<(), SendError<LoadRequest<T>>> {
        self.requests.send(job)
    }

    /// Nonblocking. Pass each available result to [`crate::Assets::finish`].
    pub fn try_recv(&self) -> Result<LoadResult<T>, TryRecvError> {
        self.results.try_recv()
    }

    /// Wait for one result, e.g. at a loading screen or in a test.
    pub fn recv(&self) -> Result<LoadResult<T>, RecvError> {
        self.results.recv()
    }
}

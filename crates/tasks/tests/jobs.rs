use kestrel_tasks::{CancellationToken, JobError, SubmitError, TaskPool};

#[test]
fn invalid_sizes_and_inline_execution() {
    for (workers, capacity) in [(0, 1), (1, 0), (0, 0)] {
        assert_eq!(
            TaskPool::new(workers, capacity).err().unwrap().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }
    let pool = TaskPool::inline();
    assert_eq!(
        (pool.worker_count(), pool.queue_capacity(), pool.queued()),
        (1, 0, 0)
    );
    let job = pool.try_spawn(|| String::from("inline")).unwrap();
    assert!(job.is_finished());
    job.cancel();
    assert_eq!(job.join().unwrap(), "inline");

    let token = CancellationToken::new();
    token.cancel();
    let cancelled = pool.spawn_with(token, |_| Ok(999)).unwrap();
    assert_eq!(cancelled.join(), Err(JobError::Cancelled));
    let fail = pool
        .try_spawn_with(CancellationToken::new(), |_| {
            Err::<(), _>(JobError::Failed("decode".into()))
        })
        .unwrap();
    assert_eq!(fail.join(), Err(JobError::Failed("decode".into())));
    pool.clone().close();
    pool.close();
    assert!(pool.is_closed());
    assert!(matches!(pool.spawn(|| ()), Err(SubmitError::Closed)));
    assert!(matches!(pool.try_spawn(|| ()), Err(SubmitError::Closed)));
}

#[test]
fn borrowed_chunks_preserve_order_and_allow_empty_and_uneven_slices() {
    let pool = TaskPool::new(3, 2).unwrap();
    let strings = ["one", "two", "three"].map(str::to_owned);
    let index = [0, 2, 1, 1, 0, 2, 0];
    let values = pool.parallel_map(&index, |i| strings[*i].as_str()).unwrap();
    assert_eq!(
        values,
        ["one", "three", "two", "two", "one", "three", "one"]
    );
    let mut values = vec![0; 17];
    let offset = 12;
    pool.parallel_for(&mut values, |v| *v += offset).unwrap();
    assert_eq!(values, vec![12; 17]);
    assert!(pool.parallel_map(&[] as &[u32], |_| 0).unwrap().is_empty());
    pool.parallel_for(&mut [] as &mut [u32], |_| unreachable!())
        .unwrap();
    assert_eq!(pool.parallel_map(&[42], |v| v * 2).unwrap(), [84]);
    pool.close();
    assert_eq!(pool.parallel_map(&[0], |x| *x), Err(JobError::PoolClosed));
}

#[test]
fn scoped_cancellation_and_failure() {
    let pool = TaskPool::inline();
    let token = CancellationToken::new();
    let mut data = [0; 3];
    let result = pool.try_parallel_for(&mut data, &token, |v| {
        *v += 1;
        token.cancel();
        Ok(())
    });
    assert_eq!(result, Err(JobError::Cancelled));
    assert_eq!(data, [1, 0, 0]);
    assert_eq!(
        pool.try_parallel_map(&data, &token, |v| Ok(*v)),
        Err(JobError::Cancelled)
    );
    let result = pool.try_parallel_map(&data, &CancellationToken::new(), |v| {
        Err::<(), _>(JobError::Failed(v.to_string()))
    });
    assert_eq!(result, Err(JobError::Failed("1".into())));
}

#[cfg(target_family = "wasm")]
#[test]
fn wasm_pool_defaults_to_synchronous_execution() {
    let pool = TaskPool::new(4, 128).unwrap();
    assert_eq!(pool.queue_capacity(), 0);
    let job = pool.spawn(|| 17).unwrap();
    assert!(job.is_finished());
    assert_eq!(job.join(), Ok(17));
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::*;
    use kestrel_tasks::Job;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier, mpsc};
    use std::thread;

    // The release sender must stay live while the worker is parked.
    fn park(pool: &TaskPool) -> (mpsc::Sender<()>, Job<()>) {
        let (started, wait) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let handle = pool
            .spawn(move || {
                started.send(()).unwrap();
                let _ = resume.recv();
            })
            .unwrap();
        wait.recv().unwrap();
        (release, handle)
    }

    #[test]
    fn queue_full_pending_cancellation_reclaims_slot_and_close_drains() {
        let pool = TaskPool::new(1, 1).unwrap();
        let (release, first) = park(&pool);
        let queued = pool.try_spawn(|| 0).unwrap();
        assert_eq!(pool.queued(), 1);
        assert!(!queued.is_finished());
        assert!(matches!(pool.try_spawn(|| 1), Err(SubmitError::Full)));
        queued.cancel();
        assert!(queued.is_finished());
        assert_eq!(pool.queued(), 0);
        assert_eq!(queued.join(), Err(JobError::Cancelled));
        let accepted = pool.try_spawn(|| 7).unwrap();
        pool.close();
        assert!(matches!(pool.spawn(|| 2), Err(SubmitError::Closed)));
        release.send(()).unwrap();
        first.join().unwrap();
        assert_eq!(accepted.join(), Ok(7));
    }

    #[test]
    fn a_shared_token_stops_running_and_waiting_jobs() {
        let pool = TaskPool::new(1, 1).unwrap();
        let token = CancellationToken::new();
        let (started, wait) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let first = pool
            .spawn_with(token.clone(), move |stop| {
                started.send(()).unwrap();
                resume.recv().unwrap();
                stop.check()
            })
            .unwrap();
        wait.recv().unwrap();
        let pending = pool.try_spawn_with(token.clone(), |_| Ok(1)).unwrap();
        first.cancel();
        assert!(token.is_cancelled() && pending.token().is_cancelled());
        release.send(()).unwrap();
        assert_eq!(first.join(), Err(JobError::Cancelled));
        assert_eq!(pending.join(), Err(JobError::Cancelled));
    }

    #[test]
    fn close_releases_producer_without_requiring_a_vacant_slot() {
        let pool = TaskPool::new(1, 1).unwrap();
        let (release, first) = park(&pool);
        let pending = pool.spawn(|| 4).unwrap();
        let (ready, wait) = mpsc::channel();
        let submitter = pool.clone();
        let producer = thread::spawn(move || {
            ready.send(()).unwrap();
            submitter.spawn(|| 5).err()
        });
        wait.recv().unwrap();
        pool.close();
        assert_eq!(producer.join().unwrap(), Some(SubmitError::Closed));
        drop(release);
        first.join().unwrap();
        assert_eq!(pending.join(), Ok(4));
    }

    #[test]
    fn nested_spawn_and_join_progress_with_one_worker_and_a_full_queue() {
        let pool = TaskPool::new(1, 1).unwrap();
        let nested = pool.clone();
        let parent = pool
            .spawn(move || {
                let queued = nested.try_spawn(|| 40).unwrap();
                assert!(matches!(nested.try_spawn(|| 0), Err(SubmitError::Full)));
                let inline = nested.spawn(|| 2).unwrap();
                assert!(inline.is_finished());
                queued.join().unwrap() + inline.join().unwrap()
            })
            .unwrap();
        assert_eq!(parent.join(), Ok(42));
    }

    #[test]
    fn final_owner_can_drop_inside_a_worker_and_queued_work_still_drains() {
        let pool = TaskPool::new(1, 2).unwrap();
        let (release, first) = park(&pool);
        let owner = pool.clone();
        let dropper = pool.spawn(move || drop(owner)).unwrap();
        let final_job = pool.spawn(|| 23).unwrap();
        drop(pool);
        drop(release);
        first.join().unwrap();
        dropper.join().unwrap();
        assert_eq!(final_job.join(), Ok(23));
    }

    #[test]
    fn final_external_drop_joins_detached_jobs_and_pool_can_be_recreated() {
        for _ in 0..8 {
            let count = Arc::new(AtomicUsize::new(0));
            let pool = TaskPool::new(2, 1).unwrap();
            for _ in 0..32 {
                let count = count.clone();
                drop(
                    pool.spawn(move || count.fetch_add(1, Ordering::SeqCst))
                        .unwrap(),
                );
            }
            drop(pool);
            assert_eq!(count.load(Ordering::SeqCst), 32);
        }
    }

    #[test]
    fn racing_cancel_and_dequeue_never_run_a_job_twice() {
        let pool = TaskPool::new(3, 4).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let mut completed = 0;
        for _ in 0..256 {
            let counter = calls.clone();
            let job = pool
                .spawn(move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                })
                .unwrap();
            job.cancel();
            job.cancel();
            match job.join() {
                Ok(()) => completed += 1,
                Err(JobError::Cancelled) => (),
                other => panic!("unexpected result: {other:?}"),
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), completed);
    }

    #[test]
    fn multiple_producers_do_not_lose_work_under_backpressure() {
        let pool = TaskPool::new(3, 1).unwrap();
        let start = Barrier::new(4);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    let jobs: Vec<_> = (0..100).map(|i| pool.spawn(move || i).unwrap()).collect();
                    assert_eq!(
                        jobs.into_iter()
                            .map(|job| job.join().unwrap())
                            .sum::<usize>(),
                        4950
                    );
                });
            }
        });
    }

    #[test]
    fn scoped_helpers_are_bounded_and_nested_scopes_run_locally() {
        let pool = TaskPool::new(3, 1).unwrap();
        let gate = Barrier::new(3);
        let ids = pool
            .parallel_map(&[0, 1, 2], |_| {
                let id = thread::current().id();
                gate.wait();
                let nested = pool
                    .parallel_map(&[0; 6], |_| thread::current().id())
                    .unwrap();
                assert!(nested.iter().all(|other| *other == id));
                id
            })
            .unwrap();
        assert_eq!(
            ids.into_iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            3
        );
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn failures_in_user_code_and_detached_destructors_do_not_kill_worker() {
        struct BadDrop;
        impl Drop for BadDrop {
            fn drop(&mut self) {
                panic!("detached result");
            }
        }
        let pool = TaskPool::new(1, 1).unwrap();
        let job = pool.spawn(|| panic!("oops")).unwrap();
        assert_eq!(job.join(), Err(JobError::Panicked("oops".into())));
        let job = pool.spawn(|| std::panic::panic_any(3u32)).unwrap();
        assert_eq!(
            job.join(),
            Err(JobError::Panicked("non-string panic".into()))
        );
        let (release, first) = park(&pool);
        drop(pool.spawn(|| BadDrop).unwrap());
        drop(release);
        first.join().unwrap();
        assert_eq!(pool.spawn(|| 5).unwrap().join(), Ok(5));
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn scoped_panics_wait_for_other_chunks_and_return_helper_slots() {
        let pool = TaskPool::new(2, 1).unwrap();
        let visited = AtomicUsize::new(0);
        let result = pool.parallel_map(&[0, 1, 2, 3], |i| {
            if *i == 2 {
                panic!("helper failed");
            }
            visited.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(result, Err(JobError::Panicked("helper failed".into())));
        assert_eq!(visited.load(Ordering::Relaxed), 2);
        let ids = pool
            .parallel_map(&[1, 2], |_| thread::current().id())
            .unwrap();
        assert_ne!(ids[0], ids[1]);
    }
}

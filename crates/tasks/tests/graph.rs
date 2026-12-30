use kestrel_tasks::{CancellationToken, GraphError, JobError, JobGraph, NodeOutcome, TaskPool};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn empty_foreign_and_cyclic_graphs() {
    let pool = TaskPool::inline();
    let empty = JobGraph::new().run(&pool).unwrap();
    assert!(empty.is_success());
    assert!(empty.nodes().is_empty());

    let mut graph = JobGraph::new();
    let foreign = JobGraph::new().add("foreign", |_| Ok(()));
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let independent = graph.add("independent", move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    assert_eq!(
        graph.depends_on(independent, foreign),
        Err(GraphError::UnknownNode(foreign))
    );
    assert_eq!(
        graph.depends_on(foreign, independent),
        Err(GraphError::UnknownNode(foreign))
    );
    let a = graph.add("a", |_| Ok(()));
    let b = graph.add("b", |_| Ok(()));
    graph.depends_on(a, b).unwrap();
    graph.depends_on(b, a).unwrap();
    assert_eq!(graph.validate(), Err(GraphError::Cycle));
    assert_eq!(graph.run(&pool), Err(GraphError::Cycle));
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    let mut graph = JobGraph::new();
    let node = graph.add("self", |_| Ok(()));
    graph.depends_on(node, node).unwrap();
    assert_eq!(graph.run(&pool), Err(GraphError::Cycle));
}

#[test]
fn reverse_declared_diamond_and_duplicate_edges() {
    let pool = TaskPool::new(2, 1).unwrap();
    let mut graph = JobGraph::new();
    let count = Arc::new(AtomicUsize::new(0));
    let finish = count.clone();
    let last = graph.add("join", move |_| {
        assert_eq!(finish.load(Ordering::SeqCst), 3);
        Ok(())
    });
    let first_count = count.clone();
    let first = graph.add("start", move |_| {
        assert_eq!(first_count.fetch_add(1, Ordering::SeqCst), 0);
        Ok(())
    });
    for name in ["left", "right"] {
        let middle_count = count.clone();
        let middle = graph.add(name, move |_| {
            assert!(middle_count.fetch_add(1, Ordering::SeqCst) > 0);
            Ok(())
        });
        graph.depends_on(middle, first).unwrap();
        graph.depends_on(middle, first).unwrap();
        graph.depends_on(last, middle).unwrap();
    }
    graph.validate().unwrap();
    let report = graph.run(&pool).unwrap();
    assert!(report.is_success(), "{report:?}");
    assert_eq!(report.nodes()[0].id, last);
    assert_eq!(report.get(first).unwrap().name, "start");
    let foreign = JobGraph::new().add("other", |_| Ok(()));
    assert!(report.get(foreign).is_none());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn ready_children_are_released_without_waiting_for_a_whole_layer() {
    let pool = TaskPool::new(2, 1).unwrap();
    let mut graph = JobGraph::new();
    let (release, wait) = std::sync::mpsc::channel();
    graph.add("independent", move |_| {
        wait.recv().unwrap();
        Ok(())
    });
    let first = graph.add("start", |_| Ok(()));
    let child = graph.add("release independent job", move |_| {
        release.send(()).unwrap();
        Ok(())
    });
    graph.depends_on(child, first).unwrap();
    assert!(graph.run(&pool).unwrap().is_success());
}

#[test]
fn blocked_actions_release_captures_before_other_branches_finish() {
    let mut graph = JobGraph::new();
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let failed = graph.add("failed", |_| Err(JobError::Cancelled));
    let independent = graph.add("independent", |_| Ok(()));
    let skipped = graph.add("skipped", move |_| {
        sender.send(()).unwrap();
        Ok(())
    });
    let observer = graph.add("observer", move |_| {
        assert_eq!(
            receiver.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        );
        Ok(())
    });
    graph.depends_on(skipped, failed).unwrap();
    graph.depends_on(observer, independent).unwrap();
    let report = graph.run(&TaskPool::inline()).unwrap();
    assert_eq!(
        report.get(skipped).unwrap().outcome,
        NodeOutcome::Blocked(failed)
    );
    assert_eq!(
        report.get(observer).unwrap().outcome,
        NodeOutcome::Succeeded
    );
}

#[test]
fn dependency_failure_is_local_and_deterministic() {
    let pool = TaskPool::new(3, 1).unwrap();
    let mut graph = JobGraph::new();
    let first = graph.add("a", |_| Err(JobError::Failed("a".into())));
    let second = graph.add("b", |_| Err(JobError::Failed("b".into())));
    let child = graph.add("fan-in", |_| Ok(()));
    let grandchild = graph.add("indirect", |_| Ok(()));
    let independent = graph.add("independent", |_| Ok(()));
    graph.depends_on(child, second).unwrap();
    graph.depends_on(child, first).unwrap();
    graph.depends_on(grandchild, child).unwrap();
    let report = graph.run(&pool).unwrap();
    assert!(!report.is_success());
    assert_eq!(
        report.get(first).unwrap().outcome,
        NodeOutcome::Failed(JobError::Failed("a".into()))
    );
    assert_eq!(
        report.get(child).unwrap().outcome,
        NodeOutcome::Blocked(first)
    );
    assert_eq!(
        report.get(grandchild).unwrap().outcome,
        NodeOutcome::Blocked(child)
    );
    assert_eq!(
        report.get(independent).unwrap().outcome,
        NodeOutcome::Succeeded
    );
}

#[cfg(panic = "unwind")]
#[test]
fn panic_is_a_reported_failure_and_worker_stays_available() {
    let pool = TaskPool::new(1, 1).unwrap();
    let mut graph = JobGraph::new();
    let a = graph.add("panic", |_| panic!("load"));
    let b = graph.add("next", |_| Ok(()));
    let report = graph.run(&pool).unwrap();
    assert_eq!(
        report.get(a).unwrap().outcome,
        NodeOutcome::Failed(JobError::Panicked("load".into()))
    );
    assert_eq!(report.get(b).unwrap().outcome, NodeOutcome::Succeeded);
}

#[test]
fn mid_graph_cancellation_and_pool_close_skip_future_work() {
    let pool = TaskPool::new(1, 2).unwrap();
    let token = CancellationToken::new();
    let mut graph = JobGraph::new();
    let a = graph.add("stop", |stop| {
        stop.cancel();
        Ok(())
    });
    let b = graph.add("cancelled", |_| Ok(()));
    graph.depends_on(b, a).unwrap();
    let report = graph.run_with(&pool, &token).unwrap();
    assert!(token.is_cancelled());
    assert_eq!(report.get(a).unwrap().outcome, NodeOutcome::Succeeded);
    assert_eq!(
        report.get(b).unwrap().outcome,
        NodeOutcome::Failed(JobError::Cancelled)
    );

    let mut graph = JobGraph::new();
    let closer = pool.clone();
    let a = graph.add("close", move |_| {
        closer.close();
        Ok(())
    });
    let b = graph.add("closed", |_| Ok(()));
    graph.depends_on(b, a).unwrap();
    let report = graph.run(&pool).unwrap();
    assert_eq!(
        report.get(b).unwrap().outcome,
        NodeOutcome::Failed(JobError::PoolClosed)
    );
}

#[test]
fn long_nested_graph_runs_iteratively_on_one_worker() {
    let pool = TaskPool::new(1, 1).unwrap();
    let nested = pool.clone();
    let job = pool
        .spawn(move || {
            let mut graph = JobGraph::new();
            let mut prev = graph.add("begin", |_| Ok(()));
            for _ in 0..10_000 {
                let next = graph.add("next", |_| Ok(()));
                graph.depends_on(next, prev).unwrap();
                prev = next;
            }
            graph.run(&nested).unwrap().is_success()
        })
        .unwrap();
    assert_eq!(job.join(), Ok(true));
}

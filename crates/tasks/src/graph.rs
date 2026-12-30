use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::pool::{guarded, in_task};
use crate::{CancellationToken, JobError, JobResult, TaskPool};

/// An opaque key scoped to one graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    graph: usize,
    index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphError {
    UnknownNode(NodeId),
    Cycle,
    Disconnected,
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNode(id) => write!(f, "node {id:?} belongs to another graph"),
            Self::Cycle => f.write_str("cyclic job dependencies"),
            Self::Disconnected => f.write_str("graph worker disconnected"),
        }
    }
}

impl std::error::Error for GraphError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeOutcome {
    Succeeded,
    Failed(JobError),
    /// A direct prerequisite failed or was blocked. Ties use insertion order.
    Blocked(NodeId),
}

impl From<JobResult<()>> for NodeOutcome {
    fn from(result: JobResult<()>) -> Self {
        match result {
            Ok(()) => Self::Succeeded,
            Err(e) => Self::Failed(e),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeReport {
    pub id: NodeId,
    pub name: String,
    pub outcome: NodeOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphReport {
    nodes: Vec<NodeReport>,
}

impl GraphReport {
    /// Reports are always in insertion order, regardless of completion order.
    pub fn nodes(&self) -> &[NodeReport] {
        &self.nodes
    }

    pub fn get(&self, id: NodeId) -> Option<&NodeReport> {
        self.nodes.get(id.index).filter(|node| node.id == id)
    }

    pub fn is_success(&self) -> bool {
        self.nodes
            .iter()
            .all(|node| node.outcome == NodeOutcome::Succeeded)
    }
}

type Action = Box<dyn FnOnce(&CancellationToken) -> JobResult<()> + Send>;

struct Node {
    name: String,
    action: Option<Action>,
    dependents: Vec<usize>,
    remaining: usize,
    blocked_by: Option<NodeId>,
    outcome: Option<NodeOutcome>,
}

/// One-shot dependency graph. Share outputs explicitly through job captures.
pub struct JobGraph {
    id: usize,
    nodes: Vec<Node>,
}

impl Default for JobGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl JobGraph {
    pub fn new() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            nodes: Vec::new(),
        }
    }

    fn key(&self, index: usize) -> NodeId {
        NodeId {
            graph: self.id,
            index,
        }
    }

    pub fn add(
        &mut self,
        name: impl Into<String>,
        job: impl FnOnce(&CancellationToken) -> JobResult<()> + Send + 'static,
    ) -> NodeId {
        let id = self.key(self.nodes.len());
        self.nodes.push(Node {
            name: name.into(),
            action: Some(Box::new(job)),
            dependents: Vec::new(),
            remaining: 0,
            blocked_by: None,
            outcome: None,
        });
        id
    }

    /// Require prerequisite to succeed before node starts. Repeated edges
    /// are idempotent. Cycles are checked by validate and run.
    pub fn depends_on(&mut self, node: NodeId, prerequisite: NodeId) -> Result<(), GraphError> {
        for id in [node, prerequisite] {
            if id.graph != self.id || id.index >= self.nodes.len() {
                return Err(GraphError::UnknownNode(id));
            }
        }
        let dependents = &mut self.nodes[prerequisite.index].dependents;
        if !dependents.contains(&node.index) {
            dependents.push(node.index);
            self.nodes[node.index].remaining += 1;
        }
        Ok(())
    }

    fn roots(&self) -> VecDeque<usize> {
        (0..self.nodes.len())
            .filter(|&i| self.nodes[i].remaining == 0)
            .collect()
    }

    /// Kahn's algorithm checks even disconnected components before any job runs.
    pub fn validate(&self) -> Result<(), GraphError> {
        let mut ready = self.roots();
        let mut counts: Vec<_> = self.nodes.iter().map(|node| node.remaining).collect();
        let mut visited = 0;
        while let Some(i) = ready.pop_front() {
            visited += 1;
            for &child in &self.nodes[i].dependents {
                counts[child] -= 1;
                if counts[child] == 0 {
                    ready.push_back(child);
                }
            }
        }
        if visited == self.nodes.len() {
            Ok(())
        } else {
            Err(GraphError::Cycle)
        }
    }

    fn complete(&mut self, i: usize, outcome: NodeOutcome, ready: &mut VecDeque<usize>) {
        // Release a skipped closure promptly. A running branch may be waiting
        // for a resource (such as the final channel sender) that it captured.
        if let Some(skipped) = self.nodes[i].action.take() {
            let _ = guarded(|| {
                drop(skipped);
                Ok(())
            });
        }
        let failed = outcome != NodeOutcome::Succeeded;
        self.nodes[i].outcome = Some(outcome);
        let id = self.key(i);
        for child in std::mem::take(&mut self.nodes[i].dependents) {
            let node = &mut self.nodes[child];
            if failed && node.blocked_by.is_none_or(|other| i < other.index) {
                node.blocked_by = Some(id);
            }
            node.remaining -= 1;
            if node.remaining == 0 {
                ready.push_back(child);
            }
        }
    }

    pub fn run(self, pool: &TaskPool) -> Result<GraphReport, GraphError> {
        self.run_with(pool, &CancellationToken::new())
    }

    /// Drive ready jobs from this thread. Independent branches continue after
    /// job errors. Nested graphs execute sequentially on the calling worker.
    pub fn run_with(
        mut self,
        pool: &TaskPool,
        token: &CancellationToken,
    ) -> Result<GraphReport, GraphError> {
        self.validate()?;
        let mut ready = self.roots();
        let (sender, receiver) = mpsc::channel();
        let mut running = 0;
        let inline = in_task() || pool.queue_capacity() == 0;
        while !ready.is_empty() || running > 0 {
            while running < pool.worker_count() {
                let Some(i) = ready.pop_front() else { break };
                let node = &mut self.nodes[i];
                let outcome = if let Some(cause) = node.blocked_by {
                    NodeOutcome::Blocked(cause)
                } else if token.is_cancelled() {
                    NodeOutcome::Failed(JobError::Cancelled)
                } else if pool.is_closed() {
                    NodeOutcome::Failed(JobError::PoolClosed)
                } else {
                    let action = node.action.take().expect("node scheduled once");
                    if inline {
                        guarded(|| action(token)).into()
                    } else {
                        let tx = sender.clone();
                        let stop = token.clone();
                        let submitted = pool.schedule(move || {
                            let result = guarded(move || {
                                stop.check()?;
                                action(&stop)
                            });
                            let _ = tx.send((i, result));
                        });
                        if submitted.is_ok() {
                            running += 1;
                            continue;
                        }
                        NodeOutcome::Failed(JobError::PoolClosed)
                    }
                };
                self.complete(i, outcome, &mut ready);
            }
            if running > 0 {
                let (i, result) = receiver.recv().map_err(|_| GraphError::Disconnected)?;
                running -= 1;
                self.complete(i, result.into(), &mut ready);
            }
        }
        let nodes = self
            .nodes
            .into_iter()
            .enumerate()
            .map(|(index, node)| NodeReport {
                id: NodeId {
                    graph: self.id,
                    index,
                },
                name: node.name,
                outcome: node.outcome.expect("validated graph drained"),
            })
            .collect();
        Ok(GraphReport { nodes })
    }
}

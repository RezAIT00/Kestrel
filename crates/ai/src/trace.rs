//! Bounded, structured inspection. No formatting or user content on the hot path.

use crate::{behavior::Status, goap::SearchStatus, llm::AdapterError, perception::Sense};
use std::collections::VecDeque;

/// IDs are local to the corresponding tree, choice list, planner or adapter.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Decision {
    Node {
        node: usize,
        status: Status,
    },
    Interrupted {
        node: usize,
    },
    Yielded {
        node: usize,
    },
    Score {
        candidate: usize,
        score: f64,
    },
    Selected {
        candidate: Option<usize>,
    },
    Expanded {
        state: u64,
        cost: u64,
    },
    Relaxed {
        action: usize,
        state: u64,
        cost: u64,
    },
    Search {
        status: SearchStatus,
    },
    Observed {
        entity: u64,
        sense: Sense,
    },
    Ignored {
        entity: u64,
    },
    Evicted {
        entity: u64,
    },
    Expired {
        entity: u64,
    },
    Requested {
        id: u64,
        bytes: usize,
    },
    Accepted {
        id: u64,
        choice: usize,
    },
    Rejected {
        id: Option<u64>,
        reason: AdapterError,
    },
}

/// Rolling log in chronological order. The default (capacity zero) disables recording.
#[derive(Default, Debug, Clone)]
pub struct Trace {
    events: VecDeque<Decision>,
    capacity: usize,
    dropped: u64,
}

impl Trace {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Decision> + DoubleEndedIterator {
        self.events.iter()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.dropped = 0;
    }

    pub(crate) fn record(&mut self, event: Decision) {
        if self.capacity == 0 {
            return;
        }
        if self.events.len() == self.capacity {
            self.events.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.events.push_back(event);
    }
}

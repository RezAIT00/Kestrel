//! Incremental, minimum-cost goal-oriented action planning over 64 Boolean facts.
//! Dijkstra search, with deterministic first-discovered ties and no stale heap
//! entries. Action IDs are indexes into the supplied immutable domain.

use crate::{Decision, Trace};
use std::collections::{BTreeSet, HashMap};

/// Bits outside the mask are ignored in tests and preserved by effects.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub mask: u64,
    pub values: u64,
}

impl Pattern {
    pub const fn new(mask: u64, values: u64) -> Self {
        Self { mask, values }
    }

    pub const fn matches(self, state: u64) -> bool {
        (state ^ self.values) & self.mask == 0
    }

    pub const fn apply(self, state: u64) -> u64 {
        (state & !self.mask) | (self.mask & self.values)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    pub preconditions: Pattern,
    pub effects: Pattern,
    pub cost: u32,
}

impl Action {
    pub fn transition(&self, state: u64) -> Option<u64> {
        self.preconditions
            .matches(state)
            .then(|| self.effects.apply(state))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub actions: Vec<usize>,
    pub cost: u64,
    pub final_state: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchStatus {
    Searching,
    Found,
    Unreachable,
    /// The next new state would exceed the configured memory limit.
    /// This is inconclusive, even if a tentative path to the goal exists.
    StateLimit,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub discovered: usize,
    pub expanded: usize,
    pub tested: u64,
}

struct Record {
    cost: u64,
    order: usize,
    parent: Option<(u64, usize)>,
}

pub struct Search<'a> {
    actions: &'a [Action],
    goal: Pattern,
    limit: u32,
    frontier: BTreeSet<(u64, usize, u64)>,
    records: HashMap<u64, Record>,
    // Expanded state, cost, and index of the next action to test.
    cursor: Option<(u64, u64, usize)>,
    solution: Option<u64>,
    status: SearchStatus,
    stats: Stats,
}

impl<'a> Search<'a> {
    /// The limit includes the initial state. No storage is reserved up front.
    pub fn new(start: u64, goal: Pattern, actions: &'a [Action], max_states: u32) -> Self {
        let mut search = Self {
            actions,
            goal,
            limit: max_states,
            frontier: BTreeSet::new(),
            records: HashMap::new(),
            cursor: None,
            solution: None,
            status: SearchStatus::Searching,
            stats: Stats::default(),
        };
        if max_states == 0 {
            search.status = SearchStatus::StateLimit;
        } else {
            search.frontier.insert((0, 0, start));
            search.records.insert(
                start,
                Record {
                    cost: 0,
                    order: 0,
                    parent: None,
                },
            );
            search.stats.discovered = 1;
        }
        search
    }

    pub fn status(&self) -> SearchStatus {
        self.status
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// One step pops one state or tests one action, so even a large domain
    /// can be spread across ticks. Terminal calls are idempotent.
    pub fn advance(&mut self, budget: usize, trace: &mut Trace) -> SearchStatus {
        for _ in 0..budget {
            if self.status != SearchStatus::Searching {
                break;
            }
            if let Some((state, cost, index)) = self.cursor {
                self.cursor = (index + 1 < self.actions.len()).then_some((state, cost, index + 1));
                self.stats.tested = self.stats.tested.saturating_add(1);
                let action = &self.actions[index];
                if let Some(next) = action.transition(state) {
                    // A simple path plus this edge has at most u32::MAX edges,
                    // each with u32 cost, so the sum fits even on 32-bit targets.
                    self.relax(state, index, next, cost + u64::from(action.cost), trace);
                }
            } else if let Some((cost, _, state)) = self.frontier.pop_first() {
                self.stats.expanded += 1;
                trace.record(Decision::Expanded { state, cost });
                if self.goal.matches(state) {
                    self.solution = Some(state);
                    self.status = SearchStatus::Found;
                } else if !self.actions.is_empty() {
                    self.cursor = Some((state, cost, 0));
                }
            }
            if self.cursor.is_none()
                && self.frontier.is_empty()
                && self.status == SearchStatus::Searching
            {
                self.status = SearchStatus::Unreachable;
            }
        }
        trace.record(Decision::Search {
            status: self.status,
        });
        self.status
    }

    fn relax(&mut self, state: u64, action: usize, next: u64, cost: u64, trace: &mut Trace) {
        let order = if let Some(record) = self.records.get(&next) {
            if record.cost <= cost {
                return;
            }
            self.frontier.remove(&(record.cost, record.order, next));
            record.order
        } else {
            if self.records.len() >= self.limit as usize {
                self.status = SearchStatus::StateLimit;
                return;
            }
            self.records.len()
        };
        self.records.insert(
            next,
            Record {
                cost,
                order,
                parent: Some((state, action)),
            },
        );
        self.stats.discovered = self.records.len();
        self.frontier.insert((cost, order, next));
        trace.record(Decision::Relaxed {
            action,
            state: next,
            cost,
        });
    }

    /// Reconstructs the solution in execution order, only after it is optimal.
    pub fn plan(&self) -> Option<Plan> {
        let final_state = self.solution?;
        let cost = self.records[&final_state].cost;
        let mut state = final_state;
        let mut actions = Vec::new();
        while let Some((parent, action)) = self.records[&state].parent {
            actions.push(action);
            state = parent;
        }
        actions.reverse();
        Some(Plan {
            actions,
            cost,
            final_state,
        })
    }
}

//! Memory sequences and selectors with an explicit, resumable execution stack.
//! Every node visit and each parent continuation consumes one step. A running
//! leaf ends a tick. Parents resume without retesting completed siblings.

use crate::{Decision, Trace};
use std::{collections::VecDeque, fmt, ops::Range, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Success,
    Failure,
}

/// Start is instantaneous. Resume carries elapsed simulation seconds since the
/// previous poll. The host can keep action-specific state on the agent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Start,
    Resume { dt: f32 },
}

pub trait Agent<A, C = A> {
    fn test(&self, condition: &C) -> bool;
    fn act(&mut self, action: &A, phase: Phase) -> Status;
    /// Release any resources held by an interrupted running action.
    fn cancel(&mut self, _action: &A) {}
}

/// Owned authoring tree. Compilation consumes it and assigns breadth-first IDs.
#[derive(Debug)]
pub enum Node<A, C = A> {
    Action(A),
    Condition(C),
    /// Seconds. A positive wait first returns Running, then counts down on resume.
    Wait(f32),
    /// Stops on first failure. Empty sequences succeed.
    Sequence(Vec<Self>),
    /// Stops on first success. Empty selectors fail.
    Selector(Vec<Self>),
    Invert(Box<Self>),
    /// Repeat until failure or the requested number of successes. Zero succeeds.
    Repeat {
        count: u32,
        child: Box<Self>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeError {
    InvalidWait { node: usize },
    InvalidDelta,
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWait { node } => write!(f, "invalid wait duration at node {node}"),
            Self::InvalidDelta => f.write_str("expected finite, nonnegative tick duration"),
        }
    }
}
impl std::error::Error for TreeError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tick {
    pub status: Status,
    pub steps: usize,
    /// Running due to a scheduler yield, as opposed to a pending action or wait.
    pub budget_exhausted: bool,
}

enum Op<A, C> {
    Action(A),
    Condition(C),
    Wait(f32),
    Sequence(Range<usize>),
    Selector(Range<usize>),
    Invert(usize),
    Repeat(u32, usize),
}

#[derive(Clone, Copy)]
enum State {
    Enter,
    Acting,
    Waiting(f64),
    Returning(Status),
}

struct Frame {
    parent: usize,
    index: usize,
}

/// One execution cursor. Use [Self::fresh] for independent agents sharing code.
pub struct BehaviorTree<A, C = A> {
    code: Arc<[Op<A, C>]>,
    stack: Vec<Frame>,
    node: usize,
    state: State,
}

impl<A, C> BehaviorTree<A, C> {
    pub fn new(root: Node<A, C>) -> Result<Self, TreeError> {
        let mut code = Vec::new();
        let mut queue = VecDeque::from([root]);
        let mut error = None;
        while let Some(node) = queue.pop_front() {
            let first = code.len() + 1 + queue.len();
            let op = match node {
                Node::Action(a) => Op::Action(a),
                Node::Condition(c) => Op::Condition(c),
                Node::Wait(seconds) => {
                    if !seconds.is_finite() || seconds < 0.0 {
                        // Drain even invalid deep input iteratively.
                        error.get_or_insert(TreeError::InvalidWait { node: code.len() });
                    }
                    Op::Wait(seconds)
                }
                Node::Sequence(children) => {
                    let range = first..first + children.len();
                    queue.extend(children);
                    Op::Sequence(range)
                }
                Node::Selector(children) => {
                    let range = first..first + children.len();
                    queue.extend(children);
                    Op::Selector(range)
                }
                Node::Invert(child) => {
                    queue.push_back(*child);
                    Op::Invert(first)
                }
                Node::Repeat { count, child } => {
                    queue.push_back(*child);
                    Op::Repeat(count, first)
                }
            };
            code.push(op);
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(Self::from_code(code.into()))
    }

    fn from_code(code: Arc<[Op<A, C>]>) -> Self {
        Self {
            code,
            stack: Vec::new(),
            node: 0,
            state: State::Enter,
        }
    }

    pub fn fresh(&self) -> Self {
        Self::from_code(self.code.clone())
    }

    /// Next instruction, or None before the first step and after a terminal result.
    pub fn active_node(&self) -> Option<usize> {
        (self.node != 0 || !matches!(self.state, State::Enter)).then_some(self.node)
    }

    pub fn action(&self, node: usize) -> Option<&A> {
        match self.code.get(node) {
            Some(Op::Action(a)) => Some(a),
            _ => None,
        }
    }

    /// Discards the entire continuation. Cancels only an actually running action,
    /// once. Call before dropping an active tree if the agent needs cleanup.
    pub fn interrupt(&mut self, agent: &mut impl Agent<A, C>, trace: &mut Trace) -> bool {
        let Some(node) = self.active_node() else {
            return false;
        };
        if let (State::Acting, Op::Action(a)) = (self.state, &self.code[node]) {
            agent.cancel(a);
        }
        trace.record(Decision::Interrupted { node });
        self.stack.clear();
        self.node = 0;
        self.state = State::Enter;
        true
    }

    /// Runs at most `budget` instructions. A terminal result resets the cursor.
    /// A zero budget does no work and consumes no time. Pass zero dt when
    /// splitting a simulation tick across multiple budget slices.
    pub fn tick(
        &mut self,
        agent: &mut impl Agent<A, C>,
        dt: f32,
        budget: usize,
        trace: &mut Trace,
    ) -> Result<Tick, TreeError> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(TreeError::InvalidDelta);
        }
        for steps in 1..=budget {
            let Some(status) = self.step(agent, dt) else {
                continue;
            };
            trace.record(Decision::Node {
                node: self.node,
                status,
            });
            if status == Status::Running {
                return Ok(Tick {
                    status,
                    steps,
                    budget_exhausted: false,
                });
            }
            let Some(frame) = self.stack.last() else {
                self.state = State::Enter;
                self.node = 0;
                return Ok(Tick {
                    status,
                    steps,
                    budget_exhausted: false,
                });
            };
            self.node = frame.parent;
            self.state = State::Returning(status);
        }
        trace.record(Decision::Yielded { node: self.node });
        Ok(Tick {
            status: Status::Running,
            steps: budget,
            budget_exhausted: true,
        })
    }

    fn descend(&mut self, child: usize) {
        self.stack.push(Frame {
            parent: self.node,
            index: 0,
        });
        self.node = child;
        self.state = State::Enter;
    }

    fn step(&mut self, agent: &mut impl Agent<A, C>, dt: f32) -> Option<Status> {
        use Status::{Failure, Running, Success};
        if let State::Returning(status) = self.state {
            let frame = self.stack.last_mut().expect("return has a parent frame");
            frame.index += 1;
            let next = match &self.code[self.node] {
                Op::Sequence(children) if status == Success => children.clone().nth(frame.index),
                Op::Selector(children) if status == Failure => children.clone().nth(frame.index),
                Op::Repeat(count, child) if status == Success && frame.index < *count as usize => {
                    Some(*child)
                }
                _ => None,
            };
            if let Some(child) = next {
                self.node = child;
                self.state = State::Enter;
                return None;
            }
            self.stack.pop();
            return Some(if matches!(self.code[self.node], Op::Invert(_)) {
                if status == Success { Failure } else { Success }
            } else {
                status
            });
        }
        match &self.code[self.node] {
            Op::Action(a) => {
                let phase = if matches!(self.state, State::Acting) {
                    Phase::Resume { dt }
                } else {
                    Phase::Start
                };
                let result = agent.act(a, phase);
                if result == Running {
                    self.state = State::Acting;
                }
                Some(result)
            }
            Op::Condition(c) => Some(if agent.test(c) { Success } else { Failure }),
            Op::Wait(seconds) => {
                let left = match self.state {
                    State::Waiting(left) => left - f64::from(dt),
                    _ => f64::from(*seconds),
                };
                if left <= 0.0 {
                    Some(Success)
                } else {
                    self.state = State::Waiting(left);
                    Some(Running)
                }
            }
            Op::Sequence(r) if r.is_empty() => Some(Success),
            Op::Selector(r) if r.is_empty() => Some(Failure),
            Op::Repeat(0, _) => Some(Success),
            Op::Sequence(r) | Op::Selector(r) => {
                self.descend(r.start);
                None
            }
            Op::Invert(child) | Op::Repeat(_, child) => {
                self.descend(*child);
                None
            }
        }
    }
}

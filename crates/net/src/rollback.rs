use std::{collections::VecDeque, fmt};

use crate::Tick;

/// A correction cannot be applied to the retained timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredictionError {
    /// The prior state or input was retired. A full resync may be needed.
    TooOld,
    /// The simulation has not reached this tick yet.
    Future,
    /// Advancing beyond the largest tick would wrap.
    TickOverflow,
}

impl fmt::Display for PredictionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooOld => f.write_str("tick is outside rollback history"),
            Self::Future => f.write_str("tick has not been simulated yet"),
            Self::TickOverflow => f.write_str("simulation tick overflow"),
        }
    }
}

impl std::error::Error for PredictionError {}

#[derive(Debug, Clone)]
struct Step<S, L, R> {
    local: L,
    remote: R,
    confirmed: bool,
    state: S,
}

/// Fixed-tick prediction with a bounded history of post-step states.
///
/// Missing remote inputs repeat the last known input. Local and remote types
/// can differ, e.g. use `()` for remote in a client-only prediction system.
/// Pass the same deterministic simulation function to all calls. It can run
/// multiple times for a tick, so keep external side effects outside it.
#[derive(Debug, Clone)]
pub struct Rollback<S, L, R = L> {
    base_tick: Tick,
    base_state: S,
    base_remote: R,
    steps: VecDeque<Step<S, L, R>>,
    capacity: usize,
}

impl<S: Clone, L, R: Clone + PartialEq> Rollback<S, L, R> {
    /// Start from a state **after** `tick`, with the remote input used at that
    /// tick. Store at least one step plus the state preceding the history.
    pub fn new(tick: Tick, state: S, remote: R, history: usize) -> Self {
        Self {
            base_tick: tick,
            base_state: state,
            base_remote: remote,
            steps: VecDeque::new(),
            capacity: history.max(1),
        }
    }

    /// Most recently simulated tick.
    pub fn tick(&self) -> Tick {
        self.base_tick + self.steps.len() as Tick
    }

    /// Earliest retained post-step state. Input corrections must be newer.
    pub fn oldest_tick(&self) -> Tick {
        self.base_tick
    }

    /// Latest predicted state.
    pub fn state(&self) -> &S {
        self.steps
            .back()
            .map_or(&self.base_state, |step| &step.state)
    }

    /// State after a particular tick, when retained.
    pub fn state_at(&self, tick: Tick) -> Option<&S> {
        if tick == self.base_tick {
            return Some(&self.base_state);
        }
        Some(&self.steps[self.index(tick).ok()?].state)
    }

    /// Local and remote inputs used at a retained step, plus whether the
    /// remote input is confirmed.
    pub fn inputs_at(&self, tick: Tick) -> Option<(&L, &R, bool)> {
        let step = &self.steps[self.index(tick).ok()?];
        Some((&step.local, &step.remote, step.confirmed))
    }

    fn index(&self, tick: Tick) -> Result<usize, PredictionError> {
        if tick <= self.base_tick {
            return Err(PredictionError::TooOld);
        }
        if tick > self.tick() {
            return Err(PredictionError::Future);
        }
        Ok((tick - self.base_tick - 1) as usize)
    }

    /// Simulate one tick, using the supplied remote input if available.
    /// Returns the new tick number.
    pub fn advance(
        &mut self,
        local: L,
        remote: Option<R>,
        mut simulate: impl FnMut(&mut S, Tick, &L, &R),
    ) -> Result<Tick, PredictionError> {
        let tick = self
            .tick()
            .checked_add(1)
            .ok_or(PredictionError::TickOverflow)?;
        let confirmed = remote.is_some();
        let remote = remote.unwrap_or_else(|| {
            self.steps
                .back()
                .map_or(&self.base_remote, |step| &step.remote)
                .clone()
        });
        let mut state = self.state().clone();
        simulate(&mut state, tick, &local, &remote);
        if self.steps.len() == self.capacity {
            let oldest = self.steps.pop_front().unwrap();
            self.base_tick += 1;
            self.base_state = oldest.state;
            self.base_remote = oldest.remote;
        }
        self.steps.push_back(Step {
            local,
            remote,
            confirmed,
            state,
        });
        Ok(tick)
    }

    /// Correct a past remote input. Replay through the present if it differed,
    /// recomputing each prediction while respecting later confirmed inputs.
    /// A matching confirmation still establishes an input boundary.
    /// Returns the number of steps re-simulated.
    pub fn confirm_remote(
        &mut self,
        tick: Tick,
        remote: R,
        simulate: impl FnMut(&mut S, Tick, &L, &R),
    ) -> Result<usize, PredictionError> {
        let index = self.index(tick)?;
        let step = &mut self.steps[index];
        step.confirmed = true;
        if step.remote == remote {
            return Ok(0);
        }
        step.remote = remote;
        Ok(self.replay(index, simulate))
    }

    /// Install an authoritative post-tick state and the remote input used at
    /// that tick. Retire history through the corrected tick and replay later
    /// inputs. Returns the number of steps re-simulated.
    pub fn reconcile(
        &mut self,
        tick: Tick,
        state: S,
        remote: R,
        simulate: impl FnMut(&mut S, Tick, &L, &R),
    ) -> Result<usize, PredictionError> {
        if tick != self.base_tick {
            let index = self.index(tick)?;
            self.steps.drain(..=index);
        }
        self.base_tick = tick;
        self.base_state = state;
        self.base_remote = remote;
        Ok(self.replay(0, simulate))
    }

    fn replay(&mut self, index: usize, mut simulate: impl FnMut(&mut S, Tick, &L, &R)) -> usize {
        let (mut state, mut remote) = if index == 0 {
            (self.base_state.clone(), self.base_remote.clone())
        } else {
            let previous = &self.steps[index - 1];
            (previous.state.clone(), previous.remote.clone())
        };
        for (i, step) in self.steps.iter_mut().enumerate().skip(index) {
            if step.confirmed {
                remote.clone_from(&step.remote);
            } else {
                step.remote.clone_from(&remote);
            }
            simulate(
                &mut state,
                self.base_tick + i as Tick + 1,
                &step.local,
                &step.remote,
            );
            step.state.clone_from(&state);
        }
        self.steps.len() - index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(state: &mut i32, _: Tick, local: &i32, remote: &i32) {
        *state += local + remote;
    }

    #[test]
    fn late_inputs_replay_until_present_preserving_confirmations() {
        let mut history = Rollback::new(10, 0, 0, 5);
        for _ in 0..5 {
            history.advance(1, None, step).unwrap();
        }
        assert_eq!(history.confirm_remote(14, 0, step), Ok(0));
        assert_eq!(history.confirm_remote(12, 3, step), Ok(4));
        assert_eq!(history.state_at(13), Some(&9));
        assert_eq!(history.inputs_at(13), Some((&1, &3, false)));
        assert_eq!(history.inputs_at(14), Some((&1, &0, true)));
        assert_eq!(*history.state(), 11);
        assert_eq!(history.reconcile(12, 20, 1, step), Ok(3));
        assert_eq!(history.oldest_tick(), 12);
        assert_eq!(*history.state(), 24);
        assert_eq!(history.reconcile(12, 21, 1, step), Ok(3));
        assert_eq!(*history.state(), 25);
    }

    #[test]
    fn history_bounds_and_overflow_are_checked_before_mutation() {
        let mut history = Rollback::new(0, 0, 1, 2);
        history.advance(1, Some(3), step).unwrap();
        history.advance(1, None, step).unwrap();
        history.advance(1, None, step).unwrap();
        assert_eq!(history.state_at(0), None);
        assert_eq!(history.state_at(1), Some(&4));
        assert_eq!(
            history.confirm_remote(1, 2, step),
            Err(PredictionError::TooOld)
        );
        assert_eq!(
            history.reconcile(4, 1, 1, step),
            Err(PredictionError::Future)
        );
        assert_eq!(
            history.reconcile(0, 1, 1, step),
            Err(PredictionError::TooOld)
        );
        assert_eq!(*history.state(), 12);
        assert_eq!(history.reconcile(3, -2, 0, step), Ok(0));
        assert_eq!(*history.state(), -2);
        let mut end = Rollback::new(Tick::MAX, 0, 1, 1);
        assert_eq!(
            end.advance(1, None, step),
            Err(PredictionError::TickOverflow)
        );
    }
}

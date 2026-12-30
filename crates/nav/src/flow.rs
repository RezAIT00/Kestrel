use std::{cmp::Reverse, collections::BinaryHeap, sync::Arc};

use crate::{Cell, Grid, NavError, Vec2, grid::NONE};

/// A multi-source reverse Dijkstra snapshot. Sampling a snapshot is O(1).
/// Use [Self::refresh] after grid edits before following it.
#[derive(Clone, Debug)]
pub struct FlowField {
    goals: Vec<Cell>,
    size: Cell,
    cost: Vec<u64>,
    next: Vec<u32>,
    token: Arc<()>,
}

impl FlowField {
    pub fn build(grid: &Grid, goal: Cell) -> Result<Self, NavError> {
        Self::from_goals(grid, &[goal])
    }

    /// Duplicates are allowed. Equal-cost ties are resolved by row-major
    /// frontier order, independently of the order in which goals were given.
    pub fn from_goals(grid: &Grid, goals: &[Cell]) -> Result<Self, NavError> {
        if goals.is_empty() {
            return Err(NavError::NoGoals);
        }
        for &goal in goals {
            grid.validate(goal)?;
        }
        let mut cost = vec![u64::MAX; grid.len()];
        let mut next = vec![NONE; grid.len()];
        let mut queue = BinaryHeap::new();
        for &goal in goals {
            let i = grid.index(goal);
            if cost[i as usize] != 0 {
                cost[i as usize] = 0;
                queue.push(Reverse((0, i)));
            }
        }
        while let Some(Reverse((total, i))) = queue.pop() {
            if total != cost[i as usize] {
                continue;
            }
            // A forward step j -> i pays i's weight, not j's.
            let weight = grid.cost(i);
            grid.neighbors(i, |j, step| {
                let candidate = total + step * weight;
                if candidate < cost[j as usize] {
                    cost[j as usize] = candidate;
                    next[j as usize] = i;
                    queue.push(Reverse((candidate, j)));
                }
            });
        }
        Ok(Self {
            goals: goals.to_vec(),
            size: grid.size(),
            cost,
            next,
            token: grid.token.clone(),
        })
    }

    pub fn goals(&self) -> &[Cell] {
        &self.goals
    }

    pub fn is_current(&self, grid: &Grid) -> bool {
        Arc::ptr_eq(&self.token, &grid.token)
    }

    /// Rebuild only when stale. A blocked or missing goal leaves the previous
    /// snapshot intact and returns an error.
    pub fn refresh(&mut self, grid: &Grid) -> Result<bool, NavError> {
        if self.is_current(grid) {
            return Ok(false);
        }
        *self = Self::from_goals(grid, &self.goals)?;
        Ok(true)
    }

    fn index(&self, c: Cell) -> Option<usize> {
        (c.x < self.size.x && c.y < self.size.y).then(|| (c.y * self.size.x + c.x) as usize)
    }

    /// Zero at goals, None outside the grid or in an unreachable cell.
    pub fn cost(&self, c: Cell) -> Option<u64> {
        let cost = self.cost[self.index(c)?];
        (cost != u64::MAX).then_some(cost)
    }

    /// None at goals and anywhere with no route.
    pub fn next_cell(&self, c: Cell) -> Option<Cell> {
        let i = self.next[self.index(c)?];
        (i != NONE).then(|| Cell::new(i % self.size.x, i / self.size.x))
    }

    /// Unit direction to the next cell, zero at goals, None if unreachable.
    pub fn direction(&self, c: Cell) -> Option<Vec2> {
        self.cost(c)?;
        Some(self.next_cell(c).map_or(Vec2::ZERO, |n| {
            Vec2::new(
                (n.x as i64 - c.x as i64) as f32,
                (n.y as i64 - c.y as i64) as f32,
            )
            .normalize()
        }))
    }
}

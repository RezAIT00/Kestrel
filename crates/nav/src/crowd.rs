use std::collections::HashMap;

use glam::DVec2;

use crate::{FlowField, Grid, NavError, Vec2};

/// One disc in metres. Agents remain caller-owned and may be reordered,
/// inserted, or removed between steps. Keep order stable for replay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    pub position: Vec2,
    /// Output velocity of the most recent substep, in metres per second.
    pub velocity: Vec2,
    pub radius: f32,
    /// Zero makes the agent stationary but still visible to neighbours.
    pub max_speed: f32,
    /// None stops seeking. Separation remains active.
    pub target: Option<Vec2>,
}

impl Agent {
    pub fn new(position: Vec2, radius: f32, max_speed: f32) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            radius,
            max_speed,
            target: None,
        }
    }
}

const HORIZON: f64 = 0.35;
const MAX_STEPS: usize = 256;
const EMPTY: usize = usize::MAX;

/// Batched local steering with reusable spatial bins. All agents steer from
/// the same snapshot. Pair effects are accumulated before anyone moves.
#[derive(Default, Debug)]
pub struct Crowd {
    bins: HashMap<(i32, i32), usize>,
    previous: Vec<usize>,
    desired: Vec<DVec2>,
    correction: Vec<DVec2>,
}

impl Crowd {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seek individual targets in an open plane. Timesteps are
    /// subdivided as necessary to limit motion to half the smallest radius.
    pub fn step(&mut self, agents: &mut [Agent], dt: f32) -> Result<(), NavError> {
        self.advance(agents, dt, None, None)
    }

    /// Seek individual targets with grid obstacle clipping. This method
    /// does not plan a route. Supply waypoints or use [Self::step_flow].
    pub fn step_on_grid(
        &mut self,
        grid: &Grid,
        agents: &mut [Agent],
        dt: f32,
    ) -> Result<(), NavError> {
        self.advance(agents, dt, Some(grid), None)
    }

    /// Seek the cheapest field goal, without changing individual targets.
    /// Unreachable agents stop seeking but continue to separate.
    pub fn step_flow(
        &mut self,
        grid: &Grid,
        field: &FlowField,
        agents: &mut [Agent],
        dt: f32,
    ) -> Result<(), NavError> {
        if !field.is_current(grid) {
            return Err(NavError::StaleGrid);
        }
        self.advance(agents, dt, Some(grid), Some(field))
    }

    fn advance(
        &mut self,
        agents: &mut [Agent],
        dt: f32,
        grid: Option<&Grid>,
        field: Option<&FlowField>,
    ) -> Result<(), NavError> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(NavError::InvalidTimeStep);
        }
        let mut min_radius = f64::INFINITY;
        let mut bin_size = 0.0_f64;
        let mut speed = 0.0_f64;
        for (i, a) in agents.iter().enumerate() {
            if !a.position.is_finite()
                || !a.radius.is_finite()
                || a.radius <= 0.0
                || !a.max_speed.is_finite()
                || a.max_speed < 0.0
                || f64::from(a.position.abs().max_element())
                    + f64::from(dt) * f64::from(a.max_speed)
                    > f64::from(f32::MAX)
                || a.target.is_some_and(|p| !p.is_finite())
                || (grid.is_some() && a.radius > 0.5)
            {
                return Err(NavError::InvalidAgent(i));
            }
            if grid.is_some_and(|g| !clear(g, a.position, a.position, a.radius)) {
                return Err(NavError::AgentBlocked(i));
            }
            speed = speed.max(a.max_speed.into());
            min_radius = min_radius.min(a.radius.into());
            bin_size = bin_size.max(2.0 * (f64::from(a.radius) + HORIZON * f64::from(a.max_speed)));
        }
        if agents.is_empty() || dt == 0.0 {
            return Ok(());
        }
        let steps = ((f64::from(dt) * speed * 2.0 / min_radius).ceil() as usize).max(1);
        if steps > MAX_STEPS {
            return Err(NavError::InvalidTimeStep);
        }
        let h = f64::from(dt) / steps as f64;
        self.previous.resize(agents.len(), EMPTY);
        self.desired.resize(agents.len(), DVec2::ZERO);
        self.correction.resize(agents.len(), DVec2::ZERO);
        for _ in 0..steps {
            self.bins.clear();
            self.correction.fill(DVec2::ZERO);
            for (i, a) in agents.iter().enumerate() {
                let target = match (grid, field) {
                    (Some(g), Some(f)) => flow_target(g, f, a),
                    _ => a.target,
                };
                self.desired[i] = target.map_or(DVec2::ZERO, |p| {
                    ((p.as_dvec2() - a.position.as_dvec2()) / h)
                        .clamp_length_max(a.max_speed.into())
                });

                // Walk only earlier agents, exactly once per candidate pair.
                // No iteration over hash table keys affects simulation order.
                let bin = (a.position.as_dvec2() / bin_size).floor().as_ivec2();
                for dy in -1..=1 {
                    let Some(y) = bin.y.checked_add(dy) else {
                        continue;
                    };
                    for dx in -1..=1 {
                        let Some(x) = bin.x.checked_add(dx) else {
                            continue;
                        };
                        let Some(&head) = self.bins.get(&(x, y)) else {
                            continue;
                        };
                        let mut j = head;
                        while j != EMPTY {
                            let delta =
                                avoidance(a, &agents[j], self.desired[i] - self.desired[j], h);
                            self.correction[i] += delta;
                            self.correction[j] -= delta;
                            j = self.previous[j];
                        }
                    }
                }
                self.previous[i] = self.bins.insert((bin.x, bin.y), i).unwrap_or(EMPTY);
            }
            for (i, a) in agents.iter_mut().enumerate() {
                let v = (self.desired[i] + self.correction[i]).clamp_length_max(a.max_speed.into());
                let p = a.position;
                let mut next = (p.as_dvec2() + v * h).as_vec2();
                if let Some(grid) = grid
                    && !clear(grid, p, next, a.radius)
                {
                    // Slide along an obstacle without tunnelling through corners.
                    let x = Vec2::new(next.x, p.y);
                    let y = Vec2::new(p.x, next.y);
                    let axes = if v.x.abs() >= v.y.abs() {
                        [x, y]
                    } else {
                        [y, x]
                    };
                    next = axes
                        .into_iter()
                        .find(|q| clear(grid, p, *q, a.radius))
                        .unwrap_or(p);
                }
                a.velocity = ((next.as_dvec2() - p.as_dvec2()) / h)
                    .clamp_length_max(a.max_speed.into())
                    .as_vec2();
                a.position = next;
            }
        }
        Ok(())
    }
}

fn flow_target(grid: &Grid, field: &FlowField, agent: &Agent) -> Option<Vec2> {
    let c = grid.cell_at(agent.position)?;
    field.cost(c)?;
    if let Some(next) = field.next_cell(c) {
        let p = grid.center(next)?;
        if clear(grid, agent.position, p, agent.radius) {
            return Some(p);
        }
    }
    // Re-centre before turning in a narrow passage, or settle at the goal.
    grid.center(c)
}

// Conservative swept box around a disc. Boundary-only contact is legal.
fn clear(grid: &Grid, a: Vec2, b: Vec2, radius: f32) -> bool {
    let lo = a.min(b).as_dvec2() - DVec2::splat(radius.into());
    let hi = a.max(b).as_dvec2() + DVec2::splat(radius.into());
    if lo.min_element() < 0.0 || hi.cmpgt(grid.size().as_dvec2()).any() {
        return false;
    }
    let from = lo.floor().as_uvec2();
    let to = hi.ceil().as_uvec2();
    if from.x >= to.x || from.y >= to.y {
        return false;
    }
    for y in from.y..to.y {
        for x in from.x..to.x {
            if !grid.is_open(crate::Cell::new(x, y)) {
                return false;
            }
        }
    }
    true
}

// Predict the closest approach under preferred velocities. If on a collision
// course, steer sideways. For existing overlaps, use opposing radial pushes.
fn avoidance(a: &Agent, b: &Agent, relative: DVec2, dt: f64) -> DVec2 {
    let offset = b.position.as_dvec2() - a.position.as_dvec2();
    let radius = f64::from(a.radius) + f64::from(b.radius);
    let d2 = offset.length_squared();
    let mut correction = DVec2::ZERO;
    if d2 < radius * radius {
        let d = d2.sqrt();
        let axis = if d > 0.0 { offset / d } else { DVec2::X };
        correction -= axis * (radius - d) * 0.5 / dt;
    }
    let approach = offset.dot(relative);
    if approach > 0.0 {
        let t = (approach / relative.length_squared()).min(HORIZON);
        let miss = offset - t * relative;
        let gap = miss.length();
        if gap < radius {
            // A consistent passing side breaks the head-on symmetry.
            let mut side = relative.normalize().perp();
            if side.dot(miss) > 0.0 {
                side = -side;
            }
            let strength = (1.0 - gap / radius) * relative.length() * 0.65;
            correction += side * strength;
        }
    }
    correction
}

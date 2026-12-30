//! Axis-separated swept platform movement. Human controls, replays and
//! predictive search share the same integrator, including jump forgiveness.
use crate::{Board, Controls, DT, Error, Player, Result, Simulation, require};
use glam::{Vec2, vec2};
use kestrel_tiles::WorldRect;
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap},
};

const FORGIVENESS: u8 = 6;

#[derive(Debug, Clone, Copy, Default)]
pub struct PlatformState {
    pub velocity: Vec2,
    pub grounded: bool,
    held: bool,
    coyote: u8,
    buffer: u8,
}

fn extent(p: Player) -> Vec2 {
    vec2(p.radius, p.radius * 1.3)
}

/// Sweep the leading edge. Shrink the interval on the orthogonal axis so
/// that touching a floor does not stop the character crossing a tile seam.
fn sweep(at: Vec2, to: f32, axis: usize, half: Vec2, board: Option<&Board>) -> f32 {
    let Some(board) = board.filter(|b| b.visible) else {
        return to;
    };
    let positive = to > at[axis];
    if at[axis] == to {
        return to;
    }
    let sign = if positive { 1. } else { -1. };
    let eps = (board.size * 0.0003).min(half.min_element() * 0.05);
    let mut lo = at - half + Vec2::splat(eps);
    let mut hi = at + half - Vec2::splat(eps);
    lo[axis] = at[axis].min(to) + sign * half[axis];
    hi[axis] = at[axis].max(to) + sign * half[axis];
    let mut limit = to;
    for tile in board.map.collisions(WorldRect::new(lo, hi)) {
        if positive {
            let wall = tile.bounds.min[axis] - half[axis];
            if wall >= at[axis] - eps {
                limit = limit.min(wall);
            }
        } else {
            let wall = tile.bounds.max[axis] + half[axis];
            if wall <= at[axis] + eps {
                limit = limit.max(wall);
            }
        }
    }
    limit
}

impl PlatformState {
    pub(crate) fn start(at: Vec2, p: Player, board: Option<&Board>) -> Result<Self> {
        if let Some(b) = board.filter(|b| b.visible) {
            require(
                p.radius <= b.size * 4.,
                "platform player radius exceeds four tiles",
            )?;
            let half = extent(p) * 0.9999;
            require(
                b.map
                    .collisions(WorldRect::new(at - half, at + half))
                    .next()
                    .is_none(),
                "platform player starts inside a solid tile",
            )?;
        }
        let grounded =
            at.y >= p.bounds.w || sweep(at, at.y + 0.005, 1, extent(p), board) < at.y + 0.005;
        Ok(Self {
            grounded,
            ..Default::default()
        })
    }

    pub(crate) fn advance(
        &mut self,
        at: Vec2,
        input: Controls,
        p: Player,
        gravity: f32,
        board: Option<&Board>,
    ) -> Vec2 {
        let mut direction = input.axis.x.clamp(-1., 1.);
        let mut jump = input.jump || input.action || input.axis.y < -0.5;
        if let Some(target) = input.target
            && input.axis.length_squared() < 1e-5
        {
            direction = ((target.x - at.x) * 2.7).clamp(-1., 1.);
            jump |= target.y < at.y - p.radius;
        }
        if self.grounded {
            self.coyote = FORGIVENESS;
        }
        if jump && !self.held {
            self.buffer = FORGIVENESS;
        }
        if self.buffer > 0 && self.coyote > 0 {
            self.velocity.y = -p.jump_speed;
            self.coyote = 0;
            self.buffer = 0;
        } else if !jump && self.held && self.velocity.y < -p.jump_speed * 0.42 {
            self.velocity.y = -p.jump_speed * 0.42;
        }
        self.held = jump;
        self.coyote = self.coyote.saturating_sub(1);
        self.buffer = self.buffer.saturating_sub(1);
        let acc = p.acceleration * DT * if self.grounded { 1. } else { 0.72 };
        self.velocity.x += (direction * p.speed - self.velocity.x).clamp(-acc, acc);
        self.velocity.y = (self.velocity.y + gravity * DT).min(p.fall_speed);
        let mut next = at;
        let b = p.bounds;
        for axis in 0..2 {
            let to = next[axis] + self.velocity[axis] * DT;
            let stop = sweep(next, to.clamp(b[axis], b[axis + 2]), axis, extent(p), board);
            let blocked = (stop - to).abs() > 1e-6;
            if axis == 1 {
                self.grounded = self.velocity.y >= 0. && (blocked || stop >= b.w);
            }
            if blocked {
                self.velocity[axis] = 0.;
            }
            next[axis] = stop;
        }
        next
    }
}

#[derive(Clone, Copy)]
struct SearchNode {
    at: Vec2,
    state: PlatformState,
    parent: usize,
    control: Controls,
    steps: u32,
    cost: u32,
}

impl Simulation {
    /// Search short controller sequences using swept collisions, never
    /// teleporting the character. Targets are sampled when planning starts.
    /// Moving pickups can require replanning.
    pub fn platform_plan(&self) -> Result<Vec<Controls>> {
        let state = self
            .platform
            .ok_or_else(|| Error("not a platform scene".into()))?;
        let player = self
            .player()
            .filter(|o| o.visible)
            .ok_or_else(|| Error("scene has no active player".into()))?;
        let p = *self.controller().unwrap();
        require(p.speed > 0., "platform planner requires positive speed")?;
        let mut targets = self.pickup_targets().collect::<Vec<_>>();
        require(
            (1..=128).contains(&targets.len()),
            "autoplay needs 1..128 visible pickups",
        )?;
        let mut origin = SearchNode {
            at: player.center().truncate(),
            state,
            parent: 0,
            control: Controls::default(),
            steps: 0,
            cost: 0,
        };
        let mut path = Vec::new();
        let board = self.board.as_ref();
        let gravity = self.environment.gravity;
        let scale = 4. / board.map_or(1., |b| b.size);
        let mut budget = 450_000_u32;
        while !targets.is_empty() {
            let choice = targets
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.1.distance_squared(origin.at)
                        .total_cmp(&b.1.distance_squared(origin.at))
                        .then(a.0.cmp(&b.0))
                })
                .unwrap()
                .0;
            let (id, goal, radius) = targets.swap_remove(choice);
            let reach = (radius + p.radius).powi(2);
            let mut nodes = vec![origin];
            let mut open = BinaryHeap::from([Reverse((0u32, 0usize))]);
            let mut visited = BTreeSet::new();
            let mut end = None;
            'search: while let Some(Reverse((_, parent))) = open.pop() {
                let n = nodes[parent];
                let key = [
                    (n.at.x * scale).round() as i32,
                    (n.at.y * scale).round() as i32,
                    (n.state.velocity.x * 4. / p.speed).round() as i32,
                    (n.state.velocity.y * 0.65).round() as i32,
                    i32::from(n.state.held),
                    i32::from(n.state.grounded),
                    i32::from(n.state.coyote > 0),
                ];
                if !visited.insert(key) {
                    continue;
                }
                for direction in [1., -1., 0.] {
                    for action in [false, true] {
                        if action && !n.state.held && !n.state.grounded && n.state.coyote == 0 {
                            continue;
                        }
                        let control = Controls {
                            axis: vec2(direction, 0.),
                            action,
                            ..Default::default()
                        };
                        let mut child = SearchNode {
                            control,
                            parent,
                            steps: 0,
                            ..n
                        };
                        for _ in 0..6 {
                            budget = budget.checked_sub(1).ok_or_else(|| {
                                Error(format!("platform search budget exceeded near pickup {id}"))
                            })?;
                            child.at = child.state.advance(child.at, control, p, gravity, board);
                            child.steps += 1;
                            child.cost += 1;
                            if child.at.distance_squared(goal) <= reach {
                                end = Some(nodes.len());
                                nodes.push(child);
                                break 'search;
                            }
                        }
                        let diff = (goal - child.at).abs();
                        let eta = (diff.x / p.speed).max(diff.y / p.jump_speed);
                        let priority = child.cost.saturating_add((eta * 93.) as u32);
                        open.push(Reverse((priority, nodes.len())));
                        nodes.push(child);
                    }
                }
            }
            let mut i = end.ok_or_else(|| Error(format!("no platform route to pickup {id}")))?;
            origin = SearchNode {
                cost: 0,
                ..nodes[i]
            };
            let begin = path.len();
            while i > 0 {
                let n = nodes[i];
                path.extend(std::iter::repeat_n(n.control, n.steps as usize));
                i = n.parent;
            }
            path[begin..].reverse();
            require(path.len() <= 3600, "route exceeds one minute")?;
        }
        Ok(path)
    }
}

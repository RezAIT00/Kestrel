//! Automatic gameplay probes share the character controller used by humans.
use crate::{Controls, Error, NodeId, Result, Simulation, TriggerMode, gameplay::mask, require};
use glam::{UVec2, Vec2};
use kestrel_nav::{Grid, GridSearch};

/// Incremental controller shared by the native player, browser and headless
/// rollout. Waypoints are recomputed when a switch changes traversability.
pub struct Navigator {
    points: Vec<Vec2>,
    switch: Option<NodeId>,
    channels: u32,
    collected: u32,
    reached: usize,
    previous: f32,
    stalled: u8,
    replans: usize,
}

impl Navigator {
    pub fn new(sim: &Simulation) -> Result<Self> {
        let (mut points, switch) = sim.plan_segment()?;
        points.reverse();
        Ok(Self {
            points,
            switch,
            channels: sim.active(),
            collected: sim.collected,
            reached: 0,
            previous: f32::INFINITY,
            stalled: 0,
            replans: 0,
        })
    }
    pub fn reached(&self) -> usize {
        self.reached
    }
    pub fn advance(&mut self, sim: &Simulation) -> Result<Option<Controls>> {
        if sim.ended() {
            return Ok(None);
        }
        if sim.active() != self.channels
            || (sim.objective.channel != 0 && self.collected != sim.collected)
        {
            require(self.replans < 128, "autoplay exceeded 128 route changes")?;
            let mut next = Self::new(sim)?;
            next.replans = self.replans + 1;
            next.reached = self.reached;
            *self = next;
        }
        let at = sim.environment.planar(
            sim.player()
                .ok_or_else(|| Error("player missing".into()))?
                .center(),
        );
        // Press action only while overlapping the selected zone. This keeps
        // sprinting and remote switches from changing the approach path.
        if let Some(switch) = self.switch.and_then(|id| sim.object(id))
            && let Some(t) = switch.trigger
            && at.distance(sim.environment.planar(switch.center()))
                <= sim.controller().unwrap().radius + t.radius
        {
            self.check_progress(0.)?;
            return Ok(Some(Controls {
                action: t.action,
                ..Default::default()
            }));
        }
        while let Some(&target) = self.points.last() {
            let distance = at.distance(target);
            if distance < 0.025 {
                self.points.pop();
                self.reached += 1;
                self.previous = f32::INFINITY;
                self.stalled = 0;
                continue;
            }
            self.check_progress(distance)?;
            return Ok(Some(Controls {
                target: Some(target),
                ..Default::default()
            }));
        }
        Ok(None)
    }
    fn check_progress(&mut self, distance: f32) -> Result<()> {
        self.stalled = if self.previous - distance < 1e-5 {
            self.stalled.saturating_add(1)
        } else {
            0
        };
        self.previous = distance;
        if self.stalled > 30 {
            return Err(Error(format!("blocked at waypoint {}", self.reached)));
        }
        Ok(())
    }
}
impl Simulation {
    /// Trace prerequisite channels back from the exit. Use a bounded fixed
    /// point so cyclic authoring mistakes cannot hang the planner.
    pub(crate) fn needed_switches(&self) -> u32 {
        let mut needed = mask(self.objective.channel) & !self.active();
        if needed == 0 {
            return 0;
        }
        for _ in 0..32 {
            let old = needed;
            for (_, t) in self.triggers() {
                if needed & mask(t.channel) != 0 {
                    needed |= mask(t.requires) & !self.active();
                }
            }
            if old == needed {
                break;
            }
        }
        needed
    }
    pub(crate) fn switch_targets(&self) -> impl Iterator<Item = (NodeId, Vec2)> + '_ {
        let needed = self.needed_switches();
        self.triggers()
            .filter(move |(o, t)| {
                needed & mask(t.channel) != 0
                    && o.visible
                    && t.ready(self.active(), self.collected)
                    && (t.mode != TriggerMode::Hold || t.channel == self.objective.channel)
            })
            .map(|(o, _)| (o.id, self.environment.planar(o.center())))
    }
    /// Plan a deterministic nearest-first collection run. Inflate circular
    /// blockers by the player's radius and smooth paths on the resulting grid.
    /// Dynamic agents are intentionally left in the world during the playtest.
    pub fn route(&self) -> Result<Vec<Vec2>> {
        self.plan_segment().map(|s| s.0)
    }
    fn plan_segment(&self) -> Result<(Vec<Vec2>, Option<NodeId>)> {
        require(
            self.platform.is_none(),
            "platform scenes use platform_plan instead of planar waypoints",
        )?;
        let player = self
            .player()
            .filter(|o| o.visible)
            .ok_or_else(|| Error("scene has no active player".into()))?;
        let p = self.controller().unwrap();
        let env = self.environment;
        let mut targets = self.switch_targets().collect::<Vec<_>>();
        let switching = !targets.is_empty();
        if !switching {
            targets.extend(self.pickups().map(|o| (o.id, env.planar(o.center()))));
        }
        require(
            !targets.is_empty() && targets.len() <= 128,
            "autoplay needs 1..128 reachable switches or visible pickups",
        )?;
        let b = p.bounds;
        let min = Vec2::new(b.x, b.y);
        let max = Vec2::new(b.z, b.w);
        let unit = ((max - min).max_element() / 128.).max(0.042);
        let cells = ((max - min) / unit).floor().as_uvec2() + UVec2::ONE;
        let mut grid = Grid::new(cells.x, cells.y).map_err(|e| Error(e.to_string()))?;
        let position = |c: UVec2| min + c.as_vec2() * unit;
        let cell = |pt: Vec2| {
            ((pt - min) / unit)
                .round()
                .as_uvec2()
                .min(cells - UVec2::ONE)
        };
        let mut budget = 2_000_000usize;
        for obstacle in self.blockers() {
            let safe = p.radius + unit * 0.72;
            let extent = obstacle.extent() + Vec2::splat(safe);
            let lo = cell(obstacle.center - extent);
            let hi = cell(obstacle.center + extent);
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    budget = budget
                        .checked_sub(1)
                        .ok_or_else(|| Error("navigation bake budget exceeded".into()))?;
                    let c = UVec2::new(x, y);
                    if obstacle.overlaps(position(c), safe) {
                        grid.set_blocked(c, true)
                            .map_err(|e| Error(e.to_string()))?;
                    }
                }
            }
        }
        let mut start = env.planar(player.center());
        if self.walk.is_some() {
            self.bake_walk(&mut grid, min, unit)?;
        }
        if let Some(board) = &self.board
            && board.visible
        {
            for y in 0..cells.y {
                for x in 0..cells.x {
                    let c = UVec2::new(x, y);
                    if board.overlaps(position(c), p.radius + unit * 0.54) {
                        grid.set_blocked(c, true)
                            .map_err(|e| Error(e.to_string()))?;
                    }
                }
            }
        }
        let mut search = GridSearch::new();
        let mut path = Vec::new();
        grid.set_blocked(cell(start), false)
            .map_err(|e| Error(e.to_string()))?;
        while !targets.is_empty() {
            let i = targets
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.1.distance_squared(start)
                        .total_cmp(&b.1.distance_squared(start))
                        .then(a.0.cmp(&b.0))
                })
                .unwrap()
                .0;
            let (id, goal) = targets.swap_remove(i);
            let mut to = cell(goal);
            if !grid.is_open(to) {
                // Some valid goal centres are just inside the expanded safety
                // band. A nearby open cell can be within pickup range.
                to = (0..cells.y)
                    .flat_map(|y| (0..cells.x).map(move |x| UVec2::new(x, y)))
                    .filter(|&c| grid.is_open(c))
                    .min_by(|&a, &b| {
                        position(a)
                            .distance_squared(goal)
                            .total_cmp(&position(b).distance_squared(goal))
                    })
                    .ok_or_else(|| Error("no open cells".into()))?;
            }
            let segment = match search.find_path(&grid, cell(start), to) {
                Ok(segment) => segment,
                Err(_) if switching && !targets.is_empty() => continue,
                Err(e) => return Err(Error(format!("no route to target {id}: {e}"))),
            };
            let waypoints = segment.smoothed(&grid).map_err(|e| Error(e.to_string()))?;
            path.extend(waypoints.into_iter().skip(1).map(position));
            path.push(goal);
            if switching {
                return Ok((path, Some(id)));
            }
            start = position(to);
        }
        Ok((path, None))
    }

    pub fn autoplay(&mut self, budget: u32) -> Result<usize> {
        self.autoplay_with(budget, |_| {})
    }

    /// The callback sees exactly the inputs that advanced the simulation,
    /// including any ticks spent approaching the last pickup.
    pub fn autoplay_with(
        &mut self,
        budget: u32,
        mut after_step: impl FnMut(Controls),
    ) -> Result<usize> {
        if self.platform.is_some() {
            let mut switches = 0;
            let mut last = None;
            for input in self.platform_plan()?.into_iter().take(budget as usize) {
                if self.ended() {
                    break;
                }
                self.step(input)?;
                after_step(input);
                if Some(input) != last {
                    switches += 1;
                }
                last = Some(input);
            }
            return Ok(switches);
        }
        let mut nav = Navigator::new(self)?;
        for _ in 0..budget.min(36_000) {
            let Some(controls) = nav.advance(self)? else {
                break;
            };
            self.step(controls)?;
            after_step(controls);
        }
        Ok(nav.reached())
    }
}

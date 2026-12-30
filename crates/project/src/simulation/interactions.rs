use super::*;
use crate::gameplay::mask;

impl Object {
    /// The zone state sampled after movement on the last completed tick.
    pub fn inside(&self) -> bool {
        self.zone.inside
    }
    pub fn entered(&self) -> bool {
        self.zone.entered
    }
    pub fn exited(&self) -> bool {
        self.zone.exited
    }
}

impl Simulation {
    pub fn has_goal(&self) -> bool {
        self.objective.survive
            || self.objective.channel != 0
            || (self.objective.collect_all && self.total != 0)
    }
    pub fn complete(&self) -> bool {
        self.end.is_some_and(|(_, won)| won)
    }
    pub fn failed(&self) -> bool {
        self.end.is_some_and(|(_, won)| !won)
    }
    pub fn ended(&self) -> bool {
        self.end.is_some()
    }
    pub fn end_tick(&self) -> Option<u64> {
        self.end.map(|(tick, _)| tick)
    }
    pub fn signal(&self, channel: u8) -> bool {
        self.active() & mask(channel) != 0
    }
    pub fn channels(&self) -> impl Iterator<Item = u8> + '_ {
        (1..=32).filter(|&n| self.signal(n))
    }
    pub fn triggers(&self) -> impl Iterator<Item = (&Object, Trigger)> + '_ {
        self.zones.iter().map(|&e| {
            let object = self.ecs.get::<Object>(e).unwrap();
            (object, object.trigger.unwrap())
        })
    }
    pub(crate) fn active(&self) -> u32 {
        self.latched | self.held
    }
    pub(super) fn script_inputs(&self, input: Controls, time: f32) -> Signals {
        Signals {
            tick: u32::try_from(self.tick.max(1)).unwrap_or(u32::MAX),
            time,
            input,
            score: self.score,
            hits: self.hits,
            total: self.total,
            collected: self.collected,
            complete: self.complete(),
            failed: self.failed(),
            player: self.player().filter(|o| o.visible).map(Object::center),
            environment: self.environment,
            active: self.active(),
            grounded: self.walk.is_some_and(|s| s.grounded)
                || self.platform.is_some_and(|s| s.grounded),
            forward: self.walk.map_or(Vec3::ZERO, WalkState::forward),
        }
    }

    /// Preorder propagates visibility without touching the interpolation pair.
    /// Only needed when an interaction changes the set of visible objects.
    pub(super) fn refresh_visibility(&mut self) {
        let active = self.active();
        for &e in &self.entities {
            let o = self.ecs.get::<Object>(e).unwrap();
            let visible = o.enabled
                && !o.collected
                && o.receiver.is_none_or(|r| r.enabled(active))
                && o.parent
                    .is_none_or(|parent| self.ecs.get::<Object>(parent).unwrap().visible);
            if visible != o.visible {
                self.ecs.get_mut::<Object>(e).unwrap().visible = visible;
            }
        }
        self.blockers
            .refresh(|e| self.ecs.get::<Object>(e).unwrap().visible);
    }

    /// Snapshot reads make simultaneous triggers independent of the scene's
    /// node order. Held plates OR together. Multiple toggles cancel in pairs.
    /// Script clears take precedence over sets and toggles for this tick.
    pub(super) fn process_zones(
        &mut self,
        player: Option<(Vec2, f32)>,
        action: bool,
        mut writes: Writes,
        collected_this_tick: bool,
    ) {
        let before = self.active();
        let mut held = 0;
        let mut toggle = 0;
        let span = self.walk_span();
        for &e in &self.zones {
            let o = self.ecs.get_mut::<Object>(e).unwrap();
            let t = o.trigger.unwrap();
            let center = o.center();
            let inside = o.visible
                && player.is_some_and(|(p, r)| {
                    walk::overlap(span, self.environment, p, r, center, t.radius)
                });
            let pressed = inside && (!t.action || action) && t.ready(before, self.collected);
            let edge = pressed && !o.zone.pressed;
            o.zone = ZoneState {
                inside,
                entered: inside && !o.zone.inside,
                exited: !inside && o.zone.inside,
                pressed,
            };
            if o.zone.entered || o.zone.exited {
                self.cues.push(if inside {
                    Cue::Enter(center)
                } else {
                    Cue::Leave(center)
                });
                self.cue_sources.push(Some(o.id));
            }
            let bit = mask(t.channel);
            match t.mode {
                TriggerMode::Hold if pressed => held |= bit,
                TriggerMode::Latch if edge => writes.set |= bit,
                TriggerMode::Toggle if edge => toggle ^= bit,
                _ => {}
            }
            if edge && (t.mode != TriggerMode::Latch || self.latched & bit == 0) {
                self.cues.push(Cue::Activate(center));
                self.cue_sources.push(Some(o.id));
            }
        }
        self.latched = ((self.latched ^ toggle) | writes.set) & !writes.clear;
        self.held = held;
        // A pickup can also be a switch. Every overlap uses the same
        // visibility snapshot, then collection and channel changes take effect.
        if collected_this_tick || before != self.active() && self.receivers {
            self.refresh_visibility();
        }
    }

    pub(super) fn resolve_objective(&mut self) {
        let goal = &self.objective;
        let lethal = goal.max_hits != 0 && self.hits >= goal.max_hits;
        let timeout = goal.limit_ticks != 0 && self.tick >= u64::from(goal.limit_ticks);
        let met = self.has_goal()
            && (!goal.collect_all || self.collected >= self.total)
            && (goal.channel == 0 || self.signal(goal.channel))
            && (!goal.survive || timeout);
        // A lethal hit always wins a tie. A safe exit on the last tick counts.
        if lethal || met || timeout {
            let won = !lethal && met;
            self.end = Some((self.tick, won));
            self.cues
                .push(if won { Cue::Complete } else { Cue::Failed });
            self.cue_sources.push(None);
        }
    }
}

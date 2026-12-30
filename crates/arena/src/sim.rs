//! Arena coordinates are centered with positive Y pointing down.
//! Velocities are in field units per second.
use kestrel::prelude::{Vec2, vec2};

pub const HZ: u16 = 60;
pub const HALF: Vec2 = Vec2::new(512., 224.);
pub const MOUTH: f32 = 78.;
pub const CORNER: f32 = 72.;
pub const PAWN: f32 = 29.;
pub const DISC: f32 = 16.;
pub const COOLDOWN: u8 = 78;
pub const ROUND: u16 = 90 * HZ;
pub const READY: u16 = 75;
pub const GOAL: u16 = 90;
pub const TARGET: u8 = 5;
pub const FINISH: u16 = 240;
const DT: f32 = 1. / HZ as f32;
const SUBSTEPS: usize = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Drive {
    pub axis: Vec2,
    pub dash: bool,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Motion {
    pub pos: Vec2,
    pub vel: Vec2,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Pawn {
    pub motion: Motion,
    pub aim: Vec2,
    pub cooldown: u8,
    pub thrust: u8,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Ready,
    Live,
    Goal,
    Finished,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arena {
    pub tick: u64,
    pub phase: Phase,
    pub delay: u16,
    pub remaining: u16,
    pub score: [u8; 2],
    pub players: [Pawn; 2],
    pub disc: Motion,
    pub touches: [u16; 2],
    pub last: u8,
    pub impact: u8,
    pub round: u32,
}
pub fn sign(side: usize) -> f32 {
    if side == 0 { 1. } else { -1. }
}

impl Default for Arena {
    fn default() -> Self {
        let mut a = Self {
            tick: 0,
            phase: Phase::Ready,
            delay: READY,
            remaining: ROUND,
            score: [0, 0],
            players: [Pawn::default(); 2],
            disc: Motion::default(),
            touches: [0, 0],
            last: 0,
            impact: 0,
            round: 1,
        };
        a.serve();
        a
    }
}
impl Arena {
    fn serve(&mut self) {
        for (i, p) in self.players.iter_mut().enumerate() {
            let aim = Vec2::X * sign(i);
            *p = Pawn {
                motion: Motion {
                    pos: -aim * 278.,
                    vel: Vec2::ZERO,
                },
                aim,
                ..Default::default()
            };
        }
        self.disc = Motion::default();
        self.phase = Phase::Ready;
        self.delay = READY;
        self.impact = 0;
    }
    pub fn winner(&self) -> Option<usize> {
        use std::cmp::Ordering;
        match self.score[0].cmp(&self.score[1]) {
            Ordering::Less => Some(1),
            Ordering::Greater => Some(0),
            Ordering::Equal => None,
        }
    }
    fn finish(&mut self) {
        self.phase = Phase::Finished;
        self.delay = FINISH;
    }
    fn goal(&mut self, i: usize) {
        self.score[i] += 1;
        self.last = i as u8;
        self.disc.vel = Vec2::ZERO;
        self.phase = Phase::Goal;
        self.delay = GOAL;
        self.impact = 12;
    }
    pub fn step(&mut self, controls: [Drive; 2]) {
        self.tick += 1;
        self.impact = self.impact.saturating_sub(1);
        if self.phase != Phase::Live {
            self.delay = self.delay.saturating_sub(1);
            if self.delay == 0 {
                match self.phase {
                    Phase::Ready => {
                        self.phase = Phase::Live;
                        let turn = self.score[0] + self.score[1] + (self.round % 2) as u8;
                        self.disc.vel = vec2(
                            sign(usize::from(turn % 2)) * 72.,
                            if turn.is_multiple_of(3) { 56. } else { -56. },
                        );
                    }
                    Phase::Goal if self.score.contains(&TARGET) || self.remaining == 0 => {
                        self.finish()
                    }
                    Phase::Goal => self.serve(),
                    Phase::Finished => {
                        let (tick, round) = (self.tick, self.round.wrapping_add(1));
                        *self = Self {
                            tick,
                            round,
                            ..Default::default()
                        };
                    }
                    Phase::Live => {}
                }
            }
            return;
        }
        self.remaining = self.remaining.saturating_sub(1);
        for (p, drive) in self.players.iter_mut().zip(controls) {
            p.control(drive);
        }
        for _ in 0..SUBSTEPS {
            let dt = DT / SUBSTEPS as f32;
            for p in &mut self.players {
                p.motion.pos += p.motion.vel * dt;
            }
            let [a, b] = &mut self.players;
            let separation = b.motion.pos - a.motion.pos;
            if separation.length_squared() < (PAWN * 2.).powi(2) {
                let n = separation.try_normalize().unwrap_or(Vec2::X);
                let adjust = (2. * PAWN - separation.length()) * 0.5 * n;
                a.motion.pos -= adjust;
                b.motion.pos += adjust;
                let impulse = (a.motion.vel - b.motion.vel).dot(n).max(0.) * 0.65 * n;
                a.motion.vel -= impulse;
                b.motion.vel += impulse;
            }
            for p in &mut self.players {
                rail(&mut p.motion, PAWN, false);
            }
            self.disc.pos += self.disc.vel * dt;
            if self.disc.pos.x.abs() >= HALF.x + DISC && self.disc.pos.y.abs() <= MOUTH - DISC {
                self.goal(usize::from(self.disc.pos.x < 0.));
                return;
            }
            if rail(&mut self.disc, DISC, true) {
                self.impact = self.impact.max(4);
            }
            for i in 0..2 {
                let p = &mut self.players[i];
                let delta = self.disc.pos - p.motion.pos;
                if delta.length_squared() < (PAWN + DISC).powi(2) {
                    let n = delta.try_normalize().unwrap_or(p.aim);
                    self.disc.pos = p.motion.pos + n * (PAWN + DISC);
                    let approach = (p.motion.vel - self.disc.vel).dot(n);
                    if approach > 0. {
                        let kick = if p.thrust > 0 { 290. } else { 62. };
                        self.disc.vel =
                            (self.disc.vel + n * (approach * 1.48 + kick)).clamp_length_max(940.);
                        p.motion.vel -= n * (approach * 0.17);
                        self.touches[i] = self.touches[i].saturating_add(1);
                        self.last = i as u8;
                        self.impact = 10;
                    }
                }
            }
        }
        self.disc.vel *= 0.996;
        if self.remaining == 0 {
            self.finish();
        }
    }

    /// A local steering policy. Approach behind the disc, return to defend
    /// when it passes and time a dash only when lined up with the goal.
    pub fn bot(&self, i: usize) -> Drive {
        let p = self.players[i];
        let disc = self.disc;
        let forward = sign(i);
        let own = vec2(-forward * (HALF.x - 52.), 0.);
        let target = vec2(forward * (HALF.x + 16.), 0.);
        let offset = disc.pos - p.motion.pos;
        let approach = offset.length();
        let lead = (approach / 1350.).clamp(0.015, 0.19);
        let future = disc.pos + disc.vel * lead;
        let strike = (target - future).normalize_or(Vec2::X * forward);
        let aligned = strike.dot(offset.normalize_or_zero());
        let mut point = future - strike * (PAWN + DISC + 22.);
        if aligned > 0.81 && approach < 140. {
            point = future + strike * 12.;
        }
        if forward * offset.x < -8. && forward * disc.pos.x > -HALF.x + 120. {
            point = vec2(
                future.x - forward * 96.,
                future.y + (p.motion.pos.y - future.y).signum() * 68.,
            );
        }
        if forward * disc.pos.x < -HALF.x + 120. {
            point = if forward * offset.x < 0. {
                own.lerp(disc.pos, 0.6)
            } else {
                future
            };
        }
        point = point.clamp(-HALF + Vec2::splat(PAWN), HALF - Vec2::splat(PAWN));
        let desire = (point - p.motion.pos - p.motion.vel * 0.04) / 44.;
        let axis = desire.clamp_length_max(if i == 1 { 0.84 } else { 0.87 });
        Drive {
            axis,
            dash: aligned > 0.93 && approach < 126. && approach > 42. && p.cooldown == 0,
        }
    }
}

impl Pawn {
    fn control(&mut self, drive: Drive) {
        self.cooldown = self.cooldown.saturating_sub(1);
        self.thrust = self.thrust.saturating_sub(1);
        let axis = if drive.axis.is_finite() {
            drive.axis.clamp_length_max(1.)
        } else {
            Vec2::ZERO
        };
        if axis.length_squared() > 0.01 {
            self.aim = axis.normalize();
        }
        if drive.dash && self.cooldown == 0 {
            self.cooldown = COOLDOWN;
            self.thrust = 9;
            self.motion.vel = self.aim * 730.;
        }
        if self.thrust == 0 {
            self.motion.vel += (axis * 352. - self.motion.vel) * 0.197;
        } else {
            self.motion.vel *= 0.985;
        }
    }
    /// Replay unacknowledged local controls without imparting a second impulse
    /// to a remote pawn or overwriting the authoritative disc.
    pub fn predict(&mut self, drive: Drive) {
        self.control(drive);
        self.motion.pos += self.motion.vel * DT;
        rail(&mut self.motion, PAWN, false);
    }
}

fn rail(body: &mut Motion, r: f32, goal: bool) -> bool {
    let mut hit = false;
    let speed = if goal { 0.965 } else { 0.28 };
    let q = body.pos.abs();
    let s = body.pos.signum();
    let mut reflect = |n: Vec2, dist: f32| {
        if dist > 0. {
            body.pos -= n * dist;
            let v = body.vel.dot(n);
            if v > 0. {
                body.vel -= n * (1. + speed) * v;
                hit = true;
            }
        }
    };
    let edge = HALF - Vec2::splat(CORNER);
    if q.x > edge.x && q.y > edge.y {
        let corner = q - edge;
        reflect(corner.normalize() * s, corner.length() - (CORNER - r));
    } else {
        reflect(Vec2::Y * s.y, q.y - HALF.y + r);
        if !goal || q.y > MOUTH - r {
            reflect(Vec2::X * s.x, q.x - HALF.x + r);
        }
    }
    hit
}

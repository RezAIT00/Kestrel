use crate::{
    Agent, Behavior, Controls, DT, Environment, Error, Object, Result, Script, gameplay::Writes,
    require,
};
use glam::{EulerRot, Quat, Vec2, Vec3};
use kestrel_ai::{
    Trace,
    utility::{Candidate, Curve, select},
};
use kestrel_script::{Context, Instance, Program};

pub(crate) struct Logic {
    pub vm: Instance,
    pub fault: Option<String>,
    pub(crate) params: [f32; 8],
    pub(crate) last_tick: Option<u32>,
}
pub(crate) struct Signals {
    pub tick: u32,
    pub time: f32,
    pub input: Controls,
    pub score: u32,
    pub hits: u32,
    pub collected: u32,
    pub total: u32,
    pub complete: bool,
    pub failed: bool,
    pub player: Option<Vec3>,
    pub environment: Environment,
    pub active: u32,
    pub grounded: bool,
    pub forward: Vec3,
}

impl Logic {
    /// `reused` is a previous translation of this exact source and binary.
    pub fn load(script: &Script, reused: Option<&Program>) -> Result<(Program, [f32; 8])> {
        require(
            script.params.iter().all(|n| n.is_finite()),
            "Rust parameters must be finite",
        )?;
        let program = match reused {
            Some(shared) => shared.clone(),
            None => Program::from_scene(&script.source, &script.wasm).map_err(Error)?,
        };
        Ok((program, script.params))
    }
    pub fn new((program, params): &(Program, [f32; 8])) -> Result<Self> {
        Ok(Self {
            vm: program.instantiate().map_err(Error)?,
            fault: None,
            params: *params,
            last_tick: None,
        })
    }
    pub fn run(&mut self, o: &mut Object, s: &Signals, writes: &mut Writes) -> bool {
        if self.fault.is_some() {
            return false;
        }
        let mut frame = Context {
            tick: s.tick,
            dt: DT,
            time: s.time,
            score: s.score,
            hits: s.hits,
            collected: s.collected,
            total: s.total,
            complete: s.complete,
            failed: s.failed,
            axis: s.input.axis.to_array(),
            action: s.input.action,
            jump: s.input.jump,
            look: s.input.look.to_array(),
            grounded: s.grounded,
            forward: s.forward.to_array(),
            has_player: s.player.is_some(),
            player: s.player.unwrap_or_default().to_array(),
            distance: s
                .player
                .map_or(1e6, |p| s.environment.planar(o.center() - p).length()),
            inside: o.inside(),
            entered: o.entered(),
            exited: o.exited(),
            channels: s.active,
            origin: o.origin.to_array(),
            position: o.position.to_array(),
            tint: o.tint.to_array(),
            params: self.params,
            ..Default::default()
        };
        self.last_tick = Some(s.tick);
        if let Err(error) = self.vm.update(&mut frame) {
            self.fault = Some(error);
            return false;
        }
        writes.merge(Writes {
            set: frame.enable,
            clear: frame.disable,
        });
        o.position = Vec3::from_array(frame.position);
        let [x, y, z] = frame.rotation_delta;
        if frame.rotation_delta != [0.; 3] {
            o.rotation = (o.rotation * Quat::from_euler(EulerRot::XYZ, x, y, z)).normalize();
        }
        o.tint = Vec3::from_array(frame.tint);
        frame.ping
    }
}

pub(crate) struct Brain {
    pub agent: Agent,
    pub last: Option<usize>,
    pub decision: &'static str,
}
impl Brain {
    pub fn new(agent: Agent) -> Self {
        Self {
            agent,
            last: None,
            decision: "idle",
        }
    }
    /// Score following a moving target against maintaining a safe distance
    /// and patrolling when no target is present. Hysteresis prevents flicker.
    pub fn velocity(
        &mut self,
        position: Vec2,
        home: Vec2,
        player: Option<Vec2>,
        time: f32,
    ) -> Vec2 {
        let a = self.agent;
        let delta = player.unwrap_or(position) - position;
        let d = delta.length();
        let near = (1. - d / a.radius).clamp(0., 1.);
        let far = ((d - a.distance) / a.radius).clamp(0., 1.);
        let wants_seek =
            player.is_some() && matches!(a.behavior, Behavior::Follow | Behavior::Hunt);
        let wants_flee = player.is_some() && a.behavior == Behavior::Flee;
        let wants_patrol = player.is_none() || a.behavior == Behavior::Patrol;
        let candidates = [
            Candidate {
                weight: if wants_seek { 1. } else { 0. },
                terms: &[(far, Curve::Linear)],
            },
            Candidate {
                weight: if wants_flee { 1. } else { 0. },
                terms: &[(near, Curve::SmoothStep)],
            },
            Candidate {
                weight: if wants_patrol { 1. } else { 0. },
                terms: &[],
            },
            Candidate {
                weight: 0.015,
                terms: &[],
            },
        ];
        self.last = select(&candidates, self.last, 0.009, &mut Trace::default())
            .ok()
            .flatten()
            .map(|w| w.index);
        let (decision, direction) = match self.last {
            Some(0) => (
                "pursue",
                delta.normalize_or_zero() * (d - a.distance).max(0.),
            ),
            Some(1) => ("evade", -delta.normalize_or(Vec2::X) * a.radius),
            Some(2) => {
                let (s, c) = (time * a.speed / a.radius).sin_cos();
                ("patrol", home + Vec2::new(s, c) * a.radius - position)
            }
            _ => ("idle", Vec2::ZERO),
        };
        self.decision = decision;
        (direction / DT).clamp_length_max(a.speed)
    }
}

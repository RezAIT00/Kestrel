//! Versioned, human-editable regression tests shared by Studio, the native
//! player, AI clients and the headless test runner. Each input takes effect
//! before its first tick. Check positions after the final tick.
use crate::{Action, Controls, NodeId, Result, Scene, Simulation, require};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// One minute at 60 Hz, even if an analog input changes on every single tick.
pub const MAX_REPLAY_TICKS: u32 = 3600;

const fn version() -> u8 {
    1
}
const fn radius() -> f32 {
    0.025
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub id: NodeId,
    pub position: Vec3,
    #[serde(default = "radius")]
    pub tolerance: f32,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Expectations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    /// The exact set of active channels at the end of a replay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_score: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collected: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hits: Option<u32>,
    /// Unit view direction at the end of a walk recording.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forward: Option<Vec3>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grounded: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<Probe>,
}

impl Expectations {
    /// Detect script errors even when the author supplied no other assertions.
    pub fn failures(&self, sim: &Simulation) -> Vec<String> {
        let mut out: Vec<_> = sim
            .faults()
            .take(32)
            .map(|(id, why)| format!("node {id}: {why}"))
            .collect();
        if let Some(expected) = self.complete
            && expected != sim.complete()
        {
            out.push(format!(
                "expected complete={expected}, got {}",
                sim.complete()
            ));
        }
        if let Some(expected) = self.failed
            && expected != sim.failed()
        {
            out.push(format!("expected failed={expected}, got {}", sim.failed()));
        }
        if let Some(expected) = &self.channels {
            let mut sorted = expected.clone();
            sorted.sort_unstable();
            let found = sim.channels().collect::<Vec<_>>();
            if sorted != found {
                out.push(format!("expected channels {sorted:?}, got {found:?}"));
            }
        }
        if let Some(n) = self.min_score
            && sim.score < n
        {
            out.push(format!("expected score >= {n}, got {}", sim.score));
        }
        if let Some(n) = self.collected
            && sim.collected != n
        {
            out.push(format!("expected {n} pickups, got {}", sim.collected));
        }
        if let Some(n) = self.max_hits
            && sim.hits > n
        {
            out.push(format!("expected at most {n} hits, got {}", sim.hits));
        }
        if let Some(expected) = self.forward
            && sim
                .walk
                .is_none_or(|s| s.forward().distance(expected) > 0.002)
        {
            out.push(format!("expected walk camera direction {expected}"));
        }
        if let Some(expected) = self.grounded
            && sim
                .walk
                .map(|s| s.grounded)
                .or_else(|| sim.platform.map(|s| s.grounded))
                != Some(expected)
        {
            out.push(format!("expected grounded={expected}"));
        }
        for p in &self.positions {
            let id = p.id;
            match sim.object(id) {
                None => out.push(format!("node {id} is missing")),
                Some(o) => {
                    let distance = o.center().distance(p.position);
                    if !distance.is_finite() || distance > p.tolerance {
                        out.push(format!(
                            "node {id} expected {} within {}, got {}",
                            p.position,
                            p.tolerance,
                            o.center()
                        ));
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    #[serde(default = "version")]
    pub version: u8,
    /// Provenance only. A regression test can run against newer revisions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub expect: Expectations,
}

impl Replay {
    /// Preflight the entire tape before changing the live simulation.
    pub fn validate(&self) -> Result<u32> {
        require(self.version == version(), "unknown replay version")?;
        require(
            self.expect
                .forward
                .is_none_or(|d| d.is_finite() && (d.length() - 1.).abs() < 0.001),
            "expected camera direction must be a unit vector",
        )?;
        require(
            self.expect.positions.len() <= 64,
            "at most 64 position assertions",
        )?;
        if let Some(bits) = &self.expect.channels {
            let mut seen = 0;
            for &n in bits {
                let bit = crate::gameplay::mask(n);
                require(
                    bit != 0 && seen & bit == 0,
                    "channel assertions must be unique numbers in 1..32",
                )?;
                seen |= bit;
            }
        }
        for probe in &self.expect.positions {
            require(
                probe.id != 0
                    && probe.position.is_finite()
                    && probe.tolerance.is_finite()
                    && probe.tolerance >= 0.,
                "position probes need an id, a finite position and a nonnegative tolerance",
            )?;
        }
        validate_actions(&self.actions)
    }
    pub fn inputs(&self) -> impl Iterator<Item = Controls> + '_ {
        self.actions
            .iter()
            .flat_map(|a| std::iter::repeat_n(a.input, a.ticks as usize))
    }
}

pub(crate) fn validate_actions(actions: &[Action]) -> Result<u32> {
    require(
        !actions.is_empty() && actions.len() <= MAX_REPLAY_TICKS as usize,
        "expected 1..3600 actions",
    )?;
    let mut ticks = 0;
    for a in actions {
        require(
            a.ticks > 0 && a.ticks <= MAX_REPLAY_TICKS - ticks,
            "playtests require 1..3600 ticks in total",
        )?;
        require(a.input.valid(), "non-finite input")?;
        ticks += a.ticks;
    }
    Ok(ticks)
}

/// Records a stream of controller values without rounding analog input.
#[derive(Default)]
pub struct Recorder {
    actions: Vec<Action>,
    ticks: u32,
}

impl Recorder {
    pub fn ticks(&self) -> u32 {
        self.ticks
    }
    pub fn full(&self) -> bool {
        self.ticks == MAX_REPLAY_TICKS
    }

    /// Returns false if the tape was already full.
    pub fn record(&mut self, input: Controls) -> bool {
        if self.full() {
            return false;
        }
        if let Some(last) = self.actions.last_mut()
            && last.input == input
        {
            last.ticks += 1;
        } else {
            self.actions.push(Action { ticks: 1, input });
        }
        self.ticks += 1;
        true
    }

    /// Attach regression checks for the outcome seen when the tape was made.
    pub fn finish(self, scene: &Scene, sim: &Simulation) -> Result<Replay> {
        require(
            u64::from(self.ticks) == sim.tick,
            "recording must cover every tick from the start",
        )?;
        let positions = sim
            .player()
            .map(|o| Probe {
                id: o.id,
                position: o.center(),
                tolerance: radius(),
            })
            .into_iter()
            .collect();
        let replay = Replay {
            version: version(),
            scene: Some(scene.name().into()),
            revision: Some(scene.revision()),
            actions: self.actions,
            expect: Expectations {
                complete: Some(sim.complete()),
                failed: Some(sim.failed()),
                channels: Some(sim.channels().collect()),
                min_score: Some(sim.score),
                collected: Some(sim.collected),
                max_hits: Some(sim.hits),
                forward: sim.walk.map(|s| s.forward()),
                grounded: sim.walk.map(|s| s.grounded),
                positions,
            },
        };
        replay.validate()?;
        Ok(replay)
    }
}

//! Collect successful demonstrations at nearby starts, then check the fitted
//! controllers on the original start and four distinct validation positions.
use super::*;
use std::cmp::Reverse;

/// Parameters for local multi-start training. Axis is world XY in 2D, XZ in
/// 3D. It is normalized before use. No remote inference or worker pool is used.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Coach {
    pub axis: Vec2,
    pub radius: f32,
    pub depth: usize,
    pub ticks: u32,
}
impl Default for Coach {
    fn default() -> Self {
        Self {
            axis: Vec2::X,
            radius: 1.,
            depth: MAX_DEPTH,
            ticks: 1200,
        }
    }
}

#[derive(Serialize)]
struct Trial {
    offset: Vec2,
    valid: bool,
    passed: bool,
    ticks: u64,
    hits: u32,
    score: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}
#[derive(Serialize)]
struct Candidate {
    name: &'static str,
    training: PolicyReport,
    trials: Vec<Trial>,
    valid: usize,
    passed: usize,
    #[serde(skip)]
    policy: Controller,
}

impl Candidate {
    fn rank(&self) -> (bool, usize, Reverse<u64>, Reverse<u64>, Reverse<usize>) {
        // An easier shifted exit must never replace a working original start.
        let passed = || self.trials.iter().filter(|t| t.passed);
        (
            self.trials[0].passed,
            self.passed,
            Reverse(passed().map(|t| u64::from(t.hits)).sum()),
            Reverse(passed().map(|t| t.ticks).sum()),
            Reverse(self.training.nodes),
        )
    }
}

impl Project {
    fn coach_start(&self, offset: Vec2) -> Result<Simulation> {
        if offset == Vec2::ZERO {
            return self.instantiate();
        }
        let id = self
            .simulation
            .player()
            .ok_or_else(|| Error("training needs a player".into()))?
            .id;
        let config = self.simulation.controller().unwrap();
        let env = self.simulation.environment;
        let translation = self.scene().node(id).unwrap().translation + env.lift(offset);
        let p = env.planar(translation);
        let b = config.bounds;
        require(
            p.x >= b.x && p.y >= b.y && p.x <= b.z && p.y <= b.w,
            "offset outside player bounds",
        )?;
        let ops = vec![Edit::SetTransform {
            id,
            translation: Some(translation),
            rotation: None,
            scale: None,
        }];
        let sim = self
            .preview(&Patch {
                base_revision: self.scene().revision(),
                ops,
            })?
            .simulation;
        require(
            !sim.blockers().iter().any(|s| s.overlaps(p, config.radius)),
            "offset overlaps a blocker",
        )?;
        Ok(sim)
    }

    fn coach_lesson(&self, offset: Vec2, ticks: u32) -> Result<Replay> {
        let mut sim = self.coach_start(offset)?;
        let mut tape = Recorder::default();
        sim.autoplay_with(ticks, |input| {
            tape.record(input);
        })?;
        require(
            sim.complete(),
            "the planner could not finish within the tick budget",
        )?;
        require(
            sim.faults().next().is_none(),
            "script fault during demonstration",
        )?;
        tape.finish(self.scene(), &sim)
    }

    fn coach_trial(&self, policy: &Controller, offset: Vec2, ticks: u32) -> Trial {
        let mut trial = Trial {
            offset,
            valid: false,
            passed: false,
            ticks: 0,
            hits: 0,
            score: 0,
            reason: None,
        };
        let run = || -> Result<Simulation> {
            let mut sim = self.coach_start(offset)?;
            for _ in 0..ticks {
                if sim.ended() {
                    break;
                }
                sim.step(policy.decide(&sim)?.0)?;
                if sim.faults().next().is_some() {
                    break;
                }
            }
            Ok(sim)
        };
        match run() {
            Ok(sim) => {
                trial.valid = true;
                trial.ticks = sim.tick;
                trial.hits = sim.hits;
                trial.score = sim.score;
                trial.reason = if let Some((id, e)) = sim.faults().next() {
                    Some(format!("node {id}: {e}"))
                } else if sim.failed() {
                    Some("loss condition".into())
                } else if !sim.complete() {
                    Some("tick budget reached".into())
                } else {
                    None
                };
                trial.passed = trial.reason.is_none();
            }
            Err(e) => trial.reason = Some(e.to_string()),
        }
        trial
    }

    /// Produce a portable policy and a report explaining why it was selected.
    /// Validation positions affect selection and should not be reported as
    /// independent test data. The live revision and player state are untouched.
    pub fn coach(&self, options: Coach) -> Result<Value> {
        let Coach {
            axis,
            radius,
            depth,
            ticks,
        } = options;
        require(
            axis.is_finite() && axis.length_squared().is_finite() && axis.length_squared() >= 1e-8,
            "choose a nonzero finite coaching axis",
        )?;
        require(
            (0.01..=10.).contains(&radius),
            "coaching radius must be 0.01..10",
        )?;
        require(
            (1..=MAX_DEPTH).contains(&depth),
            "policy depth must be 1..24",
        )?;
        require(
            (1..=MAX_REPLAY_TICKS).contains(&ticks),
            "coaching requires 1..3600 ticks",
        )?;
        let sim = &self.simulation;
        require(
            sim.player().is_some() && sim.has_goal(),
            "training needs a player and a goal",
        )?;
        let span = axis.normalize() * radius;
        let mut starts = vec![Vec2::ZERO];
        let mut lessons = vec![self.coach_lesson(Vec2::ZERO, ticks)?];
        let mut skipped = Vec::new();
        for offset in [-span, span] {
            match self.coach_lesson(offset, ticks) {
                Ok(tape) => {
                    starts.push(offset);
                    lessons.push(tape);
                }
                Err(e) => skipped.push(json!({"offset":offset,"reason":e.to_string()})),
            }
        }
        let evaluate = |name, count| -> Result<Candidate> {
            let (policy, training) =
                Controller::train_with(&lessons[..count], depth, |i| self.coach_start(starts[i]))?;
            let trials: Vec<_> = [0., -0.75, -0.25, 0.25, 0.75]
                .into_iter()
                .map(|d| self.coach_trial(&policy, span * d, ticks))
                .collect();
            Ok(Candidate {
                name,
                training,
                valid: trials.iter().filter(|t| t.valid).count(),
                passed: trials.iter().filter(|t| t.passed).count(),
                trials,
                policy,
            })
        };
        let mut candidates = vec![evaluate("original", 1)?];
        if lessons.len() > 1 {
            candidates.push(evaluate("multi_start", lessons.len())?);
        }
        let selected =
            usize::from(candidates.len() > 1 && candidates[1].rank() > candidates[0].rank());
        let winner = &candidates[selected];
        Ok(
            json!({"revision":self.scene().revision(),"options":options,"training_offsets":starts,
            "skipped":skipped,"candidates":candidates,"selected":winner.name,
            "passed":winner.trials[0].passed,"training":winner.training,"policy":winner.policy.export()}),
        )
    }
}

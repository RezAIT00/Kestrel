//! Search-based procedural generation. Score connected candidates with the
//! same 60 Hz controller used in play, then independently replay the winner.
mod layout;
mod recipe;
mod scene;
use crate::{Error, MAX_REPLAY_TICKS, Project, Recorder, Replay, Result, require};
use glam::Vec2;
use kestrel_ecs::Rng;
use layout::Layout;
pub use recipe::{LevelSize, Pace, Recipe, Theme};
use serde_json::{Value, json};

const CANDIDATES: usize = 4;

struct Candidate {
    project: Project,
    layout: Layout,
    solution: Replay,
    penalty: u64,
    variant: usize,
}

impl Recipe {
    fn candidate(self, i: usize) -> Result<Candidate> {
        let mut rng = Rng::new(u64::from(self.seed) | ((i as u64) << 32));
        let map = Layout::build(self, &mut rng);
        let project = scene::build(self, &map, &mut rng, i)?;
        let mut sim = project.instantiate()?;
        let mut tape = Recorder::default();
        sim.autoplay_with(MAX_REPLAY_TICKS, |input| {
            tape.record(input);
        })?;
        require(
            sim.complete() && sim.faults().next().is_none(),
            "route did not reach the objective in budget",
        )?;
        let duration = sim.tick;
        let preferred = (map.width * map.height) as u64 + u64::from(self.pickups) * 106;
        let penalty = match self.pace {
            Pace::Short => duration,
            Pace::Balanced => duration.abs_diff(preferred),
            Pace::Long => u64::from(MAX_REPLAY_TICKS) - duration,
        } + u64::from(sim.hits) * 120;
        let solution = tape.finish(project.scene(), &sim)?;
        Ok(Candidate {
            project,
            layout: map,
            solution,
            penalty,
            variant: i,
        })
    }

    /// All work is isolated. No files, active worlds or undo stacks are edited.
    pub fn generate(self) -> Result<Value> {
        self.validate()?;
        let mut winner: Option<Candidate> = None;
        let mut trials = Vec::new();
        for i in 0..CANDIDATES {
            match self.candidate(i) {
                Ok(candidate) => {
                    let ticks = candidate.solution.validate()?;
                    trials.push(json!({"variant":i+1,"solved":true,"ticks":ticks,"hits":candidate.solution.expect.max_hits,"penalty":candidate.penalty}));
                    if winner
                        .as_ref()
                        .is_none_or(|w| candidate.penalty < w.penalty)
                    {
                        winner = Some(candidate);
                    }
                }
                Err(e) => trials.push(json!({"variant":i+1,"solved":false,"reason":e.to_string()})),
            }
        }
        let winner = winner.ok_or_else(|| {
            Error("no candidate solved. Try more time, fewer pickups or a different seed".into())
        })?;
        let mut sim = winner.project.instantiate()?;
        let player = |s: &crate::Simulation| -> Vec2 {
            s.environment.planar(s.player().unwrap().center()) + winner.layout.half()
        };
        let mut trail = vec![player(&sim)];
        for input in winner.solution.inputs() {
            sim.step(input)?;
            let point = player(&sim);
            if trail.last().unwrap().distance_squared(point) > 0.16 || sim.ended() {
                trail.push(point);
            }
        }
        require(
            sim.complete() && winner.solution.expect.failures(&sim).is_empty(),
            "generated solution did not replay",
        )?;
        Ok(json!({
            "recipe":self,"scene":winner.project.snapshot()?,"replay":winner.solution,
            "preview":{"layout":winner.layout,"trail":trail},
            "evaluation":{"variant":winner.variant+1,"ticks":sim.tick,"hits":sim.hits,"score":sim.score,"trials":trials}
        }))
    }
}

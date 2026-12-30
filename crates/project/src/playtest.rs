//! Test and inspect a replay without moving the editor or simulation clock.
use crate::tools::{append_cues, observation};
use crate::{
    Controls, MAX_REPLAY_TICKS, Project, Recorder, Replay, Result, SenseConfig, Simulation, require,
};
use serde_json::{Value, json};

impl Project {
    /// Check the default goal in a fresh world, then replay the actual inputs
    /// with assertions in a second world. No-goal scenes get one idle second.
    pub fn playtest(&self) -> Result<(Value, Replay)> {
        let mut sim = self.instantiate()?;
        let mut recording = Recorder::default();
        let goal = sim.has_goal();
        if goal && !sim.objective.survive {
            sim.autoplay_with(MAX_REPLAY_TICKS, |input| {
                recording.record(input);
            })?;
        } else {
            // A sandbox has no victory condition. Check one simulated second.
            let duration = if goal { MAX_REPLAY_TICKS } else { 60 };
            for _ in 0..duration {
                let input = Controls::default();
                sim.step(input)?;
                recording.record(input);
                if sim.ended() {
                    break;
                }
            }
        }
        let mut tape = recording.finish(self.scene(), &sim)?;
        tape.expect.complete = Some(goal);
        tape.expect.failed = Some(false);
        let result = self.test(&tape)?;
        let report = json!({"name":self.scene().name(),"mode":if sim.environment.is_2d() {"2d"} else {"3d"},
        "goal":goal,"ticks":sim.tick,"complete":sim.complete(),"score":sim.score,"hits":sim.hits,
        "passed":result["passed"], "failures":result["failures"]});
        Ok((report, tape))
    }

    /// Rebuild the simulation after exactly `tick` recorded controls. Tick
    /// zero is the authored pose. Invalid input never changes the live world.
    pub fn replay_at(&self, replay: &Replay, tick: u32) -> Result<Simulation> {
        let length = replay.validate()?;
        require(tick <= length, "replay tick exceeds recording length")?;
        let mut sim = self.instantiate()?;
        for control in replay.inputs().take(tick as usize) {
            sim.step(control)?;
        }
        Ok(sim)
    }
    /// Return input, events and optionally sensor readings for one tick.
    pub fn inspect_frame(
        &self,
        replay: &Replay,
        tick: u32,
        sense: Option<SenseConfig>,
    ) -> Result<Value> {
        let sim = self.replay_at(replay, tick)?;
        let mut row = observation(&sim);
        let mut events = Vec::new();
        append_cues(&mut events, &sim);
        let duration = replay.actions.iter().map(|a| a.ticks).sum::<u32>();
        let mut controls = replay.inputs();
        let input = if tick == 0 {
            None
        } else {
            controls.nth(tick as usize - 1)
        };
        row["revision"] = self.scene().revision().into();
        row["events"] = Value::Array(events);
        row["duration"] = duration.into();
        row["scripts"] = self
            .scene()
            .with_component("script")
            .filter_map(|n| sim.script_snapshot(n.id))
            .map(|script| json!(script))
            .collect();
        row["input"] = json!(input);
        row["next_input"] = json!(controls.next());
        if let Some(settings) = sense {
            row["sense"] = json!(sim.sense(settings)?);
        }
        if tick == duration {
            let failures = replay.expect.failures(&sim);
            row["passed"] = failures.is_empty().into();
            row["failures"] = json!(failures);
        }
        Ok(row)
    }
}

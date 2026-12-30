//! The viewport and CI runner both consume the project's replay format.
use super::*;
use kestrel::project::{Expectations, Recorder, Replay};
use serde_json::json;

pub struct Playback {
    pub inputs: std::vec::IntoIter<Controls>,
    expect: Expectations,
}

impl App {
    pub fn begin_recording(&mut self) -> Result<(), String> {
        if self.project.simulation.player().is_none() {
            return Err("Recording requires a player controller".into());
        }
        self.mode("reset")?;
        self.recorder = Some(Recorder::default());
        self.state();
        Ok(())
    }

    pub fn finish_recording(&mut self) -> Result<(), String> {
        let Some(tape) = self.recorder.take() else {
            return Ok(());
        };
        if tape.ticks() > 0 {
            let replay = tape
                .finish(self.project.scene(), &self.project.simulation)
                .map_err(|e| e.to_string())?;
            bridge::send(json!({"type":"recorded","replay":replay}));
        }
        self.state();
        Ok(())
    }

    pub fn watch(&mut self, replay: Replay) -> Result<(), String> {
        replay.validate().map_err(|e| e.to_string())?;
        if self.recorder.is_some() {
            return Err("Finish recording before replaying".into());
        }
        self.mode("reset")?;
        self.playback = Some(Playback {
            inputs: replay.inputs().collect::<Vec<_>>().into_iter(),
            expect: replay.expect,
        });
        self.state();
        Ok(())
    }

    /// Seek from the authored pose. A rejected seek leaves the current view,
    /// recorder and pending playback untouched.
    pub fn seek_replay(&mut self, replay: Replay, tick: u32) -> Result<(), String> {
        if self.recorder.is_some() {
            return Err("Finish recording before inspecting a replay".into());
        }
        let sim = self
            .project
            .replay_at(&replay, tick)
            .map_err(|e| e.to_string())?;
        let inputs = replay
            .inputs()
            .skip(tick as usize)
            .collect::<Vec<_>>()
            .into_iter();
        self.look.enable(false);
        self.cursor = None;
        self.sculpt = None;
        self.brush = None;
        self.reset_actions();
        if sim.environment.follow
            && sim.walk.is_none()
            && let Some(player) = sim.player()
        {
            self.view.follow(sim.environment, player.center(), true);
        }
        self.project.simulation = sim;
        self.mode = Mode::Pause;
        self.scrubbing = true;
        self.playback = (inputs.len() > 0).then_some(Playback {
            inputs,
            expect: replay.expect,
        });
        self.state();
        Ok(())
    }

    pub fn tape_tick(&mut self, input: Controls) -> Result<(), String> {
        if let Some(recorder) = &mut self.recorder {
            recorder.record(input);
            if recorder.full() || self.project.simulation.ended() {
                self.finish_recording()?;
            }
        }
        if self.playback.as_ref().is_some_and(|p| p.inputs.len() == 0) {
            let tape = self.playback.take().unwrap();
            let failures = tape.expect.failures(&self.project.simulation);
            self.mode = Mode::Pause;
            self.pointer_target = None;
            bridge::send(
                json!({"type":"replay_end","tick":self.project.simulation.tick,
                "passed":failures.is_empty(),"failures":failures}),
            );
            self.state();
            if !failures.is_empty() {
                return Err(format!("Replay failed. {}", failures.join(", ")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scene() -> App {
        let src = SAMPLES.iter().find(|s| s.0 == "starwake").unwrap().1;
        App::new(Project::from_json(src).unwrap(), true)
    }

    #[test]
    fn replay_inspection_resumes_with_the_correct_suffix() {
        let mut app = scene();
        let (report, tape) = app.project.playtest().unwrap();
        assert_eq!(report["passed"], true);
        let duration = tape.validate().unwrap();
        let tick = duration / 2;
        let frame = app.project.inspect_frame(&tape, tick, None).unwrap();
        let rev = app.project.scene().revision();
        app.command(json!({"type":"seek_replay","replay":tape,"tick":tick,"base_revision":rev}))
            .unwrap();
        assert!(app.mode == Mode::Pause && app.scrubbing);
        let observation = app.project.observe();
        assert_eq!(observation["player"], frame["player"]);
        assert_eq!(observation["tick"], tick);
        assert!(app.seek_replay(tape.clone(), duration + 1).is_err());
        assert!(
            app.command(json!({"type":"seek_replay","replay":tape,"tick":0,"base_revision":rev+1}))
                .is_err()
        );
        assert_eq!(app.project.observe(), observation);
        let following = app.playback.as_ref().unwrap().inputs.as_slice();
        assert_eq!(following.len() as u32, duration - tick);
        assert_eq!(json!(following[0]), frame["next_input"]);
        app.mode("play").unwrap();
        assert!(!app.scrubbing);
        while let Some(playback) = app.playback.as_mut() {
            let input = playback.inputs.next().unwrap();
            app.project.simulation.step(input).unwrap();
            app.tape_tick(input).unwrap();
        }
        assert!(app.project.simulation.complete());
        assert!(app.mode == Mode::Pause);
        app.seek_replay(tape, duration).unwrap();
        assert!(app.playback.is_none());
        app.mode("stop").unwrap();
        assert!(app.mode == Mode::Edit && !app.scrubbing);
        assert_eq!(app.project.simulation.tick, 0);
    }

    #[test]
    fn replay_seek_preserves_active_recordings() {
        let mut app = scene();
        let (_, tape) = app.project.playtest().unwrap();
        app.begin_recording().unwrap();
        assert!(app.seek_replay(tape, 0).is_err());
        assert!(app.recorder.is_some());
    }
}

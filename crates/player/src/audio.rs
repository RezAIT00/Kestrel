//! Audio is opt-in. The runtime owns all decoded PCM, so the simulation and
//! automated playtest planner reuse the same lightweight event stream.
use crate::{Mode, View};
use kestrel::{
    audio::{Loop, Mixer, Output, PlayOptions, Sfx, Sound, Spatial, VoiceId},
    math::{Quat, Vec3},
    project::{ClipSource, Cue, NodeId, Project, Simulation, SoundSource, SoundTrigger, embedded},
};

const MAX_VOICES: usize = 96;

struct Source {
    id: NodeId,
    settings: SoundSource,
    clip: Sound,
    started: bool,
}
struct Playing {
    voice: VoiceId,
    follow: Option<(NodeId, SoundSource)>,
    preview: bool,
}

#[derive(Default)]
pub struct Sounds {
    mixer: Mixer,
    output: Option<Output>,
    bank: Vec<Sound>,
    sources: Vec<Source>,
    active: Vec<Playing>,
    ready: bool,
}

fn spatial(settings: SoundSource, position: Vec3, flat: bool) -> Spatial {
    let (near, far) = (settings.near, settings.far);
    if !settings.spatial {
        Spatial::None
    } else if flat {
        Spatial::Point2 {
            position: position.truncate(),
            near,
            far,
        }
    } else {
        Spatial::Point3 {
            position,
            near,
            far,
        }
    }
}
fn options(settings: SoundSource, position: Vec3, flat: bool) -> PlayOptions {
    PlayOptions {
        volume: settings.volume,
        pitch: settings.pitch,
        pan: settings.pan,
        looping: if settings.trigger == SoundTrigger::Loop {
            Loop::Full
        } else {
            Loop::Once
        },
        spatial: spatial(settings, position, flat),
        ..Default::default()
    }
}

impl Sounds {
    pub fn enabled(&self) -> bool {
        self.output.is_some()
    }
    pub fn voice_count(&self) -> usize {
        self.mixer.active_voices()
    }
    fn builtins(&mut self) -> Result<(), String> {
        if self.bank.is_empty() {
            self.bank = [Sfx::click(), Sfx::impact(), Sfx::laser()]
                .into_iter()
                .map(|s| {
                    s.render(self.mixer.sample_rate())
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<_, _>>()?;
        }
        Ok(())
    }
    pub fn enable(&mut self, on: bool) -> Result<(), String> {
        if !on {
            self.output = None;
            self.reset();
            self.mixer = Mixer::default();
        } else if !self.enabled() {
            self.builtins()?;
            self.output = Some(Output::open(self.mixer.sample_rate()).map_err(|e| e.to_string())?);
        }
        Ok(())
    }
    pub fn reset(&mut self) {
        self.mixer.stop_all();
        self.active.clear();
        self.sources.clear();
        self.ready = false;
    }
    pub fn prepare(&mut self, project: &Project) -> Result<(), String> {
        if self.ready {
            return Ok(());
        }
        self.builtins()?;
        self.sources.clear();
        for &(id, settings) in &project.simulation.sounds {
            let clip = match settings.clip {
                ClipSource::Click => self.bank[0].clone(),
                ClipSource::Impact => self.bank[1].clone(),
                ClipSource::Laser => self.bank[2].clone(),
                ClipSource::Wav => {
                    embedded::decode_wave(project.scene().node(id).ok_or("missing audio source")?)?
                }
            };
            self.sources.push(Source {
                id,
                settings,
                clip,
                started: false,
            });
        }
        self.ready = true;
        Ok(())
    }
    pub fn preview(&mut self, p: &Project, id: NodeId) -> Result<(), String> {
        if !p.simulation.sounds.iter().any(|s| s.0 == id) {
            return Err("Select an audio source".into());
        }
        self.enable(true)?;
        self.prepare(p)?;
        self.active.retain(|v| {
            if v.preview {
                self.mixer.stop(v.voice);
            }
            !v.preview
        });
        let source = self
            .sources
            .iter()
            .find(|s| s.id == id)
            .ok_or("missing source")?;
        let mut opts = options(source.settings, Vec3::ZERO, true);
        opts.spatial = Spatial::None;
        opts.looping = Loop::Once;
        let voice = self
            .mixer
            .play_with(&source.clip, opts)
            .map_err(|e| e.to_string())?;
        self.active.push(Playing {
            voice,
            follow: None,
            preview: true,
        });
        Ok(())
    }
    pub fn cue(&mut self, sim: &Simulation, owner: Option<NodeId>, cue: Cue) -> Result<(), String> {
        let (trigger, position, fallback) = match cue {
            Cue::Pickup(p) => (SoundTrigger::Pickup, Some(p), 0),
            Cue::Hurt(p) => (SoundTrigger::Hurt, Some(p), 1),
            Cue::Ping(p) => (SoundTrigger::Ping, Some(p), 0),
            Cue::Enter(_) | Cue::Leave(_) => return Ok(()),
            Cue::Activate(p) => (SoundTrigger::Activate, Some(p), 0),
            Cue::Failed => (SoundTrigger::Failed, None, 1),
            Cue::Complete => (SoundTrigger::Complete, None, 2),
        };
        let mut matched = false;
        for s in &self.sources {
            let c = s.settings;
            if c.trigger != trigger
                || !c.enabled
                || (c.own_events && owner.is_some() && owner != Some(s.id))
            {
                continue;
            }
            let Some(node) = sim.object(s.id) else {
                continue;
            };
            // A collected pickup becomes invisible on the same tick as its cue.
            if !node.visible && owner != Some(s.id) {
                continue;
            }
            let opts = options(
                c,
                position.unwrap_or_else(|| node.center()),
                sim.environment.is_2d(),
            );
            if self.mixer.active_voices() >= MAX_VOICES {
                return Ok(());
            }
            let voice = self
                .mixer
                .play_with(&s.clip, opts)
                .map_err(|e| e.to_string())?;
            self.active.push(Playing {
                voice,
                follow: None,
                preview: false,
            });
            matched = true;
        }
        if !matched && self.mixer.active_voices() < MAX_VOICES {
            let voice = self.mixer.play(&self.bank[fallback]);
            self.active.push(Playing {
                voice,
                follow: None,
                preview: false,
            });
        }
        Ok(())
    }
    fn sync(&mut self, sim: &Simulation, view: View, mode: Mode) -> Result<(), String> {
        let listener = sim.player().map_or(view.target, |o| o.center());
        if view.flat {
            self.mixer.set_listener_2d(listener.truncate(), 0.)
        } else {
            let rotation = Quat::from_mat4(&view.camera3d().view().inverse()).normalize();
            self.mixer.set_listener_3d(listener, rotation)
        }
        .map_err(|e| e.to_string())?;
        if mode == Mode::Play {
            for s in &mut self.sources {
                let c = s.settings;
                if !c.enabled
                    || s.started
                    || !matches!(c.trigger, SoundTrigger::Start | SoundTrigger::Loop)
                {
                    continue;
                }
                let Some(o) = sim.object(s.id).filter(|o| o.visible) else {
                    continue;
                };
                if self.mixer.active_voices() >= MAX_VOICES {
                    break;
                }
                let voice = self
                    .mixer
                    .play_with(&s.clip, options(c, o.center(), view.flat))
                    .map_err(|e| e.to_string())?;
                s.started = true;
                self.active.push(Playing {
                    voice,
                    follow: Some((s.id, c)),
                    preview: false,
                });
            }
        }
        self.active.retain(|v| self.mixer.voice(v.voice).is_some());
        for a in &self.active {
            let Some(voice) = self.mixer.voice_mut(a.voice) else {
                continue;
            };
            let mut pause = mode != Mode::Play && !a.preview;
            if let Some((id, c)) = a.follow
                && let Some(o) = sim.object(id)
            {
                pause |= !o.visible;
                voice
                    .set_spatial(spatial(c, o.center(), view.flat))
                    .map_err(|e| e.to_string())?;
            }
            voice.set_paused(pause);
        }
        Ok(())
    }
    pub fn pump(&mut self, p: &Project, view: View, mode: Mode) -> Result<(), String> {
        if self.enabled() {
            self.prepare(p)?;
            self.sync(&p.simulation, view, mode)?;
            if let Some(out) = &mut self.output {
                out.pump(&mut self.mixer).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel::math::Vec2;
    use kestrel::project::Controls;
    #[test]
    fn positioned_loop_pans_then_freezes_and_stops_without_a_device() {
        let p=Project::from_json(r#"{"version":1,"name":"Sound","nodes":[{"id":1,"components":{"world":{"mode":"2d"}}},
        {"id":2,"translation":[3,0,0],"components":{"audio":{"trigger":"loop","spatial":true,"near":1,"far":20}}}]}"#).unwrap();
        let v = View::new(p.simulation.environment, Vec2::splat(512.));
        let mut s = Sounds::default();
        s.prepare(&p).unwrap();
        s.sync(&p.simulation, v, Mode::Edit).unwrap();
        assert_eq!(s.voice_count(), 0);
        s.sync(&p.simulation, v, Mode::Play).unwrap();
        s.sync(&p.simulation, v, Mode::Play).unwrap();
        assert_eq!(s.voice_count(), 1);
        let mut pcm = vec![0.; 8192];
        s.mixer.mix(&mut pcm);
        let (left, right) = pcm
            .chunks_exact(2)
            .fold((0., 0.), |(l, r), v| (l + v[0].abs(), r + v[1].abs()));
        assert!(right > 0. && right > left * 3.);
        s.sync(&p.simulation, v, Mode::Pause).unwrap();
        s.mixer.mix(&mut pcm);
        assert!(pcm.iter().all(|s| *s == 0.));
        s.reset();
        assert_eq!(s.voice_count(), 0);
    }
    #[test]
    fn local_sound_on_collected_node_overrides_default_and_limits_polyphony() {
        let mut p=Project::from_json(r#"{"version":1,"name":"Local","nodes":[
        {"id":1,"components":{"player":{}}},{"id":2,"components":{"pickup":{},"audio":{"clip":"laser","trigger":"pickup","volume":0.27,"own_events":true}}}]}"#).unwrap();
        let mut s = Sounds::default();
        s.prepare(&p).unwrap();
        p.simulation.step(Controls::default()).unwrap();
        let (id, cue) = p.simulation.events().next().unwrap();
        assert_eq!(id, Some(2));
        s.cue(&p.simulation, id, cue).unwrap();
        assert_eq!(s.voice_count(), 1);
        assert_eq!(s.mixer.voice(s.active[0].voice).unwrap().volume(), 0.27);
        for _ in 0..200 {
            s.cue(&p.simulation, id, cue).unwrap();
        }
        assert_eq!(s.voice_count(), MAX_VOICES);
    }
}

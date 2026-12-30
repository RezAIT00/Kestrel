use super::*;
use kestrel::{
    particles::{Transform, presets},
    project::{Cue, DT},
};
use serde_json::json;

#[derive(Default)]
pub struct Statistics {
    seconds: f32,
    frames: u64,
    total: u64,
    ms: Vec<f32>,
    metrics: kestrel::RenderMetrics,
    last_faults: usize,
    idle: f32,
    retained: u64,
}
impl Statistics {
    /// The browser compositor can keep its last frame until an interaction.
    /// Refresh static views periodically, and animate preview particles at 12 Hz.
    fn redraw(&mut self, dt: f32, changed: bool, particles: bool) -> bool {
        self.idle += dt;
        if changed || self.idle >= if particles { 1. / 12. } else { 1. } {
            self.idle = 0.;
            true
        } else {
            false
        }
    }
}
impl App {
    pub fn start_policy(&mut self, file: kestrel::project::PolicyFile) -> Result<(), String> {
        if self.recorder.is_some() || self.playback.is_some() {
            return Err("Finish recording or playback before starting a policy".into());
        }
        let model = kestrel::project::Controller::load(file).map_err(|e| e.to_string())?;
        model
            .check(&self.project.simulation)
            .map_err(|e| e.to_string())?;
        self.mode("reset")?;
        self.policy = Some(model);
        self.state();
        Ok(())
    }
    pub(crate) fn notify(&mut self, s: String) {
        if self.notifications.last() == Some(&s) {
            return;
        }
        eprintln!("Kestrel: {s}");
        bridge::send(json!({"type":"error","message":s}));
        if self.notifications.len() >= 12 {
            self.notifications.remove(0);
        }
        self.notifications.push(s);
    }
    pub fn plan_route(&mut self) -> Result<(), String> {
        self.campaign_auto = false;
        if self.playback.is_some() {
            return Err("Stop playback before planning a new route".into());
        }
        if self.plan.is_some() || self.platform_plan.is_some() || self.policy.is_some() {
            self.plan = None;
            self.platform_plan = None;
            self.policy = None;
            self.pointer_target = None;
            self.state();
            return Ok(());
        }
        if self.project.simulation.ended() {
            self.project.reset().map_err(|e| e.to_string())?;
        }
        if self.project.simulation.platform.is_some() {
            self.platform_plan = Some(
                self.project
                    .simulation
                    .platform_plan()
                    .map_err(|e| e.to_string())?
                    .into_iter(),
            );
            self.pointer_target = None;
            return self.mode("play");
        }
        self.plan = Some(
            kestrel::project::Navigator::new(&self.project.simulation)
                .map_err(|e| e.to_string())?,
        );
        self.pointer_target = None;
        self.mode("play")
    }
    fn play_step(&mut self, e: &Engine) -> Result<(), String> {
        self.advance_autoplay()?;
        if self.sound.enabled() {
            self.sound.prepare(&self.project)?;
        }
        let pad = self.pad();
        let (mut axis, mut action) = self.view.movement(e, pad);
        let (look, jump) = if let Some(w) = self.project.simulation.walk {
            let (look, jump) = self.look.controls(e, pad);
            axis = kestrel::math::Mat2::from_angle((w.yaw + look.x).to_radians()) * axis;
            (look, jump)
        } else {
            if !self.view.flat {
                axis = kestrel::math::Mat2::from_angle(-self.view.yaw) * axis;
            }
            (Vec2::ZERO, false)
        };
        if axis.length_squared() > 1e-6
            || jump
            || look.length_squared() > 1e-6
            || (action
                && (self.plan.is_some() || self.platform_plan.is_some() || self.policy.is_some()))
        {
            self.campaign_auto = false;
            self.pointer_target = None;
            self.plan = None;
            self.platform_plan = None;
            if self.policy.take().is_some() {
                self.state();
            }
        }
        let sim = &mut self.project.simulation;
        if let Some(player) = sim.player() {
            let at = sim.environment.planar(player.center());
            if let Some(route) = &mut self.plan {
                match route.advance(sim) {
                    Ok(Some(next)) => {
                        self.pointer_target = next.target;
                        action |= next.action;
                    }
                    result => {
                        self.plan = None;
                        self.pointer_target = None;
                        result.map_err(|e| e.to_string())?;
                    }
                }
            } else if self.pointer_target.is_some_and(|p| p.distance(at) < 0.044) {
                self.pointer_target = None;
            }
        }
        let live = Controls {
            axis,
            action,
            target: self.pointer_target,
            look,
            jump,
        };
        let input = if let Some(controller) = &self.policy {
            controller.decide(sim).map_err(|e| e.to_string())?.0
        } else {
            self.playback
                .as_mut()
                .and_then(|t| t.inputs.next())
                .or_else(|| self.platform_plan.as_mut().and_then(Iterator::next))
                .unwrap_or(live)
        };
        if self.platform_plan.as_ref().is_some_and(|p| p.len() == 0) {
            self.platform_plan = None;
        }
        sim.step(input).map_err(|e| e.to_string())?;
        for (i, (owner, cue)) in sim.events().enumerate() {
            if i >= 24 && !matches!(cue, Cue::Complete | Cue::Failed) {
                continue;
            }
            if self.sound.enabled() {
                self.sound.cue(sim, owner, cue)?;
            }
            if let Cue::Pickup(p) | Cue::Hurt(p) | Cue::Activate(p) = cue
                && let Some(pos) = self.view.screen(p)
                && self.sparks.len() < 16
            {
                let mut fx =
                    Emitter::new(presets::sparks_2d(), sim.tick).map_err(|e| e.to_string())?;
                fx.set_transform(Transform::from_2d(pos, 0.))
                    .map_err(|e| e.to_string())?;
                self.sparks.push(fx);
            }
            if matches!(cue, Cue::Complete | Cue::Failed) {
                self.plan = None;
                self.platform_plan = None;
                self.policy = None;
                self.pointer_target = None;
                bridge::send(
                    json!({"type":if sim.failed() {"failed"} else {"complete"},"score":sim.score,"tick":sim.tick}),
                );
            }
        }
        if sim.environment.follow
            && sim.walk.is_none()
            && let Some(player) = sim.player()
        {
            self.view
                .follow(sim.environment, player.center(), sim.tick == 1);
        }
        for s in &mut self.sparks {
            s.update(DT).map_err(|e| e.to_string())?;
        }
        self.sparks.retain(|s| !s.is_finished());
        let finished = sim.complete() && sim.end_tick() == Some(sim.tick);
        self.tape_tick(input)?;
        if finished && let Some(c) = &mut self.campaign {
            c.finish(&self.project.simulation);
            bridge::send(json!({"type":"level_complete","campaign":c.status()}));
            self.save_progress();
        }
        Ok(())
    }

    fn input_frame(&mut self, e: &mut Engine) -> Result<(), String> {
        let i = &e.input;
        let active = self.mode == Mode::Play;
        let walking = self.project.simulation.walk.is_some() && self.mode != Mode::Edit;
        if i.pressed(Key::Escape) {
            if self.look.locked {
                self.look.release();
            } else if self.sculpt.is_some() {
                self.sculpt = None;
                self.state();
            } else if self.brush.is_some() {
                self.brush = None;
                self.state();
            } else if self.drag.is_some() {
                self.drag = None;
            } else if self.editor && self.mode != Mode::Edit {
                self.mode("stop")?;
            } else if !cfg!(target_arch = "wasm32") {
                if self.close_requested(e) {
                    e.quit();
                }
            } else if !self.editor {
                self.mode(if active { "pause" } else { "play" })?;
            }
            return Ok(());
        }
        if i.pressed(Key::M) {
            self.command(json!({"type":"toggle","name":"sound"}))?;
        }
        if i.pressed(Key::F1) {
            self.hud ^= true;
            self.state();
        }
        let sim = &self.project.simulation;
        let campaign_ready = self.campaign.is_some()
            && self.mode != Mode::Edit
            && (sim.complete() || !sim.has_goal() && !sim.failed());
        if campaign_ready
            && (i.pressed(Key::Enter)
                || i.pressed(kestrel::input::Button::Gamepad(
                    0,
                    kestrel::input::GamepadButton::Start,
                )))
        {
            return self.next_or_restart();
        }
        if campaign_ready
            && !sim.has_goal()
            && self.player_overlay()
            && let Some(point) =
                View::touch(e).or_else(|| i.pressed(MouseButton::Left).then(|| i.mouse_position()))
            && (point - vec2(85., render::chapter_top(sim) + 20.5))
                .abs()
                .cmple(vec2(68., 21.))
                .all()
        {
            return self.next_or_restart();
        }
        if i.pressed(Key::Space) && (!walking || !active) || walking && i.pressed(Key::Enter) {
            self.mode(if active { "pause" } else { "play" })?;
        }
        if i.pressed(Key::R) && self.mode != Mode::Edit {
            if self.campaign.is_some() && (i.down(Key::LeftShift) || i.down(Key::RightShift)) {
                return self.change_level(true);
            }
            self.mode("reset")?;
        }
        if i.pressed(Key::P) {
            self.plan_route()?;
        }
        let complete = self.project.simulation.ended();
        if !self.editor
            && (complete || self.mode == Mode::Pause)
            && let Some(point) =
                View::touch(e).or_else(|| i.pressed(MouseButton::Left).then(|| i.mouse_position()))
            && (point - self.view.size * 0.5)
                .abs()
                .cmple(vec2(198., 55.))
                .all()
        {
            if campaign_ready && complete {
                return self.next_or_restart();
            }
            self.mode(if complete { "reset" } else { "play" })?;
            return Ok(());
        }
        if walking {
            self.look.update(e);
            return Ok(());
        }
        let delta = i.mouse_delta();
        if i.down(MouseButton::Right) || i.down(Key::LeftAlt) && i.down(MouseButton::Left) {
            if self.view.flat {
                self.view.pan(delta);
            } else {
                self.view.orbit(delta);
            }
        } else if i.down(MouseButton::Middle) {
            self.view.pan(delta);
        }
        let wheel = i.wheel().y;
        if wheel != 0. {
            let factor = if wheel.abs() <= 4. { 0.12 } else { 0.00125 };
            self.view.zoom((-wheel * factor).clamp(-0.72, 0.72).exp());
        }
        if self.editor && self.mode != Mode::Play && !self.scrubbing {
            self.edit_input(e)?;
        } else if self.mode == Mode::Play && self.playback.is_none() {
            let mouse = if i.down(MouseButton::Left) || i.pressed(MouseButton::Left) {
                Some(i.mouse_position())
            } else {
                View::touch(e)
                    .filter(|&position| self.pad().is_none_or(|pad| !pad.captures(position)))
            };
            if let Some(mouse) = mouse {
                self.campaign_auto = false;
                self.plan = None;
                self.platform_plan = None;
                if self.policy.take().is_some() {
                    self.state();
                }
                self.pointer_target = self.view.ground(mouse, &self.project.simulation);
                if self.project.simulation.player().is_none()
                    && i.pressed(MouseButton::Left)
                    && let Some(id) = self
                        .painter
                        .pick(&self.project.simulation, self.view, mouse)
                {
                    let impulse = if self.view.flat {
                        vec3(0., -7., 0.)
                    } else {
                        vec3(1.2, 5.8, -0.9)
                    };
                    let _ = self.project.simulation.impulse(id, impulse);
                }
            }
        }
        Ok(())
    }
    fn metrics(&mut self, frame: Frame) {
        let stats = &mut self.stats;
        stats.seconds += frame.dt;
        stats.frames += 1;
        stats.ms.push(frame.dt * 1000.);
        if stats.seconds < 0.33 && stats.frames < 120 {
            return;
        }
        stats.ms.sort_unstable_by(f32::total_cmp);
        let p95 = stats.ms[((stats.ms.len() - 1) * 95) / 100];
        let fps = stats.frames as f32 / stats.seconds.max(0.0001);
        let m = stats.metrics;
        let rendered =
            stats.frames.saturating_sub(stats.retained) as f32 / stats.seconds.max(0.0001);
        if self.editor {
            bridge::send(json!({"type":"metrics","fps":fps.round(),"p95":p95,
                "presentations":stats.total,"retained":stats.retained,"render_fps":rendered.round(),"draws":m.draws,"triangles":m.triangles,"visible":m.visible,"culled":m.culled,
                "particles":self.effects.live_count(),"voices":self.sound.voice_count(),
                "material_maps":self.painter.imports.material_maps(),
                "script":self.selection.and_then(|id| self.project.simulation.script_snapshot(id)),
                "shadow_draws":m.shadow_draws,"shadow_triangles":m.shadow_triangles,"post_passes":m.post_passes,
                "yaw":self.view.yaw,"pitch":self.view.pitch,
                "autoplay":self.plan.is_some()||self.platform_plan.is_some()||self.policy.is_some(),
                "policy":self.policy.is_some(),"observation":self.project.observe()}));
        }
        stats.seconds = 0.;
        stats.frames = 0;
        stats.retained = 0;
        stats.ms.clear();
        let count = self.project.simulation.faults().count();
        if count != stats.last_faults {
            stats.last_faults = count;
            let messages = self
                .project
                .simulation
                .faults()
                .map(|(id, msg)| format!("Script on node {id} disabled. {msg}"))
                .collect::<Vec<_>>();
            for s in messages {
                self.notify(s);
            }
        }
    }
}
impl Game for App {
    #[cfg(not(target_arch = "wasm32"))]
    fn close_requested(&mut self, _: &mut Engine) -> bool {
        !self.editor || self.document.can_discard(&self.project)
    }
    fn start(&mut self, e: &mut Engine) {
        self.view.size = e.size;
    }
    fn fixed_update(&mut self, e: &mut Engine, _: Step) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(bench) = &mut self.benchmark {
            bench.mark(self.stats.total);
        }
        if self.max_frames.is_some_and(|n| self.stats.total >= n) {
            e.quit();
            return;
        }
        let advance_effects = self.mode != Mode::Pause || self.single_step;
        if self.mode == Mode::Play || self.single_step {
            self.single_step = false;
            if let Err(err) = self.play_step(e) {
                self.mode = Mode::Pause;
                self.notify(err);
                self.state();
            }
        }
        if advance_effects && let Err(e) = self.effects.advance(&self.project.simulation) {
            self.notify(format!("Particles. {e}"));
        }
    }
    fn update(&mut self, e: &mut Engine, frame: Frame) {
        let mut changed = self.initial || self.view.size != e.size || self.mode == Mode::Play;
        self.view.size = e.size;
        #[cfg(not(target_arch = "wasm32"))]
        if e.input.touches().len() != 0 {
            self.touch_controls = true;
        }
        for _ in 0..32 {
            let Some(cmd) = bridge::receive() else {
                break;
            };
            changed = true;
            let request = cmd.as_ref().ok().and_then(|x| x.get("request")).cloned();
            let invoke = cmd.as_ref().is_ok_and(|v| v["type"] == "invoke");
            match cmd.and_then(|v| self.command(v)) {
                Err(err) => {
                    if let Some(r) = request {
                        bridge::send(json!({"type":"rejected","request":r,"message":err}));
                    } else {
                        self.notify(err);
                    }
                }
                Ok(()) if !invoke && request.is_some() => {
                    bridge::send(json!({"type":"result","request":request,"value":true}));
                }
                _ => {}
            }
        }
        // A packaged scene is queued by the JS bootstrap before the first
        // frame. Publish only the loaded document, never the fallback sample.
        if self.initial {
            self.initial = false;
            self.state();
        }
        e.max_fps = self.frame_limit;
        #[cfg(not(target_arch = "wasm32"))]
        self.desktop_sync(frame.dt);
        let sim = &self.project.simulation;
        let focus = sim
            .player()
            .filter(|_| self.mode != Mode::Edit)
            .map(|o| o.center());
        self.view.portrait(sim.environment, focus);
        self.view.walk = if self.mode != Mode::Edit {
            sim.walk_camera()
        } else {
            None
        };
        self.look.enable(
            self.view.walk.is_some()
                && self.mode == Mode::Play
                && !sim.ended()
                && self.playback.is_none(),
        );
        if let Err(err) = self.input_frame(e) {
            self.notify(err);
        }
        if let Err(err) = self.sound.pump(&self.project, self.view, self.mode) {
            let _ = self.sound.enable(false);
            self.notify(err);
        }
        if cfg!(target_arch = "wasm32") && self.editor && self.frame_limit != 0 {
            let input = &e.input;
            changed |= self.mode == Mode::Play
                || self.drag.is_some()
                || input.mouse_delta() != Vec2::ZERO
                || input.wheel() != Vec2::ZERO
                || !input.pressed_buttons().is_empty()
                || !input.released_buttons().is_empty()
                || input.held_buttons().next().is_some()
                || input.touches().len() > 0;
            if !self
                .stats
                .redraw(frame.dt, changed, self.effects.live_count() != 0)
            {
                self.stats.retained += 1;
                e.retain_frame();
            }
        }
        self.metrics(frame);
        if self.max_frames.is_some_and(|n| self.stats.total >= n) {
            e.quit();
        }
    }
    fn draw(&mut self, e: &mut Engine, g: &mut Graphics) {
        if let Err(err) = self.paint_frame(e, g) {
            self.notify(err);
        }
        self.stats.metrics = g.metrics;
        self.stats.total += 1;
    }
    fn dropped(&mut self, _: &mut Engine, name: &str, bytes: &[u8]) {
        if let Err(err) = self.dropped_asset(name, bytes) {
            self.notify(err);
        }
    }
    fn render_error(&mut self, _: &mut Engine, message: &str) {
        self.notify(format!("Graphics error. {message}"));
    }
    fn shutdown(&mut self, _: &mut Engine) {
        self.look.release();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(bench) = self.benchmark.take() {
            bench.report(self, self.stats.total, self.stats.metrics);
            return;
        }
        if self.max_frames.is_some() {
            let m = self.stats.metrics;
            if let Some(campaign) = &self.campaign {
                println!(
                    "{}",
                    json!({"campaign":campaign.status(),"complete":self.project.simulation.complete()})
                );
            }
            println!(
                "frames={} ticks={} draws={} triangles={} shadows={} errors={}",
                self.stats.total,
                self.project.simulation.tick,
                m.draws,
                m.triangles,
                m.shadow_draws,
                self.notifications.len()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Statistics;

    #[test]
    fn idle_views_yield_and_input_redraws_immediately() {
        let mut stats = Statistics::default();
        let dt = 1. / 30.;
        assert!(stats.redraw(dt, true, false));
        assert!(!(0..15).any(|_| stats.redraw(dt, false, false)));
        assert!(stats.redraw(dt, true, false));
        assert!((0..31).any(|_| stats.redraw(dt, false, false)));
        assert!(!stats.redraw(dt, false, true));
        assert!((0..3).any(|_| stats.redraw(dt, false, true)));
        assert!((0..30).all(|_| stats.redraw(dt, true, true)));
    }
}

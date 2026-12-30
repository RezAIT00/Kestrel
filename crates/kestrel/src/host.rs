use super::{Config, Game, Runner};
#[cfg(feature = "2d")]
use crate::draw2d::{DrawList, Renderer2D};
#[cfg(feature = "3d")]
use crate::draw3d::{Camera3D, Lighting, Renderer3D};
use glam::{Vec2, Vec4};
use miniquad as mq;
use mq::RenderingBackend;

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderMetrics {
    /// Includes the 2D background and HUD, excludes the shadow pass.
    pub draws: usize,
    pub triangles: u64,
    pub shadow_draws: usize,
    pub shadow_triangles: u64,
    /// Number of screen passes included in draws.
    pub post_passes: usize,
    pub visible: usize,
    pub culled: usize,
}

/// Owned for the life of the window. Asset handles stay valid between frames.
/// Draw into background, scene and canvas in any order. They are submitted
/// in that order, following an optional shadow pass.
pub struct Graphics {
    pub backend: Box<dyn RenderingBackend>,
    pub clear: Vec4,
    pub metrics: RenderMetrics,
    #[cfg(feature = "2d")]
    pub sprites: Renderer2D,
    #[cfg(feature = "2d")]
    pub background: DrawList,
    /// Sprites composited above the 3D world, before any post-processing.
    #[cfg(feature = "2d")]
    pub world2d: DrawList,
    /// Display-space UI composited after any post-processing.
    #[cfg(feature = "2d")]
    pub canvas: DrawList,
    #[cfg(feature = "postfx")]
    pub post: crate::PostProcess,
    #[cfg(feature = "postfx")]
    processor: Option<crate::postfx::Processor>,
    #[cfg(feature = "3d")]
    pub scene: Renderer3D,
    #[cfg(feature = "3d")]
    pub lights: Lighting,
    #[cfg(feature = "3d")]
    pub camera: Camera3D,
}

type RenderResult<T> = Result<T, Box<dyn std::error::Error>>;

impl Graphics {
    #[allow(unused_mut)]
    fn new(mut backend: Box<dyn RenderingBackend>) -> RenderResult<Self> {
        Ok(Self {
            #[cfg(feature = "2d")]
            sprites: Renderer2D::new(&mut *backend)?,
            #[cfg(feature = "2d")]
            background: DrawList::new(),
            #[cfg(feature = "2d")]
            world2d: DrawList::new(),
            #[cfg(feature = "postfx")]
            post: crate::PostProcess::default(),
            #[cfg(feature = "postfx")]
            processor: None,
            #[cfg(feature = "2d")]
            canvas: DrawList::new(),
            #[cfg(feature = "3d")]
            scene: Renderer3D::new(&mut *backend)?,
            #[cfg(feature = "3d")]
            camera: Camera3D::default(),
            #[cfg(feature = "3d")]
            lights: Lighting::default(),
            backend,
            clear: Vec4::new(0.06, 0.07, 0.085, 1.),
            metrics: RenderMetrics::default(),
        })
    }
    #[cfg(feature = "3d")]
    pub fn upload_mesh(
        &mut self,
        mesh: &crate::geometry::Mesh,
    ) -> Result<crate::draw3d::MeshId, crate::draw3d::RenderError> {
        self.scene.upload_mesh(&mut *self.backend, mesh)
    }
    /// Upload a mesh whose vertices will change, preserving its index buffer.
    #[cfg(feature = "3d")]
    pub fn upload_dynamic_mesh(
        &mut self,
        mesh: &crate::geometry::Mesh,
    ) -> Result<crate::draw3d::MeshId, crate::draw3d::RenderError> {
        self.scene.upload_dynamic_mesh(&mut *self.backend, mesh)
    }
    /// Replace all vertices of a dynamic mesh and return the new local bounds.
    #[cfg(feature = "3d")]
    pub fn update_vertices(
        &mut self,
        id: crate::draw3d::MeshId,
        vertices: &[crate::geometry::Vertex],
    ) -> Result<crate::geometry::Aabb, crate::draw3d::RenderError> {
        self.scene.update_vertices(&mut *self.backend, id, vertices)
    }
    #[cfg(feature = "2d")]
    pub fn upload_sprite(
        &mut self,
        image: &crate::geometry::Image,
        filter: crate::draw2d::Filter,
    ) -> Result<crate::draw2d::TextureId, crate::draw2d::DrawError> {
        self.sprites.upload(&mut *self.backend, image, filter)
    }
    fn prepare(&mut self, _size: Vec2) {
        #[cfg(feature = "2d")]
        {
            self.background.clear();
            self.world2d.clear();
            self.canvas.clear();
        }
        #[cfg(feature = "3d")]
        {
            self.camera.aspect = _size.x / _size.y;
            self.scene.clear();
        }
    }
    fn submit(&mut self, size: Vec2) -> RenderResult<()> {
        #[cfg(feature = "3d")]
        self.scene
            .render_shadows(&mut *self.backend, &self.lights)?;
        let [r, g, b, a] = self.clear.to_array();
        #[cfg(feature = "postfx")]
        let target = if self.post.active() {
            if !self.post.valid() {
                return Err("invalid post-processing parameters".into());
            }
            if self.processor.is_none() {
                self.processor = Some(crate::postfx::Processor::new(&mut *self.backend)?);
            }
            Some(self.processor.as_mut().unwrap().prepare(
                &mut *self.backend,
                size.as_uvec2().to_array(),
                self.post.bloom > 0.,
            ))
        } else {
            if let Some(processor) = &mut self.processor {
                processor.clear_targets(&mut *self.backend);
            }
            None
        };
        #[cfg(not(feature = "postfx"))]
        let target = None;
        self.backend
            .begin_pass(target, mq::PassAction::clear_color(r, g, b, a));
        let result = self.main_pass(size);
        #[cfg(feature = "postfx")]
        if target.is_some() && result.is_ok() {
            self.backend.end_render_pass();
            let passes = self
                .processor
                .as_ref()
                .unwrap()
                .finish(&mut *self.backend, self.post);
            self.metrics.post_passes = passes;
            self.metrics.draws += passes;
            self.metrics.triangles += passes as u64;
        }
        let result = result.and_then(|_| self.overlays(size));
        self.backend.end_render_pass();
        self.backend.commit_frame();
        result
    }
    fn main_pass(&mut self, _size: Vec2) -> RenderResult<()> {
        self.metrics = RenderMetrics::default();
        #[cfg(feature = "2d")]
        if !self.background.is_empty() {
            let stats = self
                .sprites
                .draw(&mut *self.backend, &self.background, _size)?;
            self.metrics.draws += stats.draw_calls;
            self.metrics.triangles += stats.triangles as u64;
        }
        #[cfg(feature = "3d")]
        {
            let stats = self
                .scene
                .render(&mut *self.backend, &self.camera, &self.lights)?;
            self.metrics.draws += stats.draw_calls;
            self.metrics.triangles += stats.triangles;
            self.metrics.shadow_draws = stats.shadow_draw_calls;
            self.metrics.shadow_triangles = stats.shadow_triangles;
            self.metrics.visible = stats.visible;
            self.metrics.culled = stats.culled;
        }
        #[cfg(feature = "2d")]
        if !self.world2d.is_empty() {
            let stats = self
                .sprites
                .draw(&mut *self.backend, &self.world2d, _size)?;
            self.metrics.draws += stats.draw_calls;
            self.metrics.triangles += stats.triangles as u64;
        }
        Ok(())
    }
    fn overlays(&mut self, _size: Vec2) -> RenderResult<()> {
        #[cfg(feature = "2d")]
        if !self.canvas.is_empty() {
            let stats = self.sprites.draw(&mut *self.backend, &self.canvas, _size)?;
            self.metrics.draws += stats.draw_calls;
            self.metrics.triangles += stats.triangles as u64;
        }
        Ok(())
    }
    fn destroy(self) {
        #[cfg(any(feature = "2d", feature = "3d"))]
        let mut backend = self.backend;
        #[cfg(feature = "postfx")]
        if let Some(processor) = self.processor {
            processor.destroy(&mut *backend);
        }
        #[cfg(feature = "2d")]
        self.sprites.destroy(&mut *backend);
        #[cfg(feature = "3d")]
        self.scene.destroy(&mut *backend);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn seconds() -> f64 {
    use std::{sync::OnceLock, time::Instant};
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}
#[cfg(target_arch = "wasm32")]
fn seconds() -> f64 {
    mq::date::now()
}

struct Host<G: Game> {
    runner: Runner<G>,
    graphics: Option<Graphics>,
    last: f64,
    interval: Option<f64>,
    pacer: Pacer,
    skip_draw: bool,
    previous_error: String,
}

/// Step deadlines by the desired interval, allowing for jitter between
/// refreshes. A long stall resets the deadline instead of issuing a burst.
#[derive(Default)]
struct Pacer {
    fps: u32,
    next: f64,
}
impl Pacer {
    fn delay(&mut self, now: f64, fps: u32) -> f64 {
        if fps != self.fps || fps == 0 {
            self.fps = fps;
            self.next = now;
        }
        (self.next - now).max(0.)
    }
    fn presented(&mut self, now: f64) {
        if self.fps > 0 {
            let period = 1. / f64::from(self.fps);
            if now - self.next >= period {
                self.next = now;
            }
            self.next += period;
        }
    }
}

impl<G: Game> Drop for Host<G> {
    fn drop(&mut self) {
        self.runner.shutdown();
        if let Some(g) = self.graphics.take() {
            g.destroy();
        }
    }
}

fn dimensions() -> Vec2 {
    let (x, y) = mq::window::screen_size();
    Vec2::new(x, y).max(Vec2::ONE)
}

impl<G: Game> mq::EventHandler for Host<G> {
    fn quit_requested_event(&mut self) {
        if !self.runner.game.close_requested(&mut self.runner.engine) {
            mq::window::cancel_quit();
        }
    }
    fn update(&mut self) {
        let now = seconds();
        let delay = self.pacer.delay(now, self.runner.engine.max_fps);
        #[cfg(target_arch = "wasm32")]
        if delay > 0.0005 {
            self.skip_draw = true;
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let now = if delay > 0. {
            std::thread::sleep(std::time::Duration::from_secs_f64(delay));
            seconds()
        } else {
            now
        };
        self.pacer.presented(now);
        self.skip_draw = false;
        let dt = self.interval.unwrap_or(now - self.last);
        self.last = now;
        self.runner.engine.size = dimensions();
        self.runner.engine.input.poll_gamepads();
        self.runner.advance(dt);
        if self.runner.engine.quitting() {
            self.runner.shutdown();
            mq::window::quit();
        }
    }
    fn draw(&mut self) {
        if self.skip_draw || self.runner.engine.quitting() || !self.runner.engine.draw_requested() {
            return;
        }
        let Some(g) = self.graphics.as_mut() else {
            return;
        };
        let size = dimensions();
        self.runner.engine.size = size;
        g.prepare(size);
        self.runner.game.draw(&mut self.runner.engine, g);
        if let Err(err) = g.submit(size) {
            let message = err.to_string();
            if self.previous_error != message {
                self.runner
                    .game
                    .render_error(&mut self.runner.engine, &message);
                self.previous_error = message;
            }
        } else {
            self.previous_error.clear();
        }
    }
    fn key_down_event(&mut self, k: mq::KeyCode, m: mq::KeyMods, r: bool) {
        self.runner.engine.input.key_down_event(k, m, r);
    }
    fn key_up_event(&mut self, k: mq::KeyCode, m: mq::KeyMods) {
        self.runner.engine.input.key_up_event(k, m);
    }
    fn char_event(&mut self, c: char, m: mq::KeyMods, r: bool) {
        self.runner.engine.input.char_event(c, m, r);
    }
    fn mouse_motion_event(&mut self, x: f32, y: f32) {
        self.runner.engine.input.mouse_motion_event(x, y);
    }
    fn mouse_wheel_event(&mut self, x: f32, y: f32) {
        self.runner.engine.input.mouse_wheel_event(x, y);
    }
    fn raw_mouse_motion(&mut self, x: f32, y: f32) {
        self.runner.engine.input.raw_mouse_motion(x, y);
    }
    fn mouse_button_down_event(&mut self, b: mq::MouseButton, x: f32, y: f32) {
        self.runner.engine.input.mouse_button_down_event(b, x, y);
    }
    fn mouse_button_up_event(&mut self, b: mq::MouseButton, x: f32, y: f32) {
        self.runner.engine.input.mouse_button_up_event(b, x, y);
    }
    fn touch_event(&mut self, p: mq::TouchPhase, id: u64, x: f32, y: f32) {
        self.runner.engine.input.touch_event(p, id, x, y);
    }
    fn window_minimized_event(&mut self) {
        self.runner.engine.input.window_minimized_event();
    }
    fn window_restored_event(&mut self) {
        self.last = seconds();
        self.pacer = Pacer::default();
        self.runner.engine.input.window_restored_event();
    }
    fn files_dropped_event(&mut self) {
        for i in 0..mq::window::dropped_file_count() {
            let path = mq::window::dropped_file_path(i);
            let name = path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("drop");
            let bytes = mq::window::dropped_file_bytes(i);
            #[cfg(not(target_arch = "wasm32"))]
            let bytes = bytes.or_else(|| {
                let p = path.as_ref()?;
                let metadata = p.metadata().ok()?;
                if !metadata.is_file() || metadata.len() > 128 * 1024 * 1024 {
                    return None;
                }
                std::fs::read(p).ok()
            });
            if let Some(bytes) = bytes {
                self.runner
                    .game
                    .dropped(&mut self.runner.engine, name, &bytes);
            }
        }
    }
}

/// Start a windowed or browser game. Use a Runner directly for headless runs.
pub fn run(config: Config, game: impl Game) {
    launch(config, Box::new(game));
}

// Keep the platform callbacks, renderer setup and fixed step driver in this
// crate. Changing one game's code only recompiles the small entry point and
// vtable. Drawing many meshes still uses statically dispatched graphics calls.
impl Game for Box<dyn Game> {
    fn start(&mut self, e: &mut crate::Engine) {
        (**self).start(e)
    }
    fn update(&mut self, e: &mut crate::Engine, f: crate::Frame) {
        (**self).update(e, f)
    }
    fn fixed_update(&mut self, e: &mut crate::Engine, s: crate::Step) {
        (**self).fixed_update(e, s)
    }
    fn draw(&mut self, e: &mut crate::Engine, g: &mut Graphics) {
        (**self).draw(e, g)
    }
    fn dropped(&mut self, e: &mut crate::Engine, name: &str, data: &[u8]) {
        (**self).dropped(e, name, data)
    }
    fn close_requested(&mut self, e: &mut crate::Engine) -> bool {
        (**self).close_requested(e)
    }
    fn render_error(&mut self, e: &mut crate::Engine, msg: &str) {
        (**self).render_error(e, msg)
    }
    fn shutdown(&mut self, e: &mut crate::Engine) {
        (**self).shutdown(e)
    }
}

fn launch(config: Config, game: Box<dyn Game>) {
    let conf = mq::conf::Conf {
        window_title: config.title.clone(),
        window_width: config.width.clamp(1, 32768) as i32,
        window_height: config.height.clamp(1, 32768) as i32,
        window_resizable: config.resizable,
        high_dpi: config.high_dpi,
        fullscreen: config.fullscreen,
        sample_count: match config.samples {
            2 => 2,
            4 => 4,
            8 => 8,
            _ => 1,
        },
        icon: None,
        platform: mq::conf::Platform {
            swap_interval: Some(i32::from(config.vsync)),
            ..Default::default()
        },
    };
    mq::start(conf, move || {
        let g = Graphics::new(mq::window::new_rendering_backend())
            .expect("Kestrel graphics initialization failed");
        let size = dimensions();
        let mut actual = config;
        actual.width = size.x as u32;
        actual.height = size.y as u32;
        let runner = Runner::new(&actual, game);
        Box::new(Host {
            interval: actual.lockstep.then(|| runner.engine.clock.interval()),
            pacer: Pacer::default(),
            skip_draw: false,
            runner,
            graphics: Some(g),
            last: seconds(),
            previous_error: String::new(),
        })
    });
}

#[cfg(test)]
mod pacing {
    use super::Pacer;
    #[test]
    fn caps_presentation_while_retaining_fixed_simulation_time() {
        for refresh in [60, 90, 120, 144] {
            let mut pacer = Pacer::default();
            let mut clock = crate::Clock::new(60, 8);
            let mut frames = 0;
            let mut ticks = 0;
            let mut last = 0.;
            for frame in 0..=refresh * 2 {
                let now = f64::from(frame) / f64::from(refresh);
                if pacer.delay(now, 30) > 0.0005 {
                    continue;
                }
                pacer.presented(now);
                frames += 1;
                ticks += clock.advance(now - last).steps;
                last = now;
            }
            assert_eq!(frames, 61);
            assert_eq!(ticks, 120);
        }
    }
    #[test]
    fn stall_and_rate_changes_do_not_cause_catchup_bursts() {
        let mut p = Pacer::default();
        assert_eq!(p.delay(0., 30), 0.);
        p.presented(0.);
        assert!(p.delay(0.01, 30) > 0.02);
        assert_eq!(p.delay(1., 30), 0.);
        p.presented(1.);
        assert!(p.delay(1.01, 30) > 0.02);
        assert_eq!(p.delay(1.01, 60), 0.);
        p.presented(1.01);
        assert_eq!(p.delay(1.011, 0), 0.);
    }
}

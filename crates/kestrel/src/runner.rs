use crate::{
    Clock, Frame, Rng, Step,
    ecs::{Schedule, World},
    input::Input,
};
use glam::Vec2;

/// Host and simulation configuration. Dimensions are logical pixels.
#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub resizable: bool,
    pub fullscreen: bool,
    pub high_dpi: bool,
    pub samples: u8,
    pub vsync: bool,
    /// Optional presentation cap in frames per second. Zero uses the display
    /// or driver's normal timing. Simulation ticks still use `tick_hz`.
    pub max_fps: u32,
    /// Advance the window host by exactly one tick interval per frame.
    /// Useful for repeatable capture and benchmarking independent of the refresh rate.
    pub lockstep: bool,
    pub tick_hz: u32,
    pub max_steps: u32,
    pub seed: u64,
}
impl Config {
    pub fn new(title: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            ..Self::default()
        }
    }
}
impl Default for Config {
    fn default() -> Self {
        Self {
            title: "Kestrel".to_owned(),
            width: 1280,
            height: 720,
            resizable: true,
            fullscreen: false,
            high_dpi: false,
            samples: 1,
            vsync: true,
            max_fps: 0,
            lockstep: false,
            tick_hz: 60,
            max_steps: 8,
            seed: 1,
        }
    }
}

/// A reusable bundle of resources, bindings and scheduled systems.
pub trait Plugin {
    fn install(self, engine: &mut Engine);
}
impl<F: FnOnce(&mut Engine)> Plugin for F {
    fn install(self, engine: &mut Engine) {
        self(engine);
    }
}

pub struct Engine {
    pub world: World,
    /// Systems run once per simulation tick, after Game::fixed_update.
    /// The current Step is also available as an ECS resource.
    pub fixed: Schedule,
    /// Systems run once per presentation update, after Game::update.
    pub presentation: Schedule,
    /// Immediate input for UI and camera interaction.
    pub input: Input,
    /// Independently sampled at each fixed tick. Edges are delivered once,
    /// even if a display frame runs zero or multiple simulation ticks.
    pub fixed_input: Input,
    pub clock: Clock,
    pub frame: Frame,
    pub rng: Rng,
    pub size: Vec2,
    /// The window host reads this before each frame. Headless runners ignore it.
    pub max_fps: u32,
    quit: bool,
    draw_requested: bool,
    input_backlog: usize,
}

impl Engine {
    pub fn new(config: &Config) -> Self {
        Self {
            world: World::new(),
            fixed: Schedule::new(),
            presentation: Schedule::new(),
            input: Input::new(),
            fixed_input: Input::new(),
            clock: Clock::new(config.tick_hz, config.max_steps),
            rng: Rng::new(config.seed),
            size: Vec2::new(config.width.max(1) as f32, config.height.max(1) as f32),
            max_fps: config.max_fps,
            frame: Frame::default(),
            quit: false,
            draw_requested: true,
            input_backlog: 0,
        }
    }
    pub fn install(&mut self, plugin: impl Plugin) -> &mut Self {
        plugin.install(self);
        self
    }
    pub fn quit(&mut self) {
        self.quit = true;
    }
    pub fn quitting(&self) -> bool {
        self.quit
    }
    /// Skip rendering this presentation only, without delaying input, fixed
    /// ticks or update systems. Call from Game::update for an unchanged view.
    /// Use only on hosts that can retain the previous image, such as WebGL.
    pub fn retain_frame(&mut self) {
        self.draw_requested = false;
    }
    /// Whether the window host should draw the current presentation.
    pub fn draw_requested(&self) -> bool {
        self.draw_requested
    }
    pub fn aspect(&self) -> f32 {
        self.size.x / self.size.y.max(1.)
    }
    pub fn bind(&mut self, name: &str, binding: impl Into<crate::input::Binding>) -> &mut Self {
        let b = binding.into();
        self.input.bind(name, b.clone());
        self.fixed_input.bind(name, b);
        self
    }

    fn sample_input(&mut self) {
        self.input.advance(self.frame.dt);
        let events = self.input.frame().events();
        for &event in events {
            self.fixed_input.push(event);
        }
        self.input_backlog = self.input_backlog.saturating_add(events.len());
        // Do not buffer gameplay presses from a pause menu. Also cap the
        // event count if a time scale is extremely close to zero.
        if self.frame.steps == 0
            && (self.clock.paused() || self.clock.speed() == 0. || self.input_backlog > 8192)
        {
            self.fixed_input.advance(0.);
            self.fixed_input.clear_buffer();
            self.input_backlog = 0;
        }
    }
}
impl Default for Engine {
    fn default() -> Self {
        Self::new(&Config::default())
    }
}

/// Implement only the callbacks that matter to your game. Tick and frame
/// methods run with the same ordering in the native, web and headless hosts.
pub trait Game: 'static {
    fn start(&mut self, _engine: &mut Engine) {}
    fn fixed_update(&mut self, _engine: &mut Engine, _step: Step) {}
    fn update(&mut self, _engine: &mut Engine, _frame: Frame) {}
    #[cfg(feature = "window")]
    fn draw(&mut self, _engine: &mut Engine, _graphics: &mut crate::Graphics) {}
    /// A new submission error. Consecutive repeats are coalesced by the host.
    #[cfg(feature = "window")]
    fn render_error(&mut self, _engine: &mut Engine, message: &str) {
        eprintln!("Kestrel graphics error: {message}");
    }
    /// File drops are delivered as bytes and a display name on both hosts.
    fn dropped(&mut self, _engine: &mut Engine, _name: &str, _bytes: &[u8]) {}
    /// Return false to defer a native window close request. Explicit
    /// Engine::quit calls remain unconditional.
    fn close_requested(&mut self, _engine: &mut Engine) -> bool {
        true
    }
    fn shutdown(&mut self, _engine: &mut Engine) {}
}

pub struct Runner<G: Game> {
    pub engine: Engine,
    pub game: G,
    stopped: bool,
}

impl<G: Game> Runner<G> {
    pub fn new(config: &Config, mut game: G) -> Self {
        let mut engine = Engine::new(config);
        game.start(&mut engine);
        Self {
            engine,
            game,
            stopped: false,
        }
    }
    /// Submit one display frame. Headless callers supply elapsed seconds,
    /// and can push deterministic events into engine.input first.
    pub fn advance(&mut self, dt: f64) -> Frame {
        let e = &mut self.engine;
        if self.stopped || e.quit {
            return e.frame;
        }
        let frame = e.clock.advance(dt);
        e.frame = frame;
        e.draw_requested = true;
        e.sample_input();
        for _ in 0..frame.steps {
            let step = e.clock.next_step();
            e.fixed_input.advance(step.dt);
            e.input_backlog = 0;
            e.world.insert_resource(step);
            self.game.fixed_update(e, step);
            if !e.fixed.is_empty() {
                e.fixed.run(&mut e.world);
            }
            if e.quit {
                break;
            }
        }
        e.world.insert_resource(frame);
        self.game.update(e, frame);
        if !e.presentation.is_empty() {
            e.presentation.run(&mut e.world);
        }
        frame
    }
    pub fn shutdown(&mut self) {
        if !self.stopped {
            self.stopped = true;
            self.game.shutdown(&mut self.engine);
        }
    }
}

impl<G: Game> Drop for Runner<G> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ecs::Stage,
        input::{Event, Key},
    };
    #[derive(Default)]
    struct Probe {
        presses: u32,
        releases: u32,
        shutdowns: u32,
    }
    impl Game for Probe {
        fn start(&mut self, e: &mut Engine) {
            e.bind("jump", Key::Space);
            e.install(|e: &mut Engine| {
                e.world.insert_resource(0u64);
                e.fixed.add_system(Stage::Update, |w, _| {
                    *w.resource_mut::<u64>().unwrap() += 1;
                    assert_eq!(
                        w.resource::<Step>().unwrap().tick,
                        *w.resource::<u64>().unwrap()
                    );
                });
            });
        }
        fn fixed_update(&mut self, e: &mut Engine, _: Step) {
            self.presses += u32::from(e.fixed_input.action("jump").pressed);
            self.releases += u32::from(e.fixed_input.released(Key::Space));
        }
        fn shutdown(&mut self, _: &mut Engine) {
            self.shutdowns += 1;
        }
    }
    #[test]
    fn edges_and_systems_on_variable_frames() {
        let mut r = Runner::new(&Config::default(), Probe::default());
        r.engine.input.push(Event::press(Key::Space));
        r.advance(0.001);
        assert!(r.engine.input.pressed(Key::Space));
        r.engine.input.push(Event::release(Key::Space));
        r.advance(0.002);
        assert_eq!(r.game.presses, 0);
        r.advance(0.1);
        assert_eq!((r.game.presses, r.game.releases), (1, 1));
        assert_eq!(r.engine.world.resource::<u64>(), Some(&6));
        r.shutdown();
        r.shutdown();
        r.advance(0.1);
        assert_eq!(r.game.shutdowns, 1);
        assert_eq!(r.engine.clock.tick(), 6);
    }
    #[test]
    fn retaining_a_frame_only_skips_that_presentation() {
        struct IdleView;
        impl Game for IdleView {
            fn update(&mut self, e: &mut Engine, _: Frame) {
                if e.input.pressed(Key::Space) {
                    e.retain_frame();
                }
            }
        }
        let mut r = Runner::new(&Config::default(), IdleView);
        assert!(r.engine.draw_requested());
        r.engine.input.push(Event::press(Key::Space));
        r.advance(0.05);
        assert!(!r.engine.draw_requested());
        assert_eq!(r.engine.clock.tick(), 3);
        r.engine.input.push(Event::release(Key::Space));
        r.advance(0.05);
        assert!(r.engine.draw_requested());
        assert!(r.engine.input.released(Key::Space));
        assert_eq!(r.engine.clock.tick(), 6);
    }
    #[test]
    fn pause_does_not_replay_old_presses() {
        let mut r = Runner::new(&Config::default(), Probe::default());
        r.engine.clock.pause(true);
        r.engine.input.push(Event::press(Key::Space));
        r.advance(1.);
        r.engine.clock.single_step();
        r.advance(0.);
        assert_eq!(r.game.presses, 0);
        assert!(r.engine.fixed_input.down(Key::Space));
        assert_eq!(r.engine.clock.tick(), 1);
    }
}

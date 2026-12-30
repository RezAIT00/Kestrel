//! Arc Rally, a game and a working example of the Kestrel networking API.
#![forbid(unsafe_code)]
use controls::Layout;
use kestrel::{bridge, prelude::*};
use kestrel_arena::{client::Client, sim::*};
use serde_json::{Value, json};
use std::collections::VecDeque;

mod controls;
#[cfg(not(target_arch = "wasm32"))]
mod desktop;
mod paint;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Menu,
    Solo,
    Local,
    Online,
    Address,
}
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Solo => "solo",
            Self::Local => "local",
            Self::Online => "online",
            Self::Address => "address",
        }
    }
}

struct GameView {
    arena: Arena,
    client: Option<Client>,
    mode: Mode,
    endpoint: String,
    replace_text: bool,
    hover: Option<usize>,
    error: Option<&'static str>,
    paused: bool,
    touch: bool,
    limit: Option<u64>,
    time: f32,
    trails: VecDeque<[Vec2; 3]>,
}
impl Default for GameView {
    fn default() -> Self {
        Self {
            arena: Arena::default(),
            client: None,
            mode: Mode::Menu,
            endpoint: "ws://127.0.0.1:3791".into(),
            replace_text: true,
            hover: None,
            error: None,
            paused: false,
            touch: false,
            limit: None,
            time: 0.,
            trails: VecDeque::with_capacity(18),
        }
    }
}

impl GameView {
    fn start(&mut self, mode: Mode) {
        self.client = None;
        self.mode = mode;
        self.arena = Arena::default();
        self.error = None;
        self.replace_text = true;
        self.trails.clear();
        self.paused = false;
    }
    fn join(&mut self, endpoint: String) -> Result<(), &'static str> {
        if !endpoint.is_ascii() || endpoint.len() > 160 {
            return Err("Use a shorter ASCII address");
        }
        let client = Client::connect(&endpoint).map_err(|_| "Invalid room address")?;
        self.start(Mode::Online);
        self.endpoint = endpoint;
        self.client = Some(client);
        Ok(())
    }
    fn state(&self) -> Value {
        let a = self.arena;
        let net = self.client.as_ref();
        let position = |p: Vec2| [p.x, p.y];
        json!({"mode":self.mode.label(),"paused":self.paused,"error":self.error,
            "tick":a.tick,"round":a.round,"phase":format!("{:?}",a.phase),"remaining":a.remaining,
            "score":a.score,"disc":position(a.disc.pos),"players":a.players.map(|p|position(p.motion.pos)),
            "touches":a.touches,"dash":a.players.map(|p|p.cooldown),
            "seat":net.and_then(Client::seat),"connected":net.map(Client::humans),
            "snapshots":net.map(Client::snapshots),"ack":net.map(Client::ack)})
    }
    fn command(&mut self, msg: &Value) -> Result<Value, &'static str> {
        match msg["type"].as_str() {
            Some("touch_controls") => self.touch = msg["enabled"].as_bool().unwrap_or(false),
            Some("text_result") if self.mode == Mode::Address && msg["id"] == "room" => {
                if let Some(value) = msg["value"].as_str() {
                    if let Err(error) = self.join(value.trim().to_owned()) {
                        self.start(Mode::Menu);
                        self.error = Some(error);
                    }
                } else {
                    self.start(Mode::Menu);
                }
            }
            Some("join") => self.join(
                msg["endpoint"]
                    .as_str()
                    .ok_or("Supply an endpoint")?
                    .to_owned(),
            )?,
            Some("arena") => {}
            Some("menu") => self.start(Mode::Menu),
            Some("solo") => self.start(Mode::Solo),
            Some("local") => self.start(Mode::Local),
            _ => return Err("Expected arena, join, solo, local or menu"),
        }
        Ok(self.state())
    }
    fn select(&mut self, index: usize) {
        self.start([Mode::Solo, Mode::Local, Mode::Address][index]);
        if self.touch && self.mode == Mode::Address {
            bridge::request_text("room", "Room address", &self.endpoint, "Connect");
        }
    }
    fn record(&mut self) {
        let a = self.arena;
        if a.phase == Phase::Ready {
            self.trails.clear();
            return;
        }
        if self.trails.len() >= 18 {
            self.trails.pop_back();
        }
        self.trails
            .push_front([a.players[0].motion.pos, a.players[1].motion.pos, a.disc.pos]);
    }
}
impl Game for GameView {
    fn fixed_update(&mut self, e: &mut Engine, _: Step) {
        if self.paused || matches!(self.mode, Mode::Menu | Mode::Address) {
            return;
        }
        let l = Layout::new(e.size);
        let input = &e.fixed_input;
        let seat = self.client.as_ref().and_then(Client::seat).unwrap_or(0);
        let drive = controls::drive(
            input,
            l,
            self.arena.players[seat],
            self.mode == Mode::Local,
            0,
        );
        if let Some(client) = &mut self.client {
            if let Err(msg) = client.step(drive) {
                self.start(Mode::Menu);
                self.error = Some(msg);
                return;
            }
            if let Some(a) = client.view(e.frame.alpha) {
                self.arena = a;
            }
        } else {
            let opponent = if self.mode == Mode::Solo {
                self.arena.bot(1)
            } else {
                controls::drive(input, l, self.arena.players[1], true, 1)
            };
            self.arena.step([drive, opponent]);
        }
        self.record();
    }
    fn update(&mut self, e: &mut Engine, frame: Frame) {
        if self.limit.is_some_and(|n| frame.index >= n) {
            println!("{}", self.state());
            e.quit();
            return;
        }
        self.time += frame.dt;
        for _ in 0..8 {
            let Some(Ok(message)) = bridge::receive() else {
                break;
            };
            let result = self.command(&message);
            bridge::respond(&message, result);
        }
        let input = &e.input;
        let l = Layout::new(e.size);
        let tap = controls::tap(input);
        if input.touches().len() > 0 {
            self.touch = true;
        }
        self.hover = l.choice(input.mouse_position());
        if input.pressed(Key::Escape) {
            if self.mode == Mode::Menu {
                #[cfg(not(target_arch = "wasm32"))]
                e.quit();
            } else {
                self.start(Mode::Menu);
            }
            return;
        }
        match self.mode {
            Mode::Menu => {
                if let Some(i) = tap.and_then(|pos| l.choice(pos)) {
                    self.select(i);
                } else if input.pressed(Key::J) || input.pressed(Key::Key3) {
                    self.select(2);
                } else if input.pressed(Key::Key2) {
                    self.select(1);
                } else if input.pressed(Key::Space)
                    || input.pressed(Key::Enter)
                    || input.pressed(Key::Key1)
                    || input.pressed((0, kestrel::input::GamepadButton::South))
                {
                    self.select(0);
                }
            }
            Mode::Address => {
                if input.pressed(Key::Backspace) {
                    if self.replace_text {
                        self.endpoint.clear();
                    } else {
                        self.endpoint.pop();
                    }
                    self.replace_text = false;
                }
                let chars = input.text().chars().filter(|c| c.is_ascii_graphic());
                for ch in chars {
                    if self.replace_text {
                        self.endpoint.clear();
                        self.replace_text = false;
                    }
                    if self.endpoint.len() < 160 {
                        self.endpoint.push(ch);
                    }
                }
                if input.pressed(Key::Enter) || tap.is_some_and(|pos| l.choice(pos) == Some(2)) {
                    if let Err(message) = self.join(self.endpoint.clone()) {
                        self.error = Some(message);
                    }
                } else if tap.is_some_and(|pos| l.choice(pos) == Some(0)) {
                    self.start(Mode::Menu);
                }
            }
            mode => {
                if tap.is_some_and(|pos| {
                    if mode == Mode::Local {
                        return l.choice(pos) == Some(1);
                    }
                    let p = l.footer(pos);
                    (p.x + if l.portrait { 196. } else { 465. }).abs() < 95. && p.y.abs() < 37.
                }) {
                    self.start(Mode::Menu);
                    return;
                }
                if mode != Mode::Online {
                    if input.pressed(Key::R) {
                        self.start(mode);
                    }
                    if input.pressed(Key::P) {
                        self.paused = !self.paused;
                    }
                }
            }
        }
    }
    fn draw(&mut self, e: &mut Engine, g: &mut Graphics) {
        paint::render(self, e, &mut g.canvas);
    }
}
fn launch(game: GameView) {
    let mut config = Config::new("Arc Rally | Kestrel", 1280, 760);
    config.samples = 4;
    run(config, game)
}
#[cfg(target_arch = "wasm32")]
fn main() {
    launch(GameView::default());
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(reason) = desktop::launch() {
        eprintln!("{reason}");
        std::process::exit(1);
    }
}

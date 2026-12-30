//! Native game player and browser Studio viewport. Both use the same runtime.
mod audio;
#[cfg(not(target_arch = "wasm32"))]
mod bench;
use kestrel::bridge;
mod brush;
mod campaign;
mod content;
#[cfg(not(target_arch = "wasm32"))]
mod desktop;
mod editor;
mod effects;
mod look;
mod render;
mod replay;
mod runtime;
mod sculpt;
mod timeline;
mod touch;
mod view;
use kestrel::{
    particles::Emitter,
    prelude::*,
    project::{Campaign, Controls, GameFile, Project},
};
use view::View;

use kestrel::project::SAMPLES;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Edit,
    Play,
    Pause,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Play => "play",
            Self::Pause => "pause",
        }
    }
}

struct App {
    project: Project,
    campaign: Option<Campaign>,
    campaign_auto: bool,
    editor: bool,
    mode: Mode,
    view: View,
    selection: Option<u32>,
    painter: render::Painter,
    drag: Option<editor::Drag>,
    brush: Option<brush::Brush>,
    sculpt: Option<sculpt::Sculptor>,
    cursor: Option<u32>,
    pointer_target: Option<Vec2>,
    hud: bool,
    touch_controls: bool,
    look: look::Look,
    plan: Option<kestrel::project::Navigator>,
    platform_plan: Option<std::vec::IntoIter<Controls>>,
    policy: Option<kestrel::project::Controller>,
    recorder: Option<kestrel::project::Recorder>,
    playback: Option<replay::Playback>,
    scrubbing: bool,
    notifications: Vec<String>,
    sound: audio::Sounds,
    effects: effects::Effects,
    sparks: Vec<Emitter>,
    stats: runtime::Statistics,
    single_step: bool,
    initial: bool,
    max_frames: Option<u64>,
    frame_limit: u32,
    #[cfg(not(target_arch = "wasm32"))]
    benchmark: Option<bench::Benchmark>,
    #[cfg(not(target_arch = "wasm32"))]
    document: desktop::Document,
}

impl App {
    // Studio supplies its own pause and replay controls. Keep the paused
    // viewport available for inspecting objects, including at the center.
    fn player_overlay(&self) -> bool {
        self.hud
            && self.mode != Mode::Edit
            && !(cfg!(target_arch = "wasm32") && self.editor && self.mode == Mode::Pause)
    }

    fn new(project: Project, editor: bool) -> Self {
        let view = View::new(project.simulation.environment, vec2(1280., 720.));
        let selection = focus_id(&project);
        Self {
            project,
            campaign: None,
            campaign_auto: false,
            editor,
            mode: if editor { Mode::Edit } else { Mode::Play },
            view,
            selection,
            painter: render::Painter::default(),
            drag: None,
            brush: None,
            sculpt: None,
            cursor: None,
            pointer_target: None,
            hud: true,
            touch_controls: false,
            look: look::Look::default(),
            plan: None,
            platform_plan: None,
            policy: None,
            recorder: None,
            playback: None,
            scrubbing: false,
            notifications: Vec::new(),
            sound: audio::Sounds::default(),
            effects: effects::Effects::default(),
            sparks: Vec::new(),
            stats: runtime::Statistics::default(),
            single_step: false,
            initial: true,
            max_frames: None,
            frame_limit: if editor { 30 } else { 0 },
            #[cfg(not(target_arch = "wasm32"))]
            benchmark: None,
            #[cfg(not(target_arch = "wasm32"))]
            document: desktop::Document::default(),
        }
    }
}

fn focus_id(p: &Project) -> Option<u32> {
    p.scene()
        .nodes()
        .find(|n| {
            n.components
                .get("mesh")
                .is_some_and(|m| m["shape"] == "lighthouse")
        })
        .or_else(|| p.scene().with_component("player").next())
        .or_else(|| {
            p.scene()
                .with_component("body")
                .find(|n| n.components["body"]["kind"] != "fixed")
        })
        .or_else(|| p.scene().nodes().next())
        .map(|n| n.id)
}

#[cfg(target_arch = "wasm32")]
fn main() {
    let editor = bridge::editor();
    let project = Project::from_json(SAMPLES[0].1).expect("invalid packed scene");
    run(Config::new("Kestrel", 1280, 720), App::new(project, editor));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut source = None;
    let mut explicit = false;
    let mut frames = None;
    let mut benchmark = false;
    let mut fps = None;
    let mut autoplay = false;
    let mut replay = None;
    let mut policy = None;
    let mut demo = SAMPLES[0].1;
    let mut edit = bridge::editor();
    let mut watch = false;
    let mut save_as = None;
    let mut level = None;
    let mut profile = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "kestrel-player [folder|game.json|scene.json|beacon|starwake|mosslight|sunstep|ridgeline|relay|vault|yard|pinfall] [--level KEY | --profile FILE.json] [--watch] [--edit] [--fps N] [--save-as NEW.json] [--autoplay | --replay FILE | --policy FILE] [--frames N | --bench N]\n\n--edit     Ctrl+S saves, Ctrl+Shift+S saves a new copy.\n--watch    Reload external changes. Script edits preserve play state.\n--level    Start a game at a specific level key.\n--profile  Resume and save progress for a game. Use Enter for the next level.\n--policy   Drive live gameplay with a trained controller. Move to take over.\n--fps N    Cap presentation at 10..360 fps while keeping gameplay at 60 Hz. 0 disables the cap.\n--bench N  Turn off vsync, simulate one tick per frame and report elapsed frame times as JSON."
                );
                return Ok(());
            }
            "--fps" if fps.is_none() => {
                let n = args.next().ok_or("expected a frame rate")?.parse::<u32>()?;
                if n != 0 && !(10..=360).contains(&n) {
                    return Err("choose a frame rate in 10..360, or 0 to disable the limit".into());
                }
                fps = Some(n);
            }
            "--frames" | "--bench" => {
                if frames.is_some() {
                    return Err("choose one of --bench or --frames".into());
                }
                let n = args.next().ok_or("expected frame count")?.parse::<u64>()?;
                if !(1..=10_000_000).contains(&n) {
                    return Err("frame count must be in 1..=10000000".into());
                }
                frames = Some(n);
                benchmark = arg == "--bench";
            }
            "--autoplay" => autoplay = true,
            "--policy" => {
                let path = args.next().ok_or("expected a policy file")?;
                let data = kestrel::project::files::read(std::path::Path::new(&path))?;
                policy = Some(serde_json::from_str(data.trim_start_matches('\u{feff}'))?);
            }
            "--replay" => {
                let path = args.next().ok_or("expected a replay file")?;
                if std::fs::metadata(&path)?.len() > 16 * 1024 * 1024 {
                    return Err("replay exceeds 16 MiB".into());
                }
                let data = std::fs::read_to_string(path)?;
                replay = Some(serde_json::from_str(data.trim_start_matches('\u{feff}'))?);
            }
            "--edit" => edit = true,
            "--save-as" => {
                if save_as.is_some() {
                    return Err("choose one --save-as destination".into());
                }
                save_as = Some(std::path::PathBuf::from(
                    args.next().ok_or("expected a new .json destination")?,
                ));
                edit = true;
            }
            "--watch" => watch = true,
            "--level" if level.is_none() => {
                level = Some(args.next().ok_or("expected a level key")?)
            }
            "--profile" if profile.is_none() => {
                profile = Some(std::path::PathBuf::from(
                    args.next().ok_or("expected a progress file")?,
                ))
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}").into()),
            name => {
                if explicit {
                    return Err("provide only one scene or game".into());
                }
                explicit = true;
                if let Some((_, data)) = SAMPLES.iter().find(|(id, _)| *id == name) {
                    demo = data;
                    source = None;
                } else {
                    source = Some(desktop::SceneFile::read(name)?);
                }
            }
        }
    }
    if !explicit {
        let pack = std::env::current_exe()?.with_extension("kpak");
        if pack.is_file() {
            source = Some(desktop::SceneFile::read(pack)?);
        }
    }
    if benchmark && fps.is_some() {
        return Err("choose either a presentation limit or --bench".into());
    }
    if profile.is_some()
        && (level.is_some() || edit || watch || autoplay || policy.is_some() || replay.is_some())
    {
        return Err("choose a player profile for manual play without editing, watching, a starting level or automation".into());
    }
    let (mut p, mut campaign) = match &mut source {
        Some(file) => file.load(level.as_deref())?,
        None => GameFile::load(demo, level.as_deref())?,
    };
    let profile = profile
        .map(|path| desktop::Profile::open(path, &mut p, campaign.as_mut()))
        .transpose()?;
    let title = campaign
        .as_ref()
        .map_or_else(|| p.scene().name(), |c| c.game().title());
    let mut config = Config::new(format!("Kestrel  |  {title}"), 1280, 780);
    config.samples = 4;
    config.vsync = !benchmark;
    config.lockstep =
        benchmark || (frames.is_some() && (autoplay || replay.is_some() || policy.is_some()));
    let mut app = App::new(p, edit);
    app.frame_limit = if benchmark {
        0
    } else {
        fps.unwrap_or_else(|| {
            if edit || std::env::var_os("KESTREL_QUIET_BUILD").is_some() {
                30
            } else {
                0
            }
        })
    };
    config.max_fps = app.frame_limit;
    app.campaign = campaign;
    if let Some(model) = policy {
        if replay.is_some() || autoplay {
            return Err("choose only one of policy, autoplay or replay".into());
        }
        app.start_policy(model)?;
    }
    if let Some(tape) = replay {
        if autoplay {
            return Err("choose autoplay or replay".into());
        }
        app.watch(tape)?;
    }
    if autoplay {
        app.start_autoplay()?;
    }
    if benchmark {
        app.benchmark = frames.map(bench::Benchmark::new);
    }
    app.document = desktop::Document::new(source, save_as, watch, app.project.scene().revision())?;
    app.document.profile = profile;
    app.max_frames = frames;
    run(config, app);
    Ok(())
}

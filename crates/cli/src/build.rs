use super::{AnyResult, Session};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn bin_dir() -> AnyResult<PathBuf> {
    let exe = env::current_exe()?;
    Ok(exe.parent().ok_or("no executable directory")?.to_path_buf())
}

fn engine_root() -> AnyResult<PathBuf> {
    let mut dirs = vec![];
    if let Some(home) = env::var_os("KESTREL_HOME") {
        dirs.push(PathBuf::from(home));
    }
    let bin = bin_dir()?;
    for base in [&bin, Path::new(env!("CARGO_MANIFEST_DIR"))] {
        dirs.extend(base.ancestors().take(4).map(PathBuf::from));
    }
    dirs.into_iter()
        .find(|d| {
            d.join("crates/kestrel/src/lib.rs").is_file()
                && d.join("crates/player/Cargo.toml").is_file()
        })
        .ok_or_else(|| {
            "could not find Kestrel sources. Set KESTREL_HOME to your engine checkout".into()
        })
}
fn cargo_command() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}
fn target_dir(root: &Path) -> PathBuf {
    match env::var_os("CARGO_TARGET_DIR") {
        Some(path) => root.join(path),
        None => root.join("target"),
    }
}

/// Reuse the same engine artifacts across trusted game projects. Keep this
/// optional so plain cargo in a game always uses the user's normal settings.
fn shared_cargo() -> AnyResult<Command> {
    let shared = if let Some(dir) =
        env::var_os("KESTREL_CACHE").or_else(|| env::var_os("CARGO_TARGET_DIR"))
    {
        env::current_dir()?.join(dir)
    } else {
        engine_root()?.join("target").join("games")
    };
    let mut cmd = cargo_command();
    cmd.env("CARGO_TARGET_DIR", shared);
    Ok(cmd)
}
pub fn warm(game: &str, wasm: bool) -> AnyResult<()> {
    let features = match game {
        "2d" => "2d",
        "3d" => "2d,3d",
        "arena" => "arena",
        _ => return Err("choose 2d, 3d or arena".into()),
    };
    let mut cargo = shared_cargo()?;
    cargo
        .current_dir(engine_root()?.join("tools/warmup"))
        .args(["build", "--features", features, "--locked"]);
    if wasm {
        cargo.args(["--target", "wasm32-unknown-unknown"]);
    }
    let status = cargo.status()?;
    if !status.success() {
        return Err("could not build the development cache".into());
    }
    Ok(())
}
pub fn dev(game: &str, flags: &[&str]) -> AnyResult<()> {
    let dir = Path::new(game).canonicalize()?;
    if dir.join("game.json").is_file() {
        return super::game::dev(game, flags);
    }
    if !dir.join("Cargo.toml").is_file() {
        return Err("expected a Rust game directory with Cargo.toml".into());
    }
    let mut cargo = shared_cargo()?;
    cargo.current_dir(&dir);
    match flags {
        ["--web", out] | ["--web", out, "--release"] => {
            cargo.args([
                "build",
                "--target",
                "wasm32-unknown-unknown",
                "--message-format=json-render-diagnostics",
            ]);
            if flags.len() == 3 {
                cargo.arg("--release");
            }
            let output = cargo.stderr(std::process::Stdio::inherit()).output()?;
            if !output.status.success() {
                return Err("game build failed".into());
            }
            let mut paths = Vec::new();
            for line in output.stdout.split(|&b| b == b'\n') {
                if let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line)
                    && msg["reason"] == "compiler-artifact"
                    && msg["target"]["kind"][0] == "bin"
                    && let Some(exe) = msg["executable"].as_str()
                    && exe.ends_with(".wasm")
                {
                    paths.push(exe.to_owned());
                }
            }
            let [path] = paths.as_slice() else {
                return Err("expected a game with one WebAssembly executable".into());
            };
            return web(path, out);
        }
        [] => {
            cargo.arg("run");
        }
        ["--build"] => {
            cargo.arg("build");
        }
        ["--check"] => {
            cargo.arg("check");
        }
        _ => {
            return Err(
                "usage: kestrel dev DIR [--build|--check|--web FILE.html [--release]]".into(),
            );
        }
    }
    if !cargo.status()?.success() {
        return Err("game command failed".into());
    }
    Ok(())
}
fn compile(root: &Path, name: &str, wasm: bool) -> AnyResult<PathBuf> {
    let mut cargo = cargo_command();
    cargo
        .current_dir(root)
        .args(["build", "--release", "-p", name, "--locked"]);
    let mut path = target_dir(root);
    if wasm {
        let target = "wasm32-unknown-unknown";
        cargo.args(["--target", target]);
        path.push(target);
    }
    let status = cargo.status()?;
    if !status.success() {
        return Err(if wasm {
            "WebAssembly build failed. Check rustup target add wasm32-unknown-unknown"
        } else {
            "native build failed"
        }
        .into());
    }
    let suffix = if wasm {
        ".wasm"
    } else {
        env::consts::EXE_SUFFIX
    };
    Ok(path.join("release").join(format!("{name}{suffix}")))
}
fn wasm_player() -> AnyResult<Vec<u8>> {
    let sidecar = bin_dir()?.join("kestrel-player.wasm");
    let path = if let Some(p) = env::var_os("KESTREL_PLAYER_WASM") {
        PathBuf::from(p)
    } else if sidecar.is_file() {
        sidecar
    } else {
        compile(&engine_root()?, "kestrel-player", true)?
    };
    Ok(fs::read(path)?)
}
pub(crate) fn native_player() -> AnyResult<PathBuf> {
    let sidecar = bin_dir()?.join(format!("kestrel-player{}", env::consts::EXE_SUFFIX));
    if sidecar.is_file() && bin_dir()?.join("kestrel-player.wasm").exists() {
        Ok(sidecar)
    } else {
        compile(&engine_root()?, "kestrel-player", false)
    }
}
pub fn arena(args: &[String]) -> AnyResult<()> {
    let sidecar = bin_dir()?.join(format!("kestrel-arena{}", env::consts::EXE_SUFFIX));
    let executable = if sidecar.is_file() && bin_dir()?.join("kestrel-player.wasm").is_file() {
        sidecar
    } else {
        compile(&engine_root()?, "kestrel-arena", false)?
    };
    let status = Command::new(executable).args(args).status()?;
    if !status.success() {
        return Err(format!("Arc Rally exited with {status}").into());
    }
    Ok(())
}
pub fn player(args: &[String]) -> AnyResult<()> {
    let status = Command::new(native_player()?).args(args).status()?;
    if !status.success() {
        return Err(format!("player exited with {status}").into());
    }
    Ok(())
}

/// Native exports share the SDK's player. Only the data pack is game-specific.
pub fn desktop(input: &str, output: &str) -> AnyResult<()> {
    let (_, document) = Session::document(input)?;
    let exe = native_player()?;
    let mut pack = kestrel_assets::PackWriter::new();
    pack.insert("main.kestrel.json", document.into_bytes())?;
    let bytes = pack.finish()?;
    let licenses = bin_dir()?.join("THIRD-PARTY.txt");
    let notices = if licenses.is_file() {
        fs::read(licenses)?
    } else {
        include_bytes!("../../../web/vendor/THIRD-PARTY.txt").to_vec()
    };
    let root = Path::new(output);
    if let Some(parent) = root.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(root).map_err(|e| format!("choose a new desktop export directory: {e}"))?;
    let launcher = root.join(format!("Play{}", env::consts::EXE_SUFFIX));
    fs::write(root.join("Play.kpak"), bytes)?;
    fs::write(root.join("THIRD-PARTY.txt"), notices)?;
    fs::copy(exe, &launcher)?;
    println!(
        "Built {} for {} {}",
        launcher.display(),
        env::consts::OS,
        env::consts::ARCH
    );
    Ok(())
}

pub fn new_game(path: &str, flavor: &str) -> AnyResult<()> {
    let root = Path::new(path);
    let (source, features) = match flavor {
        "2d" => (include_str!("../../kestrel/examples/bounce.rs"), "\"2d\""),
        "3d" => (
            include_str!("../../kestrel/examples/orbit.rs"),
            "\"2d\", \"3d\"",
        ),
        "arena" => (
            include_str!("../../arena/src/main.rs"),
            "\"2d\", \"sockets\", \"bridge\"",
        ),
        _ => return Err("choose 2d, 3d or arena".into()),
    };
    let base = root
        .file_name()
        .ok_or("provide a new folder name")?
        .to_string_lossy();
    let mut name: String = base
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c == '-' || c == '_' || c == ' ' {
                Some('-')
            } else {
                None
            }
        })
        .collect();
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || matches!(
            name.as_str(),
            "test" | "build" | "kestrel" | "deps" | "examples" | "incremental"
        )
    {
        name = format!("game-{name}");
    }
    if name.len() > 64 {
        return Err("choose a shorter folder name".into());
    }
    let engine = engine_root()?.join("crates/kestrel");
    let engine = engine.to_string_lossy().replace('\\', "/");
    let engine = serde_json::to_string(engine.trim_start_matches("//?/"))?;
    let network = if flavor == "arena" {
        "\nserde_json = \"1.0\"\n\n[lib]\nname = \"kestrel_arena\""
    } else {
        ""
    };
    let manifest = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
kestrel = {{ path = {engine}, default-features = false, features = [{features}] }}{network}

[profile.dev]
debug = 0
incremental = true
split-debuginfo = "off"

[profile.release]
strip = "debuginfo"
"#
    );
    if let Some(parent) = root.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(root).map_err(|e| format!("cannot create a new game at {path}: {e}"))?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("Cargo.toml"), manifest)?;
    let source = source.replacen("cargo run --example orbit", "cargo run", 1);
    fs::write(root.join("src/main.rs"), source)?;
    if flavor == "arena" {
        fs::create_dir(root.join("src/paint"))?;
        fs::create_dir(root.join("tests"))?;
        macro_rules! template {
            ($($file:literal),* $(,)?)=>{{
                $(fs::write(root.join($file),include_str!(concat!("../../arena/", $file)))?;)*
            }};
        }
        template!(
            "src/lib.rs",
            "src/controls.rs",
            "src/client.rs",
            "src/host.rs",
            "src/protocol.rs",
            "src/sim.rs",
            "src/desktop.rs",
            "src/paint.rs",
            "src/paint/hud.rs",
            "src/paint/field.rs",
            "tests/gameplay.rs",
            "tests/network.rs"
        );
        fs::write(
            root.join("MULTIPLAYER.md"),
            include_str!("../../../docs/multiplayer.md"),
        )?;
    }
    fs::write(root.join(".gitignore"), "/target/\n/dist/\n")?;
    fs::write(
        root.join("README.md"),
        format!(
            "# {name}\n\nRun \x60cargo run\x60 in this folder. Edit \x60src/main.rs\x60 for the game loop.\n\nBuild for WebAssembly with \x60cargo build --release --target wasm32-unknown-unknown\x60. Run \x60kestrel web target/wasm32-unknown-unknown/release/{name}.wasm dist/game.html\x60 to package a standalone game.\n\nThe local engine path in \x60Cargo.toml\x60 can be updated when moving this project.\n"
        ),
    )?;
    println!(
        "Created {flavor} project at {path}\nRun cargo run --manifest-path \"{path}/Cargo.toml\""
    );
    Ok(())
}

fn write_html(path: &Path, html: &str) -> AnyResult<()> {
    if path
        .extension()
        .is_none_or(|s| !s.eq_ignore_ascii_case("html"))
    {
        return Err("choose an output path ending in .html".into());
    }
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, html)?;
    let location = path.canonicalize()?;
    let location = location.to_string_lossy();
    println!(
        "Built {} ({} bytes)",
        location.trim_start_matches(r"\\?\"),
        html.len()
    );
    Ok(())
}
pub fn studio(scene: Option<&str>, output: &str) -> AnyResult<()> {
    let doc = scene
        .map(Session::document)
        .transpose()?
        .map(|(_, doc)| doc);
    let html = kestrel_web::studio(&wasm_player()?, doc.as_deref())?;
    write_html(Path::new(output), &html)
}
pub fn export(input: &str, output: &str) -> AnyResult<()> {
    let (title, doc) = Session::document(input)?;
    let html = kestrel_web::bundle(&title, &wasm_player()?, Some(&doc), None)?;
    write_html(Path::new(output), &html)
}
pub fn web(input: &str, output: &str) -> AnyResult<()> {
    let path = Path::new(output);
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Kestrel");
    let html = kestrel_web::bundle(title, &fs::read(input)?, None, None)?;
    write_html(path, &html)
}

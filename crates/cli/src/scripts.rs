//! Explicit trusted-source builds. Loading or inspecting a game never invokes rustc.
use super::{AnyResult, Session, build, print_value, store};
use kestrel_project::{Script, files};
use kestrel_script::{MAX_MODULE, MAX_SOURCE, Program, build as rust, normalize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, SystemTime},
};

const HELP: &str = r#"Rust gameplay scripts

  kestrel script new FILE.rs [float|spin|pulse|plate|signal|patrol|switch]
  kestrel script api
  kestrel script project DIR
  kestrel script build FILE.rs|DIR [--force]
  kestrel script watch DIR
  kestrel script studio DIR [--once]
  kestrel script info FILE.wasm
  kestrel script attach SCENE ID FILE.wasm --out NEW.json

Compile trusted, standalone Rust 2024 files with an entry point
pub fn update(ctx: &mut kestrel::script::Context). Install the wasm target
with rustup target add wasm32-unknown-unknown. Commands work offline once
the toolchain is installed. A compiled game does not require rustc.
Build/Watch process .rs files directly inside the specified directory.
Studio handles only explicit Studio requests in the linked directory.
"#;
const LINK: &str = r#"{"engine":"kestrel","rust_bridge":1}"#;
const POLL: Duration = Duration::from_millis(350);

fn regular(path: &Path, limit: usize) -> AnyResult<()> {
    let info = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !info.is_file() || info.len() > limit as u64 {
        return Err(format!(
            "Expected a regular file of at most {limit} bytes at {}",
            path.display()
        )
        .into());
    }
    Ok(())
}
fn module_bytes(path: &Path) -> AnyResult<Vec<u8>> {
    regular(path, MAX_MODULE)?;
    let bytes = fs::read(path)?;
    Program::load(&bytes)
        .map_err(|e| format!("{} is not a Kestrel script. {e}", path.display()))?;
    Ok(bytes)
}
fn check_ext(path: &Path, ext: &str) -> AnyResult<()> {
    if path.extension().is_some_and(|x| x == ext) {
        Ok(())
    } else {
        Err(format!("Expected a .{ext} file. Received {}", path.display()).into())
    }
}

/// Write an existing module only if the previously read bytes still match.
/// Never silently replace unrelated Wasm or publish a partial compilation.
fn compile(path: &Path, force: bool) -> AnyResult<Value> {
    check_ext(path, "rs")?;
    regular(path, MAX_SOURCE + 3)?;
    let text = normalize(&fs::read_to_string(path)?);
    let target = path.with_extension("wasm");
    let previous = match fs::symlink_metadata(&target) {
        Ok(_) => Some(module_bytes(&target)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if !force && let Some(bytes) = &previous {
        let module = Program::load(bytes)?;
        if module.source()? == text {
            module.instantiate()?;
            return Ok(json!({"file":target,"source":path,"cached":true,"bytes":bytes.len()}));
        }
    }
    let bytes =
        rust::compile(&text).map_err(|e| e.replace("behavior.rs", &path.to_string_lossy()))?;
    if normalize(&fs::read_to_string(path)?) != text {
        return Err(format!(
            "{} changed while compiling. Retry with the latest edit.",
            path.display()
        )
        .into());
    }
    files::publish_bytes(&target, &bytes, previous.as_deref())?;
    Ok(json!({"file":target,"source":path,"cached":false,"bytes":bytes.len()}))
}

fn studio_request(path: &Path) -> bool {
    path.file_stem()
        .and_then(|p| p.to_str())
        .and_then(|s| s.strip_prefix("studio-"))
        .is_some_and(|id| id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn sources(root: &Path, studio: bool) -> AnyResult<Vec<PathBuf>> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err("Choose a script directory".into());
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && path.extension().is_some_and(|e| e == "rs")
            && (!studio || studio_request(&path))
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}
fn batch(path: &Path, force: bool) -> AnyResult<()> {
    if !path.is_dir() {
        return print_value(compile(path, force)?);
    }
    let reports = sources(path, false)?
        .into_iter()
        .map(|p| compile(&p, force))
        .collect::<AnyResult<Vec<_>>>()?;
    print_value(
        json!({"files":reports,"built":reports.iter().filter(|r|r["cached"]==false).count()}),
    )
}

#[derive(Default)]
struct Watcher {
    seen: BTreeMap<PathBuf, (SystemTime, u64)>,
    studio: bool,
}
impl Watcher {
    fn poll(&mut self, root: &Path, strict: bool) -> AnyResult<()> {
        let mut current = BTreeMap::new();
        for path in sources(root, self.studio)? {
            let stamp = fs::symlink_metadata(&path)?;
            // A browser file picker creates an empty entry before committing its writer.
            if self.studio && stamp.len() == 0 {
                continue;
            }
            let key = (stamp.modified()?, stamp.len());
            let changed = self.seen.get(&path) != Some(&key);
            current.insert(path.clone(), key);
            let report = path.with_extension("build.json");
            if !changed || self.studio && report.try_exists()? {
                continue;
            }
            let result = compile(&path, false);
            if self.studio {
                let status = match &result {
                    Ok(data) => json!({"ok":true,"bytes":data["bytes"]}),
                    Err(e) => json!({"ok":false,"error":e.to_string()}),
                };
                store::create(&report, &serde_json::to_string(&status)?)?;
            }
            match result {
                Ok(data) => {
                    if data["cached"] == false {
                        eprintln!("Built {} ({} bytes)", path.display(), data["bytes"]);
                    }
                }
                Err(e) if strict => return Err(e),
                Err(e) => eprintln!("{}: {e}", path.display()),
            }
        }
        self.seen = current;
        Ok(())
    }
}
fn watch(folder: &str, studio: bool, once: bool) -> AnyResult<()> {
    let root = Path::new(folder);
    fs::create_dir_all(root)?;
    if studio {
        let marker = root.join("kestrel-compiler.json");
        if marker.try_exists()? {
            regular(&marker, 1024)?;
            if fs::read_to_string(&marker)?.trim() != LINK {
                return Err("Choose a separate, trusted Studio build directory".into());
            }
        } else {
            store::create(&marker, LINK)?;
        }
        eprintln!(
            "In Studio, select Link compiler and choose {}",
            root.canonicalize()?.display()
        );
    }
    eprintln!(
        "Watching trusted Rust files in {}. Ctrl+C stops the compiler.",
        root.display()
    );
    let mut watcher = Watcher {
        studio,
        ..Default::default()
    };
    loop {
        watcher.poll(root, false)?;
        if once {
            return Ok(());
        }
        thread::sleep(POLL);
    }
}
/// Optionally compile user-approved .rs files as a native game plays.
/// Errors leave the previous module and running simulation in place.
pub fn dev(input: &str, flags: &[&str]) -> AnyResult<()> {
    let launch = match flags {
        ["--check"] | ["--web", _] => false,
        [] | ["--edit"] | ["--level", _] | ["--edit", "--level", _] | ["--level", _, "--edit"] => {
            true
        }
        _ => {
            return Err(
                "usage: kestrel dev GAME --rust [--level KEY] [--edit] | --check | --web FILE.html"
                    .into(),
            );
        }
    };
    let root = Path::new(input).join("scripts");
    fs::create_dir_all(&root)?;
    let mut watcher = Watcher::default();
    watcher.poll(&root, true)?;
    if !launch {
        return super::game::dev(input, flags);
    }
    let mut child = Command::new(build::native_player()?)
        .args([input, "--watch"])
        .args(flags)
        .spawn()?;
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("Player exited with {status}").into())
            };
        }
        thread::sleep(POLL);
        if let Err(e) = watcher.poll(&root, false) {
            eprintln!("Rust watch stopped. {e}");
            let status = child.wait()?;
            return if status.success() {
                Ok(())
            } else {
                Err(format!("Player exited with {status}").into())
            };
        }
    }
}

fn attach(scene: &str, id: &str, module: &str, output: &str) -> AnyResult<()> {
    let mut session = Session::open(scene, false)?;
    if session.campaign.is_some() {
        return Err("Extract a single level first with kestrel level".into());
    }
    let id: u32 = id.parse()?;
    let node = session
        .project
        .scene()
        .node(id)
        .ok_or("Unknown script node")?;
    let mut script = Script::from_module(&module_bytes(Path::new(module))?)?;
    if let Some(value) = node.components.get("script").and_then(|c| c.get("params")) {
        script.params = serde_json::from_value(value.clone())?;
    }
    let edits = json!({"patch":{"base_revision":session.project.scene().revision(),"ops":[{
        "op":"set_component","id":id,"key":"script","value":script
    }]}});
    let report = session.invoke("apply", &edits)?;
    store::create(Path::new(output), &store::snapshot(&session.project)?)?;
    print_value(report)
}

/// Give rust-analyzer and cargo test an ordinary package without making the
/// playable game depend on Cargo or pulling in the engine's dependency graph.
fn project(root: &Path) -> AnyResult<()> {
    let paths = sources(root, false)?;
    let marker = "Generated by kestrel script project. Edit the .rs files in the script directory.";
    let manifest = format!(
        r#"# {marker}
[package]
name = "kestrel-behaviors"
version = "0.1.0"
edition = "2024"
publish = false
build = false
autobins = false
autoexamples = false
autotests = false
autobenches = false

[lib]
path = ".kestrel-rust/lib.rs"

[workspace]

[profile.dev]
debug = 0
incremental = true
"#
    );
    let mut lib = format!(
        "// {marker}\n#![forbid(unsafe_code)]\nextern crate self as kestrel;\npub mod script;\n"
    );
    for (i, path) in paths.iter().enumerate() {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("Expected a UTF-8 script path")?;
        lib.push_str(&format!(
            "\n#[path = {:?}]\npub mod behavior_{i};\nconst _: fn(&mut script::Context) = behavior_{i}::update;\n",
            format!("../{name}")
        ));
    }
    let dir = root.join(".kestrel-rust");
    if dir.try_exists()? && !fs::symlink_metadata(&dir)?.is_dir() {
        return Err("Expected a local .kestrel-rust directory".into());
    }
    let entries = [
        (root.join("Cargo.toml"), manifest),
        (dir.join("lib.rs"), lib),
        (dir.join("script.rs"), format!("// {marker}\n{}", rust::API)),
    ];
    let mut writes = Vec::new();
    for (file, contents) in entries {
        let previous = if file.try_exists()? {
            regular(&file, 1024 * 1024)?;
            let old = store::read(&file)?;
            if old == contents {
                continue;
            }
            if !matches!(old.lines().next(),Some(s) if s==format!("# {marker}")||s==format!("// {marker}"))
            {
                return Err(format!(
                    "Refusing to overwrite an existing project file at {}",
                    file.display()
                )
                .into());
            }
            Some(old)
        } else {
            None
        };
        writes.push((file, contents, previous));
    }
    for (file, contents, before) in writes.into_iter().rev() {
        files::publish(&file, contents.as_bytes(), before.as_deref())?;
    }
    print_value(json!({"manifest":root.join("Cargo.toml"),"scripts":paths.len(),"dependencies":0}))
}

pub fn command(args: &[&str]) -> AnyResult<()> {
    match args {
        [] | ["--help" | "-h" | "help"] => {
            print!("{HELP}");
            Ok(())
        }
        ["api"] => {
            print!("{}", rust::API);
            Ok(())
        }
        ["new", file] | ["new", file, _] => {
            let target = Path::new(file);
            check_ext(target, "rs")?;
            let key = args.get(2).copied().unwrap_or("float");
            store::create(target, &Script::preset(key)?.source)?;
            print_value(json!({"file":file,"preset":key}))
        }
        ["build", path] | ["build", path, "--force"] => batch(Path::new(path), args.len() == 3),
        ["project", root] => project(Path::new(root)),
        ["watch", root] => watch(root, false, false),
        ["studio", root] | ["studio", root, "--once"] => watch(root, true, args.len() == 3),
        ["info", module] => print_value(json!(Script::from_module(&module_bytes(Path::new(
            module
        ))?)?)),
        ["attach", scene, id, module, "--out", dest] => attach(scene, id, module, dest),
        _ => Err(HELP.into()),
    }
}

//! Data-only games use the prebuilt player on both targets.
use super::{AnyResult, Session, build, print_value, store};
use kestrel_project::GameFile;
#[cfg(not(target_arch = "wasm32"))]
use kestrel_project::MAX_LEVELS;
use serde_json::json;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeSet;
use std::{fs, path::Path};

#[cfg(not(target_arch = "wasm32"))]
pub fn create(path: &str, inputs: &[&str]) -> AnyResult<()> {
    let root = Path::new(path);
    let title = root
        .file_name()
        .ok_or("choose a new game folder")?
        .to_string_lossy();
    let inputs = if inputs.is_empty() {
        &["beacon"][..]
    } else {
        inputs
    };
    if inputs.len() > MAX_LEVELS {
        return Err("choose up to 32 levels".into());
    }
    let mut keys = BTreeSet::new();
    let mut levels = Vec::new();
    for &input in inputs {
        let source = Session::open(input, false)?;
        if let Some(campaign) = source.campaign {
            if inputs.len() != 1 {
                return Err("pass a single bundled game, or a list of individual scenes".into());
            }
            let game = campaign.game();
            kestrel_project::folder::GameFolder::create(root, game)?;
            return print_value(game.summary());
        }
        let stem = Path::new(input)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("level");
        let base = stem
            .trim_end_matches(".kestrel")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(43)
            .collect::<String>();
        let base = base.trim_matches('-');
        let base = if base.is_empty() { "level" } else { base };
        let mut key = base.to_string();
        let mut i = 1;
        while !keys.insert(key.clone()) {
            i += 1;
            key = format!("{base}-{i}");
        }
        levels.push((key, source.project.snapshot()?));
    }
    let game = GameFile::new(title.into_owned(), levels)?;
    kestrel_project::folder::GameFolder::create(root, &game)?;
    print_value(game.summary())
}

#[cfg(target_arch = "wasm32")]
pub fn create(_: &str, _: &[&str]) -> AnyResult<()> {
    Err("use the native CLI to extract files".into())
}

pub fn dev(input: &str, flags: &[&str]) -> AnyResult<()> {
    #[cfg(not(target_arch = "wasm32"))]
    if flags.contains(&"--rust") {
        let options: Vec<_> = flags.iter().copied().filter(|s| *s != "--rust").collect();
        return super::scripts::dev(input, &options);
    }
    match flags {
        ["--check"] => super::run(&["validate".into(), input.into()]),
        ["--web", output] => build::export(input, output),
        [] | ["--edit"] | ["--level", _] | ["--level", _, "--edit"] | ["--edit", "--level", _] => {
            let mut args = vec![input.to_string(), "--watch".into()];
            args.extend(flags.iter().map(|s| s.to_string()));
            build::player(&args)
        }
        _ => Err(
            "usage: kestrel dev GAME_DIR [--level KEY] [--edit] | --check | --web FILE.html".into(),
        ),
    }
}

pub fn bundle(input: &str, file: &str) -> AnyResult<()> {
    let session = Session::open(input, false)?;
    let game = session
        .campaign
        .ok_or("expected a game folder or bundled game")?;
    let data = game.game().to_json()?;
    store::create(Path::new(file), &data)?;
    print_value(json!({"file":file,"bytes":data.len(),"levels":game.game().len()}))
}

pub fn extract(input: &str, key: &str, file: &str) -> AnyResult<()> {
    let session = Session::open(input, false)?;
    let campaign = session
        .campaign
        .ok_or("expected a game folder or bundled game")?;
    let game = campaign.game();
    let scene = game.open(game.index_of(key).ok_or("unknown level key")?)?;
    store::create(Path::new(file), &store::snapshot(&scene)?)
}

/// Keep each level isolated and report every failure, even if one planner fails.
pub fn verify(input: &str, output: Option<&str>) -> AnyResult<()> {
    let session = Session::open(input, false)?;
    let game = session.campaign.as_ref().map(|c| c.game());
    let title = game.map_or_else(|| session.project.scene().name(), GameFile::title);
    let out = output.map(Path::new);
    if let Some(dir) = out {
        if let Some(parent) = dir.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(dir).map_err(|e| format!("choose a new replay directory: {e}"))?;
    }
    let mut results = Vec::new();
    for i in 0..game.map_or(1, GameFile::len) {
        let key = game.and_then(|g| g.key(i)).unwrap_or("scene");
        let current;
        let p = match game {
            Some(g) if i > 0 => {
                current = g.open(i)?;
                &current
            }
            _ => &session.project,
        };
        let mut report = match p.playtest() {
            Ok((mut report, tape)) => {
                if let Some(dir) = out {
                    let name = format!("{:02}-{key}.replay.json", i + 1);
                    store::create(&dir.join(&name), &serde_json::to_string_pretty(&tape)?)?;
                    report["recording"] = name.into();
                }
                report
            }
            Err(error) => {
                json!({"name":p.scene().name(),"passed":false,"failures":[error.to_string()]})
            }
        };
        report["key"] = key.into();
        results.push(report);
    }
    let passed = results.iter().all(|r| r["passed"] == true);
    print_value(json!({"title":title,"passed":passed,"levels":results}))?;
    if !passed {
        return Err("one or more playtests failed".into());
    }
    Ok(())
}

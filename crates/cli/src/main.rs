//! Kestrel developer tools. Durable writes require a named output or --write.
#![forbid(unsafe_code)]
mod benchmark;
mod build;
mod game;
mod generate;
mod mcp;
#[cfg(not(target_arch = "wasm32"))]
mod scripts;
mod store;
use kestrel_project::Project;
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Write},
    path::Path,
};
use store::Session;

type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

const USAGE: &str = r#"Kestrel · Rust game development tools

  kestrel new DIR [2d|3d|arena]          Create a standalone Rust game
  kestrel new DIR game [SCENE ...]       Create an editable game folder
  kestrel bundle GAME NEW.game.json      Embed all levels and linked assets
  kestrel level GAME KEY --out NEW.json  Extract one playable scene
  kestrel verify GAME [--out NEW_DIR]    Solve levels and check their replays
  kestrel warm [2d|3d|arena] [--web]     Precompile features for a template
  kestrel dev DIR [--check|--build]      Run, check or build with shared cache
  kestrel dev DIR [--level KEY] [--edit] Watch a game folder without compiling
  kestrel dev DIR --web OUT.html [--release]  Build and export a Rust game
  kestrel dev DIR --rust [--edit]        Rebuild trusted .rs changes during play
  kestrel script new FILE.rs [PRESET]    Start a standard Rust behavior
  kestrel script build FILE.rs|DIR       Compile scripts to portable .wasm files
  kestrel script watch DIR               Compile changed Rust scripts one at a time
  kestrel script studio DIR              Link a local compiler folder to Studio
  kestrel script attach SCENE ID FILE.wasm --out NEW.json
  kestrel script project DIR             Enable Rust IDE support and cargo test
  kestrel script api                     Print the typed Rust gameplay API
  kestrel run [SCENE] [PLAYER OPTIONS]   Play, edit, watch, replay or benchmark
  kestrel arena [--serve | --connect URL] Play or host Arc Rally
  kestrel studio [SCENE] [--out FILE]    Build an offline visual editor
  kestrel export SCENE GAME.html         Bundle a playable browser game
  kestrel desktop SCENE NEW_DIR          Ship native player and packed scene
  kestrel web GAME.wasm GAME.html        Package a Rust Game implementation
  kestrel generate OUTPUT.json [--prompt TEXT] [--seed N] [--replay FILE]
      [--theme garden|forge|ruins|oasis] [--size small|medium|large]
      [--pace short|balanced|long] [--pickups N] [--enemies N] [--seconds N]
  kestrel sample NAME OUTPUT.json        Copy a sample to a new file
  kestrel prefab SCENE ID FILE           Save a node and its children to a prefab
  kestrel insert SCENE FILE --out NEW    Instantiate a prefab at its local origin
  kestrel validate SCENE                 Check scene, components and assets
  kestrel describe                       Show patch format and available components
  kestrel inspect SCENE                  Print scene without asset bytes
  kestrel observe SCENE                  Read starting game state
  kestrel sense SCENE [CONFIG.json]      Cast rays and find nearby contacts
  kestrel frame SCENE REPLAY TICK        Inspect one recorded tick and sensor view
  kestrel simulate SCENE [INPUTS.json]   Replay inputs, default 300 ticks
  kestrel bench SCENE|--all [--runs N] [--idle TICKS | --replay FILE]
                                         Time headless setup and fixed ticks
  kestrel autoplay SCENE [--out FILE]    Plan a route, optionally save a replay
  kestrel learn SCENE REPLAY... --out POLICY   Fit a controller from demonstrations
  kestrel coach SCENE [CONFIG.json] --out POLICY   Train and compare nearby starts
  kestrel predict SCENE POLICY           Explain a controller's first decision
  kestrel evaluate SCENE POLICY [--patch FILE] [--out REPLAY] [--ticks N]
  kestrel test SCENE REPLAY [--patch FILE] Check gameplay assertions, exit 1 on failure
  kestrel preview SCENE PATCH.json       Inspect a proposed revision
  kestrel apply SCENE PATCH.json --out NEW.json
  kestrel apply SCENE PATCH.json --write
  kestrel mcp SCENE [--write]            Serve MCP over standard input/output

SCENE is a JSON path or beacon, starwake, mosslight, sunstep, ridgeline, relay, vault, yard or pinfall. The MCP session
keeps edits in memory unless --write is set for a local scene file.
GAME is a game folder or a bundled game JSON. Scene tools use its first level.
The editor output defaults to dist/Kestrel-Studio.html.
"#;

fn main() -> std::process::ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Kestrel: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn print_value(data: Value) -> AnyResult<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &data)?;
    writeln!(out)?;
    Ok(())
}
fn data(path: &str) -> AnyResult<Value> {
    let source = store::read(Path::new(path))?;
    Ok(serde_json::from_str(source.trim_start_matches('\u{feff}'))?)
}

fn run(args: &[String]) -> AnyResult<()> {
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(())
        }
        ["--version" | "-V"] => {
            println!("Kestrel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        #[cfg(not(target_arch = "wasm32"))]
        ["script", args @ ..] => scripts::command(args),
        ["new", path] => build::new_game(path, "2d"),
        ["new", path, "game", inputs @ ..] => game::create(path, inputs),
        ["bundle", input, file] => game::bundle(input, file),
        ["level", input, key, "--out", file] => game::extract(input, key, file),
        ["verify", input] => game::verify(input, None),
        ["verify", input, "--out", dir] => game::verify(input, Some(dir)),
        ["new", path, kind] => build::new_game(path, kind),
        ["warm"] | ["warm", "--web"] => {
            build::warm("2d", words.len() == 2)?;
            build::warm("3d", words.len() == 2)
        }
        ["warm", kind] | ["warm", kind, "--web"] => build::warm(kind, words.len() == 3),
        ["dev", path, flags @ ..] => build::dev(path, flags),
        ["arena", ..] => build::arena(&args[1..]),
        ["run", ..] => build::player(&args[1..]),
        ["studio", rest @ ..] => {
            let (input, output) = match rest {
                [] => (None, "dist/Kestrel-Studio.html"),
                [input] => (Some(*input), "dist/Kestrel-Studio.html"),
                ["--out", file] => (None, *file),
                [input, "--out", file] => (Some(*input), *file),
                _ => return Err("usage: kestrel studio [SCENE] [--out FILE.html]".into()),
            };
            build::studio(input, output)
        }
        ["export", input, output] => build::export(input, output),
        ["desktop", input, output] => build::desktop(input, output),
        ["web", input, output] => build::web(input, output),
        ["generate", output, flags @ ..] => generate::command(output, flags),
        ["sample", key, output] => {
            let (_, s) = kestrel_project::SAMPLES
                .iter()
                .find(|(id, _)| id == key)
                .ok_or("unknown sample")?;
            store::create(Path::new(output), s)
        }
        ["bench", scene, flags @ ..] => benchmark::command(scene, flags),
        ["describe"] => print_value(kestrel_project::describe()),
        ["prefab", scene, id, file] => {
            let p = Session::open(scene, false)?.project;
            let prefab = p.scene().prefab(id.parse()?)?;
            if prefab.nodes().len() > 1024 {
                return Err("a prefab supports up to 1024 nodes".into());
            }
            store::create(Path::new(file), &(prefab.to_json()? + "\n"))
        }
        ["insert", scene, file, "--out", out] => {
            let mut p = Session::open(scene, false)?.project;
            let prefab = kestrel_project::Prefab::from_json(&store::read(Path::new(file))?)?;
            let (patch, root) = p.instance_patch(&prefab, None)?;
            let revision = p.apply(&patch)?;
            store::create(Path::new(out), &store::snapshot(&p)?)?;
            print_value(json!({"root":root,"revision":revision,"nodes":prefab.nodes().len()}))
        }
        ["validate", scene] => {
            let session = Session::open(scene, false)?;
            if let Some(game) = session.campaign {
                let mut data = game.game().summary();
                data["ok"] = true.into();
                return print_value(data);
            }
            let s = session.project.scene();
            print_value(
                json!({"ok":true,"name":s.name(),"revision":s.revision(),"nodes":s.len(),
                "mode":if session.project.simulation.environment.is_2d(){"2d"}else{"3d"}}),
            )
        }
        ["frame", scene, replay, tick] => {
            let args = json!({"replay":data(replay)?,"tick":tick.parse::<u32>()?,"sense":{}});
            print_value(Session::open(scene, false)?.invoke("replay_at", &args)?)
        }
        ["sense", scene, config] => {
            print_value(Session::open(scene, false)?.invoke("sense", &data(config)?)?)
        }
        [tool @ ("inspect" | "observe" | "autoplay" | "sense"), scene] => {
            print_value(Session::open(scene, false)?.invoke(tool, &json!({}))?)
        }
        ["autoplay", scene, "--out", file] => {
            let mut report =
                Session::open(scene, false)?.invoke("autoplay", &json!({"record":true}))?;
            let replay = report
                .as_object_mut()
                .and_then(|o| o.remove("replay"))
                .ok_or("no replay recorded")?;
            store::create(
                Path::new(file),
                &(serde_json::to_string_pretty(&replay)? + "\n"),
            )?;
            report["recording"] = json!(file);
            print_value(report)
        }
        ["learn", scene, files @ .., "--out", out] if (1..=16).contains(&files.len()) => {
            let demos = files
                .iter()
                .map(|f| data(f))
                .collect::<AnyResult<Vec<_>>>()?;
            let mut result =
                Session::open(scene, false)?.invoke("learn", &json!({"replays":demos}))?;
            let policy = result
                .as_object_mut()
                .and_then(|o| o.remove("policy"))
                .ok_or("missing policy")?;
            store::create(Path::new(out), &(serde_json::to_string(&policy)? + "\n"))?;
            result["output"] = json!(out);
            print_value(result)
        }
        ["coach", scene, config @ .., "--out", out] if config.len() <= 1 => {
            let args = config
                .first()
                .map(|s| data(s))
                .transpose()?
                .unwrap_or_else(|| json!({}));
            let mut result = Session::open(scene, false)?.invoke("coach", &args)?;
            let policy = result
                .as_object_mut()
                .and_then(|o| o.remove("policy"))
                .ok_or("missing policy")?;
            let passed = result["passed"] == true;
            if passed {
                store::create(Path::new(out), &(serde_json::to_string(&policy)? + "\n"))?;
                result["output"] = json!(out);
            }
            print_value(result)?;
            if !passed {
                return Err("no fitted policy completed the original level".into());
            }
            Ok(())
        }
        ["predict", scene, model] => print_value(
            Session::open(scene, false)?.invoke("predict", &json!({"policy":data(model)?}))?,
        ),
        ["evaluate", scene, model, rest @ ..] => {
            let mut args = json!({"policy":data(model)?});
            let mut output = None;
            for pair in rest.chunks(2) {
                match pair {
                    ["--out", path] if output.is_none() => {
                        output = Some(*path);
                        args["record"] = true.into();
                    }
                    ["--patch", path] if args.get("patch").is_none() => {
                        let doc = data(path)?;
                        args["patch"] = doc.get("patch").cloned().unwrap_or(doc);
                    }
                    ["--ticks", ticks] if args.get("ticks").is_none() => {
                        args["ticks"] = ticks.parse::<u32>()?.into()
                    }
                    _ => return Err("expected --patch FILE, --out NEW_REPLAY or --ticks N".into()),
                }
            }
            let mut report = Session::open(scene, false)?.invoke("evaluate", &args)?;
            if let Some(file) = output {
                let replay = report
                    .as_object_mut()
                    .and_then(|o| o.remove("replay"))
                    .ok_or("missing recording")?;
                store::create(Path::new(file), &(serde_json::to_string(&replay)? + "\n"))?;
                report["recording"] = json!(file);
            }
            let passed = report["passed"] == true;
            print_value(report)?;
            if !passed {
                return Err("policy could not complete the evaluation".into());
            }
            Ok(())
        }
        ["test", scene, file] | ["test", scene, file, "--patch", _] => {
            let mut args = json!({"replay":data(file)?});
            if let Some(path) = words.get(4) {
                let doc = data(path)?;
                args["patch"] = doc.get("patch").cloned().unwrap_or(doc);
            }
            let report = Session::open(scene, false)?.invoke("test", &args)?;
            let passed = report["passed"] == true;
            print_value(report)?;
            if !passed {
                return Err("gameplay assertions failed".into());
            }
            Ok(())
        }
        ["simulate", scene] | ["simulate", scene, _] => {
            let mut args = if let Some(f) = words.get(2) {
                data(f)?
            } else {
                json!({"actions":[{"ticks":300}]})
            };
            if args.is_array() {
                args = json!({"actions":args});
            }
            print_value(Session::open(scene, false)?.invoke("simulate", &args)?)
        }
        ["preview", scene, patch]
        | ["apply", scene, patch, "--out", _]
        | ["apply", scene, patch, "--write"] => {
            let persist = words.get(3) == Some(&"--write");
            let mut s = Session::open(scene, persist)?;
            let mut args = data(patch)?;
            if args.get("patch").is_none() {
                args = json!({"patch":args});
            }
            let v = s.invoke(words[0], &args)?;
            if let Some(output) = words.get(4) {
                store::create(Path::new(output), &store::snapshot(&s.project)?)?;
            }
            print_value(v)
        }
        ["mcp", scene] | ["mcp", scene, "--write"] => {
            let session = Session::open(scene, words.len() == 3)?;
            mcp::serve(session, io::stdin().lock(), io::stdout().lock())
        }
        _ => Err(format!("unknown command or arguments\n\n{USAGE}").into()),
    }
}

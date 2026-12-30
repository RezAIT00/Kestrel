use crate::{AnyResult, print_value, store};
use kestrel_project::Recipe;
use serde_json::json;
use std::path::Path;

pub fn command(output: &str, flags: &[&str]) -> AnyResult<()> {
    let mut opts = json!({});
    let mut tape = None;
    for args in flags.chunks(2) {
        let &[flag, value] = args else {
            return Err("generation flags require values".into());
        };
        if flag == "--replay" && tape.is_none() {
            tape = Some(value);
            continue;
        }
        let key = flag
            .strip_prefix("--")
            .ok_or("expected a generation flag")?;
        if opts.get(key).is_some() {
            return Err(format!("{flag} supplied twice").into());
        }
        opts[key] = match key {
            "pickups" | "enemies" | "seconds" | "seed" => value.parse::<u32>()?.into(),
            "prompt" | "theme" | "size" | "pace" => value.into(),
            _ => return Err(format!("unknown generation flag {flag}").into()),
        };
    }
    if output.starts_with("--") {
        return Err("supply an output file before generation options".into());
    }
    if Path::new(output).try_exists()? || tape.is_some_and(|p| p == output || Path::new(p).exists())
    {
        return Err("choose separate new files for the scene and replay".into());
    }
    let mut result = Recipe::from_args(&opts)?.generate()?;
    let project = serde_json::to_string_pretty(&result["scene"])?;
    let replay = serde_json::to_string_pretty(&result["replay"])?;
    store::create(Path::new(output), &(project + "\n"))?;
    if let Some(file) = tape {
        store::create(Path::new(file), &(replay + "\n"))?;
    }
    let map = result.as_object_mut().unwrap();
    for key in ["scene", "preview", "replay"] {
        map.remove(key);
    }
    result["output"] = json!(output);
    result["solution"] = json!(tape);
    print_value(result)
}

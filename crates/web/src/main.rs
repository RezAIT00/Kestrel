use std::{env, error::Error, fs, path::Path};
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 2 && args.len() != 3 {
        return Err("usage: kestrel-web INPUT.wasm OUTPUT.html [--studio|SCENE.json]".into());
    }
    let target = Path::new(&args[1]);
    let wasm = fs::read(&args[0])?;
    let title = target
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Kestrel");
    let html = match args.get(2).map(String::as_str) {
        Some("--studio") => kestrel_web::studio(&wasm, None)?,
        Some(file) => kestrel_web::bundle(title, &wasm, Some(&fs::read_to_string(file)?), None)?,
        _ => kestrel_web::bundle(title, &wasm, None, None)?,
    };
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(target, html)?;
    println!("Built {}", target.display());
    Ok(())
}

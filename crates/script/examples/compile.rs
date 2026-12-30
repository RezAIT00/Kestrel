//! Compile one or more trusted Rust files to neighboring .wasm files.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), String> {
    use kestrel_script::{Context, Program, build};
    for input in std::env::args_os().skip(1) {
        let path = std::path::Path::new(&input);
        if path.extension().is_none_or(|ext| ext != "rs") {
            return Err("Expected a .rs file".into());
        }
        let module = build::compile_file(path)?;
        let program = Program::load(&module)?;
        let mut guest = program.instantiate()?;
        let mut context = Context {
            dt: 1. / 60.,
            time: 1. / 60.,
            tick: 1,
            ..Default::default()
        };
        let trial = guest.update(&mut context);
        println!(
            "{} -> {} bytes, tick={trial:?} position={:?}",
            path.display(),
            module.len(),
            context.position
        );
        std::fs::write(path.with_extension("wasm"), module).map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {}

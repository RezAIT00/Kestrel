//! Explicit local compilation for trusted Rust source files.
//! No Cargo project, build script, proc macro or dependency resolution is used.
use super::{MAX_SOURCE, Program, SOURCE_SECTION, normalize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Rust API exposed to a single behavior module.
pub const API: &str = include_str!("context.rs");
/// Rust glue which exposes the versioned guest ABI.
const ENTRY: &str = include_str!("../guest/lib.rs");

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self, String> {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("kestrel-script-{}-{time}", std::process::id()));
        fs::create_dir(&path).map_err(|e| format!("Cannot create Rust compiler workspace. {e}"))?;
        Ok(Self(path))
    }
    fn write(&self, name: &str, data: &str) -> Result<(), String> {
        fs::write(self.0.join(name), data).map_err(|e| e.to_string())
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        for name in ["lib.rs", "behavior.rs", "script.rs", "module.wasm"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}
fn leb(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (n & 127) as u8;
        n >>= 7;
        if n != 0 {
            byte |= 128;
        }
        out.push(byte);
        if n == 0 {
            return;
        }
    }
}
fn attach_source(module: &mut Vec<u8>, source: &str) {
    let mut section = Vec::new();
    leb(SOURCE_SECTION.len(), &mut section);
    section.extend_from_slice(SOURCE_SECTION.as_bytes());
    section.extend_from_slice(source.as_bytes());
    module.push(0);
    leb(section.len(), module);
    module.extend_from_slice(&section);
}

/// Compile a single trusted module with the installed stable toolchain.
/// The returned bytes can be loaded directly in the native or browser player.
/// Source can use Rust compile-time macros, so never auto-compile downloaded
/// scenes, imported modules or unreviewed model output.
pub fn compile(source: &str) -> Result<Vec<u8>, String> {
    let source = normalize(source);
    if source.trim().is_empty() || source.len() > MAX_SOURCE {
        return Err(format!("Expected 1..={MAX_SOURCE} bytes of Rust source"));
    }
    let scratch = Scratch::new()?;
    scratch.write("lib.rs", ENTRY)?;
    scratch.write("script.rs", API)?;
    scratch.write("behavior.rs", &source)?;
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut command = Command::new(compiler);
    command.current_dir(&scratch.0).args([
        "--crate-name=kestrel_behavior",
        "--edition=2024",
        "--crate-type=cdylib",
        "--target=wasm32-unknown-unknown",
        "--color=never",
        "-Copt-level=1",
        "-Ccodegen-units=1",
        "-Cpanic=abort",
        "-Cstrip=symbols",
        "-Clink-arg=-zstack-size=49152",
        "-Clink-arg=--max-memory=524288",
        "-Clink-arg=--threads=1",
        "lib.rs",
        "-o",
        "module.wasm",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let result = command.output().map_err(|e| {
        format!("Could not run rustc. Install Rust and the wasm32-unknown-unknown target. {e}")
    })?;
    if !result.status.success() {
        let err = String::from_utf8_lossy(&result.stderr);
        return Err(if err.is_empty() {
            format!("rustc exited with {}", result.status)
        } else {
            err.trim().to_owned()
        });
    }
    let mut bytes = fs::read(scratch.0.join("module.wasm")).map_err(|e| e.to_string())?;
    attach_source(&mut bytes, &source);
    Program::load(&bytes)?.instantiate()?;
    Ok(bytes)
}
/// Read one UTF-8 file and report diagnostics with its real path.
pub fn compile_file(path: &Path) -> Result<Vec<u8>, String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_SOURCE as u64 + 3 {
        return Err(format!("{} exceeds the source size limit", path.display()));
    }
    let src = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    compile(&src).map_err(|e| e.replace("behavior.rs", &path.to_string_lossy()))
}

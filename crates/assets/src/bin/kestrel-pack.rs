#![forbid(unsafe_code)]

use kestrel_assets::{Pack, pack_directory};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "Usage:
  kestrel-pack pack <source-directory> <new-archive>
  kestrel-pack list <archive>
  kestrel-pack unpack <archive> <new-directory>

Outputs must not exist. List shows byte count and relative name.";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kestrel-pack: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "-h" || cmd == "--help" => writeln!(io::stdout(), "{USAGE}"),
        [cmd, source, output] if cmd == "pack" => pack_directory(source, output),
        [cmd, source, output] if cmd == "unpack" => {
            Pack::from_vec(fs::read(source)?)?.unpack_to(output)
        }
        [cmd, source] if cmd == "list" => {
            let pack = Pack::from_vec(fs::read(source)?)?;
            let mut out = io::stdout().lock();
            for (name, data) in pack.entries() {
                writeln!(out, "{}\t{name}", data.len())?;
            }
            Ok(())
        }
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
    }
}

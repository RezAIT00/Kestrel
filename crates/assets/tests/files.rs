#![cfg(not(target_family = "wasm"))]

use kestrel_assets::{FileMount, Pack, PackWriter, Vfs, pack_directory};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!(".assets-test-{}-{id}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn cli(&self, args: &[&str]) -> io::Result<std::process::Output> {
        Command::new(env!("CARGO_BIN_EXE_kestrel-pack"))
            .args(args)
            .current_dir(&self.0)
            .output()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_round_trip_is_reproducible_and_never_clobbers() -> io::Result<()> {
    let scratch = Scratch::new()?;
    let root = &scratch.0;
    fs::create_dir_all(root.join("source/a/b"))?;
    fs::write(root.join("source/z"), b"abc")?;
    fs::write(root.join("source/a/b/c"), b"\0\xff")?;
    fs::write(root.join("source/a/b/d"), [])?;
    let command = ["pack", "source", "bundle.kpak"];
    let first = scratch.cli(&command)?;
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let mut writer = PackWriter::new();
    writer.insert("a/b/c", b"\0\xff")?;
    writer.insert("a/b/d", [])?;
    writer.insert("z", b"abc")?;
    let archive = root.join("bundle.kpak");
    let expected = writer.finish()?;
    assert_eq!(fs::read(&archive)?, expected);
    let listing = scratch.cli(&["list", "bundle.kpak"])?;
    assert!(listing.status.success());
    assert_eq!(listing.stdout, b"2\ta/b/c\n0\ta/b/d\n3\tz\n");
    let unpack = ["unpack", "bundle.kpak", "restored"];
    assert!(scratch.cli(&unpack)?.status.success());
    assert_eq!(fs::read(root.join("restored/a/b/c"))?, b"\0\xff");
    assert_eq!(fs::read(root.join("restored/a/b/d"))?, b"");
    let second = root.join("second.kpak");
    pack_directory(root.join("restored"), &second)?;
    assert_eq!(fs::read(second)?, expected);

    fs::write(root.join("source/z"), b"changed")?;
    fs::write(root.join("restored/z"), b"keep")?;
    assert!(!scratch.cli(&command)?.status.success());
    assert_eq!(fs::read(archive)?, expected);
    assert!(!scratch.cli(&unpack)?.status.success());
    assert_eq!(fs::read(root.join("restored/z"))?, b"keep");
    assert!(!scratch.cli(&["pack"])?.status.success());
    Ok(())
}

#[test]
fn corrupt_archive_rejected_before_creating_destination() -> io::Result<()> {
    let scratch = Scratch::new()?;
    let mut writer = PackWriter::new();
    writer.insert("first", b"legitimate")?;
    writer.insert("zz/bad", b"second")?;
    let mut bytes = writer.finish()?;
    let index = bytes.len() - b"zz/badsecond".len();
    bytes[index..index + 2].copy_from_slice(b"..");
    fs::write(scratch.0.join("bad.kpak"), bytes)?;
    let result = scratch.cli(&["unpack", "bad.kpak", "output"])?;
    assert!(!result.status.success());
    assert!(!result.stderr.is_empty());
    assert!(!scratch.0.join("bad").exists());
    assert!(!scratch.0.join("output").exists());
    Ok(())
}

#[test]
fn filesystem_mount_reads_only_regular_files_and_detects_same_size_edits() -> io::Result<()> {
    let scratch = Scratch::new()?;
    let root = &scratch.0;
    fs::create_dir(root.join("dir"))?;
    let file = root.join("dir/demo");
    fs::write(&file, b"abc")?;
    assert!(FileMount::new(&file).is_err());
    let mut vfs = Vfs::new();
    vfs.mount("local", FileMount::new(root)?)?;
    vfs.enable_watching();
    assert!(vfs.read("local/dir").is_err());
    assert_eq!(&*vfs.read("local/dir/demo")?, b"abc");
    fs::write(&file, b"xyz")?;
    let changed = vfs.poll_changes();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].as_str(), "local/dir/demo");
    assert_eq!(&*vfs.read("local/dir/demo")?, b"xyz");
    assert!(vfs.poll_changes().is_empty());
    Ok(())
}

#[cfg(any(windows, unix))]
#[test]
fn links_are_refused_during_reads_packing_and_extraction() -> io::Result<()> {
    let scratch = Scratch::new()?;
    let outside = scratch.0.join("outside");
    let source = scratch.0.join("source");
    let link = source.join("link");
    fs::create_dir(&outside)?;
    fs::create_dir(&source)?;
    fs::write(outside.join("value"), b"keep")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link)?;
    #[cfg(windows)]
    match std::os::windows::fs::symlink_dir(&outside, &link) {
        // Non-developer Windows installations may lack symlink privileges.
        Err(e) if e.raw_os_error() == Some(1314) => return Ok(()),
        result => result?,
    }
    let mut vfs = Vfs::new();
    vfs.mount("", FileMount::new(&source)?)?;
    assert!(FileMount::new(&link).is_err());
    assert_eq!(
        vfs.read("link/value").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(pack_directory(&source, scratch.0.join("archive")).is_err());
    assert!(!scratch.0.join("archive").exists());
    let mut writer = PackWriter::new();
    writer.insert("value", b"replacement")?;
    let pack = Pack::from_vec(writer.finish()?)?;
    assert!(pack.unpack_to(link).is_err());
    assert_eq!(fs::read(outside.join("value"))?, b"keep");
    Ok(())
}

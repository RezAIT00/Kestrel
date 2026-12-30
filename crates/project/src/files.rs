//! Guarded scene I/O shared by the player and developer tools.
//! Callers own the destination choice. A new file cannot replace an existing
//! path, and an update compares the original bytes before publication.
use crate::Project;

pub type FileResult<T> = Result<T, Box<dyn std::error::Error>>;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_FILE: u64 = 16 * 1024 * 1024;

pub fn read(path: &Path) -> FileResult<String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    if !file.metadata()?.is_file() {
        return Err(format!("expected a file at {}", path.display()).into());
    }
    let mut data = String::new();
    (&mut file).take(MAX_FILE + 1).read_to_string(&mut data)?;
    if data.len() as u64 > MAX_FILE {
        return Err("maximum file size is 16 MiB".into());
    }
    Ok(data)
}

pub fn publish(path: &Path, data: &[u8], expected: Option<&str>) -> FileResult<()> {
    publish_bytes(path, data, expected.map(str::as_bytes))
}

/// Publish a new asset or replace an unchanged binary artifact atomically.
pub fn publish_bytes(path: &Path, data: &[u8], expected: Option<&[u8]>) -> FileResult<()> {
    let filename = path
        .file_name()
        .ok_or("choose a file name")?
        .to_string_lossy();
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    if !dir.as_os_str().is_empty() {
        fs::create_dir_all(dir)?;
    }
    let temp = dir.join(format!(".{filename}.{}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| -> FileResult<()> {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        if let Some(source) = expected {
            let metadata = fs::symlink_metadata(path)?;
            if !metadata.is_file()
                || metadata.len() != source.len() as u64
                || fs::read(path)? != source
            {
                return Err("scene changed outside this session. Reopen it before writing".into());
            }
            if metadata.permissions().readonly() {
                return Err("scene is read-only".into());
            }
            fs::set_permissions(&temp, metadata.permissions())?;
            fs::rename(&temp, path)?;
        } else {
            // Linking publishes the new file without overwriting an existing path.
            fs::hard_link(&temp, path)
                .map_err(|e| format!("could not create {}: {e}", path.display()))?;
        }
        Ok(())
    })();
    let _ = fs::remove_file(&temp);
    result
}

pub fn create(path: &Path, data: &str) -> FileResult<()> {
    publish(path, data.as_bytes(), None)
}

pub fn snapshot(p: &Project) -> FileResult<String> {
    let mut text = serde_json::to_string_pretty(&p.snapshot()?)?;
    if text.len() as u64 >= MAX_FILE {
        text = p.scene().to_snapshot_json()?;
    }
    text.push('\n');
    Ok(text)
}

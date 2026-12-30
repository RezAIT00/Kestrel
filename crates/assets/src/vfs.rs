use crate::AssetPath;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// A source of read-only blobs. Names passed to a mount exclude its prefix.
/// Return `NotFound` to let the next mount try.
pub trait Mount: Send + Sync {
    fn read(&self, path: &AssetPath) -> io::Result<Arc<[u8]>>;
}

/// A mutable overlay. Clones share the files, including with worker threads.
#[derive(Clone, Default)]
pub struct MemoryMount {
    files: Arc<RwLock<BTreeMap<AssetPath, Arc<[u8]>>>>,
}

impl MemoryMount {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace a complete file. Existing readers keep their snapshot.
    pub fn insert(&self, path: &str, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        let path = AssetPath::new(path)?;
        let data = Arc::from(bytes.as_ref());
        self.files
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, data);
        Ok(())
    }

    pub fn remove(&self, path: &str) -> io::Result<Option<Arc<[u8]>>> {
        let path = AssetPath::new(path)?;
        Ok(self
            .files
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&path))
    }
}

impl Mount for MemoryMount {
    fn read(&self, path: &AssetPath) -> io::Result<Arc<[u8]>> {
        self.files
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .cloned()
            .ok_or_else(|| missing(path))
    }
}

fn missing(path: &AssetPath) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("asset not found: {path}"))
}

/// Filesystem root for a trusted, stable directory tree. Links and special
/// files are refused. See the crate docs for concurrent filesystem limits.
#[derive(Clone, Debug)]
pub struct FileMount {
    pub(crate) root: PathBuf,
}

pub(crate) fn checked_metadata(path: &Path) -> io::Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    };
    #[cfg(not(windows))]
    let reparse = false;
    if reparse || (!metadata.is_file() && !metadata.is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing link or special file: {}", path.display()),
        ));
    }
    Ok(metadata)
}

impl FileMount {
    pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref();
        if !checked_metadata(root)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                root.display().to_string(),
            ));
        }
        Ok(Self {
            root: root.canonicalize()?,
        })
    }

    pub(crate) fn open(&self, name: &AssetPath) -> io::Result<fs::File> {
        let mut path = self.root.clone();
        checked_metadata(&path)?;
        let mut parts = name.as_str().split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            let metadata = checked_metadata(&path)?;
            if parts.peek().is_none() && !metadata.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    name.to_string(),
                ));
            }
        }
        if !path.canonicalize()?.starts_with(&self.root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "outside mount root",
            ));
        }
        fs::File::open(path)
    }
}

impl Mount for FileMount {
    fn read(&self, path: &AssetPath) -> io::Result<Arc<[u8]>> {
        use io::Read;
        let mut bytes = Vec::new();
        self.open(path)?.read_to_end(&mut bytes)?;
        Ok(bytes.into())
    }
}

type Snapshot = Result<Arc<[u8]>, io::ErrorKind>;
type Observations = Arc<Mutex<BTreeMap<AssetPath, Snapshot>>>;

/// Layered virtual filesystem. The most recently mounted matching layer wins.
/// Clones share mounts and any enabled change tracking, but have independent
/// mount lists. Configure the layers before cloning into workers.
#[derive(Clone, Default)]
pub struct Vfs {
    layers: Vec<(String, Arc<dyn Mount>)>,
    observations: Option<Observations>,
}

impl Vfs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use `""` for the root, or a path such as `"textures/ui"` without a final slash.
    pub fn mount(&mut self, prefix: &str, source: impl Mount + 'static) -> io::Result<()> {
        let prefix = if prefix.is_empty() {
            String::new()
        } else {
            format!("{}/", AssetPath::new(prefix)?)
        };
        self.layers.push((prefix, Arc::new(source)));
        Ok(())
    }

    pub fn read(&self, path: &str) -> io::Result<Arc<[u8]>> {
        let path = AssetPath::new(path)?;
        let result = self.lookup(&path);
        if let Some(observations) = &self.observations {
            observations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(path)
                .or_insert_with(|| snapshot(&result));
        }
        result
    }

    fn lookup(&self, path: &AssetPath) -> io::Result<Arc<[u8]>> {
        for (prefix, mount) in self.layers.iter().rev() {
            let Some(local) = path.as_str().strip_prefix(prefix) else {
                continue;
            };
            let result = if prefix.is_empty() {
                mount.read(path)
            } else {
                mount.read(&AssetPath::new(local)?)
            };
            match result {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                other => return other,
            }
        }
        Err(missing(path))
    }

    /// Retain the first snapshot of every subsequent read, including misses.
    /// Intended for development builds that can afford one copy of each file.
    pub fn enable_watching(&mut self) {
        self.observations.get_or_insert_with(Default::default);
    }

    /// Re-read watched names and return those whose contents or error kind
    /// changed since the last poll. Use a single poller and fan out the result
    /// to all relevant asset stores. No reliance on timestamps or sleeps.
    pub fn poll_changes(&self) -> Vec<AssetPath> {
        let Some(observations) = &self.observations else {
            return Vec::new();
        };
        let names: Vec<_> = observations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        let mut changed = Vec::new();
        for name in names {
            // Never call user-provided Mount methods while holding the lock.
            let current = snapshot(&self.lookup(&name));
            let mut watched = observations.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(previous) = watched.get_mut(&name)
                && *previous != current
            {
                *previous = current;
                changed.push(name);
            }
        }
        changed
    }

    /// Drop one retained snapshot. Reading the name again resumes tracking it.
    pub fn unwatch(&self, path: &str) {
        if let Some(observations) = &self.observations {
            observations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(path);
        }
    }
}

fn snapshot(result: &io::Result<Arc<[u8]>>) -> Snapshot {
    result.as_ref().map(Arc::clone).map_err(io::Error::kind)
}

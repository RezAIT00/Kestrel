use crate::{AssetPath, FileMount, Mount, vfs::checked_metadata};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::ops::{Bound, Range};
use std::path::Path;
use std::sync::Arc;

const HEADER: &[u8; 8] = b"KPAK\x01\0\0\0";
const MAX_ENTRIES: usize = 1_000_000;

fn corrupt(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}

/// Deterministic in-memory builder for small and generated packs. Use
/// [`pack_directory`] for streaming a filesystem tree.
#[derive(Default)]
pub struct PackWriter {
    entries: BTreeMap<AssetPath, Vec<u8>>,
}

impl PackWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Duplicate names and file/directory conflicts are errors in either order.
    pub fn insert(&mut self, path: &str, data: impl Into<Vec<u8>>) -> io::Result<()> {
        let name = AssetPath::new(path)?;
        let prefix = format!("{name}/");
        let has_children = self
            .entries
            .range::<str, _>((Bound::Included(prefix.as_str()), Bound::Unbounded))
            .next()
            .is_some_and(|(key, _)| key.as_str().starts_with(&prefix));
        if self.entries.contains_key(&name)
            || has_children
            || name.parents().any(|dir| self.entries.contains_key(dir))
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("conflicting entry: {name}"),
            ));
        }
        if self.entries.len() == MAX_ENTRIES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too many pack entries",
            ));
        }
        self.entries.insert(name, data.into());
        Ok(())
    }

    pub fn write_to(&self, mut output: impl Write) -> io::Result<()> {
        write_header(&mut output, self.entries.len())?;
        for (name, data) in &self.entries {
            write_entry(&mut output, name, data.len() as u64)?;
            output.write_all(data)?;
        }
        Ok(())
    }

    pub fn finish(self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.write_to(&mut bytes)?;
        Ok(bytes)
    }
}

fn write_header(output: &mut impl Write, count: usize) -> io::Result<()> {
    // Both builders enforce MAX_ENTRIES at insertion.
    output.write_all(HEADER)?;
    output.write_all(&(count as u32).to_le_bytes())
}

fn write_entry(output: &mut impl Write, name: &AssetPath, len: u64) -> io::Result<()> {
    let path = name.as_str().as_bytes();
    // Validated names are at most 4096 bytes.
    output.write_all(&(path.len() as u16).to_le_bytes())?;
    output.write_all(&len.to_le_bytes())?;
    output.write_all(path)
}

/// Pack a trusted directory tree, streaming regular file data to a new file.
/// The destination's parent must exist. Empty directories are omitted.
pub fn pack_directory(source: impl AsRef<Path>, output: impl AsRef<Path>) -> io::Result<()> {
    let mount = FileMount::new(source)?;
    let mut names = BTreeSet::new();
    collect_files(&mount.root, "", &mut names)?;
    let mut writer = BufWriter::new(File::create_new(output)?);
    write_header(&mut writer, names.len())?;
    for name in names {
        let mut file = mount.open(&name)?;
        let expected = file.metadata()?.len();
        write_entry(&mut writer, &name, expected)?;
        if io::copy(&mut file, &mut writer)? != expected {
            return Err(io::Error::other(format!(
                "file size changed while packing {name}"
            )));
        }
    }
    writer.flush()
}

fn collect_files(root: &Path, prefix: &str, names: &mut BTreeSet<AssetPath>) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let file_name = entry
            .file_name()
            .into_string()
            .map_err(|_| corrupt("non-UTF-8 file name"))?;
        let name = AssetPath::new(&format!("{prefix}{file_name}"))?;
        let path = entry.path();
        if checked_metadata(&path)?.is_dir() {
            collect_files(&path, &format!("{name}/"), names)?;
        } else if !names.insert(name) || names.len() > MAX_ENTRIES {
            return Err(corrupt("duplicate name or too many pack entries"));
        }
    }
    Ok(())
}

/// Validated KPAK archive. Only names and offsets are indexed. Entry payloads
/// returned by [`Self::get`] and [`Self::entries`] borrow the original buffer.
#[derive(Debug)]
pub struct Pack<'a> {
    bytes: Cow<'a, [u8]>,
    index: BTreeMap<AssetPath, Range<usize>>,
}

impl<'a> Pack<'a> {
    /// Parse the whole index before exposing any entries.
    pub fn open(bytes: &'a [u8]) -> io::Result<Self> {
        Self::parse(Cow::Borrowed(bytes))
    }

    /// Move a buffer into a pack, suitable for mounting in a VFS.
    pub fn from_vec(bytes: Vec<u8>) -> io::Result<Pack<'static>> {
        Pack::parse(Cow::Owned(bytes))
    }

    fn parse(bytes: Cow<'a, [u8]>) -> io::Result<Self> {
        let mut input = bytes.as_ref();
        if take(&mut input, HEADER.len())? != HEADER {
            return Err(corrupt("invalid pack magic, version or flags"));
        }
        let count = u32::from_le_bytes(number(&mut input)?) as usize;
        // Even an empty file needs ten bytes of lengths and one name byte.
        if count > MAX_ENTRIES || count > input.len() / 11 {
            return Err(corrupt("invalid pack entry count"));
        }
        let mut index = BTreeMap::new();
        for _ in 0..count {
            let path_len = u16::from_le_bytes(number(&mut input)?) as usize;
            let size = usize::try_from(u64::from_le_bytes(number(&mut input)?))
                .map_err(|_| corrupt("entry too large for this platform"))?;
            let path = std::str::from_utf8(take(&mut input, path_len)?)
                .map_err(|_| corrupt("invalid UTF-8 in pack name"))?;
            let name = AssetPath::new(path).map_err(|e| corrupt(e.to_string()))?;
            // A file that conflicts with a directory must sort before any of
            // that directory's children, but might not immediately precede one.
            if index
                .last_key_value()
                .is_some_and(|(last, _)| last >= &name)
                || name.parents().any(|dir| index.contains_key(dir))
            {
                return Err(corrupt(format!(
                    "unsorted or conflicting pack entry: {name}"
                )));
            }
            let start = bytes.len() - input.len();
            take(&mut input, size)?;
            index.insert(name, start..bytes.len() - input.len());
        }
        if !input.is_empty() {
            return Err(corrupt("trailing bytes after pack entries"));
        }
        Ok(Self { bytes, index })
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        let range = self.index.get(name)?;
        Some(&self.bytes[range.clone()])
    }

    pub fn entries(&self) -> impl ExactSizeIterator<Item = (&str, &[u8])> {
        self.index
            .iter()
            .map(|(name, range)| (name.as_str(), &self.bytes[range.clone()]))
    }

    /// Extract into a **new** directory. No existing file or directory is
    /// overwritten. An I/O error can leave a partially extracted directory.
    pub fn unpack_to(&self, destination: impl AsRef<Path>) -> io::Result<()> {
        let destination = destination.as_ref();
        fs::create_dir(destination)?;
        let root = destination.canonicalize()?;
        let mut created = BTreeSet::new();
        for (name, range) in &self.index {
            let mut path = root.clone();
            for dir in name.parents() {
                // Rebuild with individual components for verbatim Windows roots.
                path.push(dir.rsplit('/').next().expect("nonempty asset path"));
                if created.insert(dir) {
                    // Exclusive creation also rejects case/alias collisions on disk.
                    fs::create_dir(&path)?;
                } else if !checked_metadata(&path)?.is_dir() {
                    return Err(corrupt(format!("invalid output directory: {dir}")));
                }
            }
            path.push(
                name.as_str()
                    .rsplit('/')
                    .next()
                    .expect("nonempty asset path"),
            );
            let mut file = File::create_new(path)?;
            file.write_all(&self.bytes[range.clone()])?;
        }
        Ok(())
    }
}

impl Mount for Pack<'_> {
    /// VFS blobs have shared ownership. For zero-copy access use [`Pack::get`].
    fn read(&self, path: &AssetPath) -> io::Result<Arc<[u8]>> {
        self.get(path.as_str())
            .map(Arc::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.to_string()))
    }
}

fn take<'a>(input: &mut &'a [u8], count: usize) -> io::Result<&'a [u8]> {
    let (head, tail) = input
        .split_at_checked(count)
        .ok_or_else(|| corrupt("truncated pack entry"))?;
    *input = tail;
    Ok(head)
}

fn number<const N: usize>(input: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    bytes.copy_from_slice(take(input, N)?);
    Ok(bytes)
}

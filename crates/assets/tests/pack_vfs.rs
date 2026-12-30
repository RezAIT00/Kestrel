use kestrel_assets::{AssetPath, Assets, MemoryMount, Mount, Pack, PackWriter, Vfs};
use std::io;
use std::sync::Arc;

// Independent fixture writer deliberately allows malformed names and ordering.
fn fixture(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut data = b"KPAK\x01\0\0\0".to_vec();
    data.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (name, value) in entries {
        data.extend_from_slice(&(name.len() as u16).to_le_bytes());
        data.extend_from_slice(&(value.len() as u64).to_le_bytes());
        data.extend_from_slice(name);
        data.extend_from_slice(value);
    }
    data
}

#[test]
fn bad_names_rejected_at_all_entry_points() {
    let mem = MemoryMount::new();
    let mut vfs = Vfs::new();
    let mut writer = PackWriter::new();
    let mut assets = Assets::<()>::new();
    for name in [
        "",
        ".",
        "..",
        "a/../b",
        "a/./b",
        "a//b",
        "/root",
        "tail/",
        "sub/.",
        r"C:\data",
        "C:relative",
        "dir/evil:stream",
        r"\\server\share",
        r"a\..\b",
        "x\0y",
        "x\ny",
        "x\ty",
        "a|b",
        "a*",
        "a?",
        "a<",
        "a>",
        "a\"",
        "CON",
        "con .txt",
        "dir/nul.cfg",
        "COM1",
        "aux.bin",
        "Lpt³.wav",
        "conout$",
        "x./y",
        "x /y",
        "a/.. ",
        &"x".repeat(256),
        &format!("{}y", "x/".repeat(128)),
        &format!("{}x", format!("{}/", "a".repeat(255)).repeat(16)),
    ] {
        assert!(AssetPath::new(name).is_err(), "{name:?}");
        assert!(mem.insert(name, []).is_err());
        if !name.is_empty() {
            assert!(vfs.mount(name, mem.clone()).is_err());
        }
        assert_eq!(
            vfs.read(name).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(assets.request(name).is_err());
        assert!(assets.invalidate(name).is_err());
        assert!(writer.insert(name, []).is_err());
        assert!(Pack::open(&fixture(&[(name.as_bytes(), b"data")])).is_err());
    }
    for name in [
        ".hidden",
        "audio/München.ogg",
        "prng",
        "com10",
        "a...b",
        "two words",
    ] {
        assert_eq!(AssetPath::new(name).unwrap().as_str(), name);
    }
    assert!(assets.is_empty());
}

#[test]
fn stable_wire_format_zero_copy_binary_and_empty_data() -> io::Result<()> {
    let expected = fixture(&[(b"a", b""), (b"z/nested", b"a\0\xff")]);
    let mut writer = PackWriter::new();
    writer.insert("z/nested", b"a\0\xff")?;
    writer.insert("a", [])?;
    let bytes = writer.finish()?;
    assert_eq!(bytes, expected);
    let pack = Pack::open(&bytes)?;
    assert_eq!(pack.len(), 2);
    assert_eq!(pack.get("missing"), None);
    assert_eq!(pack.get("a"), Some([].as_slice()));
    let region = pack.get("z/nested").unwrap();
    assert_eq!(region, b"a\0\xff");
    assert_eq!(region.as_ptr(), bytes[bytes.len() - 3..].as_ptr());
    assert_eq!(
        pack.entries().map(|(n, _)| n).collect::<Vec<_>>(),
        ["a", "z/nested"]
    );
    assert!(Pack::open(&PackWriter::new().finish()?)?.is_empty());
    Ok(())
}

#[test]
fn reader_rejects_truncation_trailing_data_bad_lengths_flags_and_aliases() {
    let good = fixture(&[(b"alpha", b"data"), (b"beta", b"second")]);
    for end in 0..good.len() {
        assert!(Pack::open(&good[..end]).is_err(), "accepted prefix {end}");
    }
    let mut trailing = good.clone();
    trailing.push(0);
    assert!(Pack::open(&trailing).is_err());
    for offset in [0, 4, 7, 8, 12, 14] {
        let mut corrupted = good.clone();
        let count = match offset {
            8 => 4,
            12 => 2,
            14 => 8,
            _ => 1,
        };
        corrupted[offset..offset + count].fill(255);
        assert!(Pack::open(&corrupted).is_err(), "offset {offset}");
    }
    for bad in [
        fixture(&[(b"\xff", b"")]),
        fixture(&[(b"a", b""), (b"a", b"x")]),
        fixture(&[(b"b", b"x"), (b"a", b"")]),
        fixture(&[(b"a", b""), (b"a-", b""), (b"a/b", b"")]),
    ] {
        assert_eq!(
            Pack::open(&bad).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn writer_refuses_conflicts_without_replacing_an_entry() -> io::Result<()> {
    let mut writer = PackWriter::new();
    writer.insert("d/a", b"value")?;
    assert!(writer.insert("d/a", b"new").is_err());
    assert!(writer.insert("d/a/b", []).is_err());
    assert!(writer.insert("d", []).is_err());
    writer.insert("d/a2", [])?;
    let pack = Pack::from_vec(writer.finish()?)?;
    assert_eq!(pack.len(), 2);
    assert_eq!(pack.get("d/a").unwrap(), b"value");
    Ok(())
}

#[test]
fn overlay_matches_whole_components_and_only_falls_back_on_not_found() -> io::Result<()> {
    struct Denied;
    impl Mount for Denied {
        fn read(&self, _: &AssetPath) -> io::Result<Arc<[u8]>> {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
    let base = Pack::from_vec(fixture(&[(b"fonts/title", b"base")]))?;
    let overlay = MemoryMount::new();
    overlay.insert("title", b"one")?;
    let mut vfs = Vfs::new();
    vfs.mount("", base)?;
    vfs.mount("fonts", overlay.clone())?;
    let saved = vfs.read("fonts/title")?;
    assert!(vfs.read("fontstitle").is_err());
    assert!(vfs.read("title").is_err());
    overlay.insert("title", b"two")?;
    assert_eq!(&*saved, b"one");
    assert_eq!(&*vfs.read("fonts/title")?, b"two");
    overlay.remove("title")?;
    assert_eq!(&*vfs.read("fonts/title")?, b"base");
    vfs.mount("fonts", Denied)?;
    assert_eq!(
        vfs.read("fonts/title").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    Ok(())
}

#[test]
fn polling_snapshots_are_shared_sorted_and_optional() -> io::Result<()> {
    let memory = MemoryMount::new();
    let mut vfs = Vfs::new();
    vfs.mount("", memory.clone())?;
    assert!(vfs.read("untracked").is_err());
    vfs.enable_watching();
    let worker = vfs.clone();
    for name in ["z", "a"] {
        assert!(worker.read(name).is_err());
    }
    for name in ["z", "a", "untracked"] {
        memory.insert(name, b"x")?;
    }
    assert_eq!(
        vfs.poll_changes()
            .iter()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        ["a", "z"]
    );
    memory.insert("a", b"x")?;
    assert!(worker.poll_changes().is_empty());
    vfs.unwatch("z");
    memory.insert("z", b"y")?;
    assert!(worker.poll_changes().is_empty());
    Ok(())
}

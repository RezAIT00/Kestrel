use kestrel_assets::{Assets, Completion, LoadContext, LoadState, MemoryMount, Vfs};
use std::io;

#[test]
fn generations_are_scoped_to_the_store_without_asset_trait_bounds() {
    struct Texture(u32);
    let mut textures = Assets::new();
    let mut other = Assets::new();
    let first = textures.insert(Texture(1));
    let foreign = other.insert(Texture(2));
    assert_ne!(first, foreign);
    assert!(textures.remove(foreign).is_none());
    assert_eq!(textures.remove(first).unwrap().0, 1);
    let second = textures.insert(Texture(3));
    assert_ne!(first, second);
    assert!(textures.state(first).is_none());
    assert!(textures.get(foreign).is_none());
    assert!(textures.remove(first).is_none());
    assert_eq!(textures.len(), 1);
    assert_eq!(
        textures.iter().map(|(k, v)| (k, v.0)).collect::<Vec<_>>(),
        [(second, 3)]
    );
    assert_eq!(textures.revision(second), Some(1));
    assert!(textures.get_mut(first).is_none());
    textures.get_mut(second).unwrap().0 = 4;
    assert_eq!(textures.get(second).unwrap().0, 4);
    assert_eq!(textures.revision(second), Some(2));
    assert_eq!(textures.path(second), None);
}

#[test]
fn only_attempts_older_than_a_dependency_change_are_retried() -> io::Result<()> {
    let mut assets = Assets::new();
    let old = assets.request("old")?;
    let fresh = assets.request("fresh")?;
    let mut older = assets.next_load().unwrap();
    assets.invalidate("shared")?;
    let mut newer = assets.next_load().unwrap();
    older.depend_on("shared")?;
    newer.depend_on("shared")?;
    assert_eq!(assets.finish(newer.complete(Ok(2))), Completion::Published);
    assert_eq!(assets.finish(older.complete(Ok(1))), Completion::Superseded);
    assert_eq!(assets.get(fresh), Some(&2));
    assert_eq!(assets.get(old), None);
    let mut retry = assets.next_load().unwrap();
    retry.depend_on("shared")?;
    assert_eq!(assets.finish(retry.complete(Ok(2))), Completion::Published);
    Ok(())
}

#[test]
fn late_completions_cannot_overwrite_new_attempts_or_recycled_slots() -> io::Result<()> {
    let mut assets = Assets::new();
    let key = assets.request("tree")?;
    assert_eq!(assets.request("tree")?, key);
    assert_eq!(assets.state(key), Some(&LoadState::Queued));
    assert_eq!(assets.revision(key), Some(0));
    let stale = assets.next_load().unwrap();
    assert_eq!(assets.state(key), Some(&LoadState::Loading));
    assert!(assets.next_load().is_none());
    assets.invalidate("tree")?;
    let current = assets.next_load().unwrap();
    assert_eq!(assets.finish(stale.complete(Ok(1))), Completion::Superseded);
    assert_eq!(assets.state(key), Some(&LoadState::Loading));
    assert_eq!(
        assets.finish(current.complete(Ok(2))),
        Completion::Published
    );
    assert_eq!(assets.get(key), Some(&2));

    assets.invalidate("tree")?;
    let late = assets.next_load().unwrap();
    assets.invalidate("tree")?;
    let newest = assets.next_load().unwrap();
    assets.finish(newest.complete(Ok(3)));
    assert_eq!(
        assets.finish(late.complete(Err(io::Error::other("old")))),
        Completion::Superseded
    );
    assert_eq!(assets.get(key), Some(&3));
    assert_eq!(assets.revision(key), Some(2));

    assets.invalidate("tree")?;
    let dead = assets.next_load().unwrap();
    assert_eq!(assets.remove(key), Some(3));
    let new_key = assets.request("tree")?;
    assert_ne!(key, new_key);
    let fresh = assets.next_load().unwrap();
    assert_eq!(assets.finish(dead.complete(Ok(4))), Completion::Superseded);
    assert_eq!(assets.get(new_key), None);
    assert_eq!(assets.finish(fresh.complete(Ok(5))), Completion::Published);
    assert_eq!(assets.get(new_key), Some(&5));
    Ok(())
}

#[test]
fn removing_queued_work_drops_it_and_detaches_old_edges() -> io::Result<()> {
    let mut assets = Assets::<()>::new();
    let a = assets.request("a")?;
    let b = assets.request("b")?;
    assert!(assets.remove(a).is_none());
    assert!(assets.handle("a").is_none());
    assert!(!assets.contains(a));
    let mut job = assets.next_load().unwrap();
    assert_eq!(job.handle(), b);
    job.depend_on("metadata")?;
    assets.finish(job.complete(Ok(())));
    assert_eq!(assets.remove(b), Some(()));
    assert!(assets.is_empty());
    let new_b = assets.request("b")?;
    assert_ne!(b, new_b);
    assert!(assets.invalidate("metadata")?.is_empty());
    Ok(())
}

#[test]
fn transitive_invalidation_is_deterministic_and_handles_cycles_and_diamonds() -> io::Result<()> {
    let mut assets = Assets::new();
    let d = assets.request("d")?;
    let c = assets.request("c")?;
    let b = assets.request("b")?;
    let a = assets.request("a")?;
    while let Some(mut job) = assets.next_load() {
        match job.path() {
            "d" => {
                job.depend_on("c")?;
                job.depend_on("b")?;
            }
            "b" | "c" => {
                job.depend_on("a")?;
                job.depend_on("a")?;
            }
            "a" => {
                job.depend_on("leaf")?;
                job.depend_on("d")?;
            }
            _ => unreachable!(),
        }
        assets.finish(job.complete(Ok(())));
    }
    assert_eq!(assets.invalidate("leaf")?, [a, b, c, d]);
    assert_eq!(assets.invalidate("leaf")?, [a, b, c, d]);
    for expected in [a, b, c, d] {
        let job = assets.next_load().unwrap();
        assert_eq!(job.handle(), expected);
        assert_eq!(assets.finish(job.complete(Ok(()))), Completion::Published);
    }
    assert!(assets.next_load().is_none());
    assert!(assets.invalidate("leaf")?.is_empty());
    assert_eq!(assets.invalidate("a")?, [a]);
    Ok(())
}

#[test]
fn first_load_retries_if_its_new_dependency_changed_in_flight() -> io::Result<()> {
    let mut assets = Assets::new();
    let a = assets.request("a")?;
    let b = assets.request("b")?;
    let mut job = assets.next_load().unwrap();
    let mut user = assets.next_load().unwrap();
    user.depend_on("a")?;
    assert!(assets.invalidate("leaf")?.is_empty());
    job.depend_on("leaf")?;
    assert!(job.depend_on("../bad").is_err());
    assert_eq!(assets.finish(job.complete(Ok(0))), Completion::Superseded);
    assert_eq!(assets.finish(user.complete(Ok(0))), Completion::Superseded);
    assert_eq!(assets.state(a), Some(&LoadState::Queued));
    assert_eq!(assets.state(b), Some(&LoadState::Queued));
    assert_eq!(assets.get(a), None);
    assert_eq!(assets.next_load().unwrap().handle(), a);
    assert_eq!(assets.next_load().unwrap().handle(), b);
    Ok(())
}

fn decode(context: &mut LoadContext<'_>, data: &[u8]) -> io::Result<u8> {
    assert_eq!(context.path(), "scene");
    let name = std::str::from_utf8(data).map_err(io::Error::other)?;
    let input = context.read(name)?;
    input
        .first()
        .copied()
        .ok_or_else(|| io::Error::other("empty file"))
}

#[test]
fn hot_reload_retains_good_value_tracks_missing_inputs_and_replaces_old_edges() -> io::Result<()> {
    let memory = MemoryMount::new();
    let mut vfs = Vfs::new();
    vfs.mount("", memory.clone())?;
    vfs.enable_watching();
    let mut assets = Assets::new();
    let scene = assets.request("scene")?;
    let reload = |assets: &mut Assets<u8>| -> io::Result<Completion> {
        for changed in vfs.poll_changes() {
            assets.invalidate(changed.as_str())?;
        }
        let events = assets.load_pending(&vfs, decode);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, scene);
        Ok(events[0].1)
    };
    assert_eq!(reload(&mut assets)?, Completion::Failed);
    assert!(assets.get(scene).is_none());
    memory.insert("scene", b"old")?;
    memory.insert("old", [1])?;
    assert_eq!(reload(&mut assets)?, Completion::Published);
    assert_eq!(assets.get(scene), Some(&1));
    memory.insert("scene", b"new")?;
    assert_eq!(reload(&mut assets)?, Completion::Failed);
    assert_eq!(assets.get(scene), Some(&1));
    let deps = assets.dependencies(scene).unwrap();
    assert!(deps.contains("old") && deps.contains("new"));

    memory.insert("new", [])?;
    assert_eq!(reload(&mut assets)?, Completion::Failed);
    assert_eq!(
        assets.state(scene),
        Some(&LoadState::Failed("empty file".into()))
    );
    assert_eq!(assets.revision(scene), Some(1));
    assert_eq!(assets.get(scene), Some(&1));
    memory.insert("new", [2])?;
    assert_eq!(reload(&mut assets)?, Completion::Published);
    assert_eq!(assets.get(scene), Some(&2));
    assert_eq!(assets.revision(scene), Some(2));
    assert!(assets.invalidate("old")?.is_empty());
    memory.remove("new")?;
    assert_eq!(reload(&mut assets)?, Completion::Failed);
    assert_eq!(assets.get(scene), Some(&2));
    assert!(vfs.poll_changes().is_empty());
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn native_worker_loads_off_thread_and_publishes_only_when_finished() -> io::Result<()> {
    use kestrel_assets::AssetWorker;
    let memory = MemoryMount::new();
    memory.insert("scene", b"file")?;
    memory.insert("file", [17])?;
    let mut vfs = Vfs::new();
    vfs.mount("", memory.clone())?;
    vfs.enable_watching();
    let caller = std::thread::current().id();
    let worker = AssetWorker::spawn(vfs.clone(), move |ctx, data| {
        assert_ne!(caller, std::thread::current().id());
        decode(ctx, data)
    })?;
    let mut assets = Assets::new();
    let key = assets.request("scene")?;
    worker.submit(assets.next_load().unwrap()).unwrap();
    let result = worker.recv().unwrap();
    assert_eq!(result.handle(), key);
    assert!(assets.get(key).is_none());
    assert_eq!(assets.state(key), Some(&LoadState::Loading));
    assert_eq!(assets.finish(result), Completion::Published);
    assert_eq!(assets.get(key), Some(&17));

    memory.insert("file", [])?;
    for path in vfs.poll_changes() {
        assets.invalidate(path.as_str())?;
    }
    assert_eq!(assets.get(key), Some(&17));
    worker.submit(assets.next_load().unwrap()).unwrap();
    assert_eq!(assets.get(key), Some(&17));
    assert_eq!(assets.finish(worker.recv().unwrap()), Completion::Failed);
    assert_eq!(assets.get(key), Some(&17));
    Ok(())
}

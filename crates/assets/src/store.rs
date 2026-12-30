use crate::{AssetPath, Vfs};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Key {
    store: u64,
    index: usize,
    generation: u64,
}

/// A process-local, non-owning reference to one generation of a typed slot.
/// Handles are comparable, hashable and copyable regardless of `T`.
pub struct Handle<T>(Key, PhantomData<fn() -> T>);

impl<T> Copy for Handle<T> {}
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Handle").field(&self.0).finish()
    }
}
impl<T> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state)
    }
}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T> Eq for Handle<T> {}
impl<T> PartialOrd for Handle<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<T> Ord for Handle<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}

/// Status of the latest attempt, independent of the last good value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadState {
    Queued,
    Loading,
    Ready,
    Failed(String),
}

/// The effect of attempting to publish a result.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Completion {
    Published,
    Failed,
    /// Removed, invalidated, superseded, or submitted to the wrong store.
    Superseded,
}

struct Record<T> {
    path: Option<AssetPath>,
    value: Option<T>,
    revision: u64,
    state: LoadState,
    good_dependencies: BTreeSet<AssetPath>,
    watched: BTreeSet<AssetPath>,
}

struct Slot<T> {
    generation: u64,
    record: Option<Record<T>>,
}

/// Typed storage, path cache, reverse dependency graph and load queue.
/// All publication takes place through exclusive access to this store.
pub struct Assets<T> {
    id: u64,
    slots: Vec<Slot<T>>,
    free: Vec<usize>,
    len: usize,
    by_path: BTreeMap<AssetPath, Handle<T>>,
    dependents: BTreeMap<AssetPath, BTreeSet<AssetPath>>,
    queue: VecDeque<Handle<T>>,
    active: BTreeMap<Handle<T>, u64>,
    // A decoder can discover dependencies after dispatch. For each changed
    // input, remember the first ticket that could have seen the change.
    changed: BTreeMap<AssetPath, u64>,
    next_ticket: u64,
}

impl<T> Default for Assets<T> {
    fn default() -> Self {
        static NEXT_STORE: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_STORE
            .fetch_update(Relaxed, Relaxed, |id| id.checked_add(1))
            .expect("asset store IDs exhausted");
        Self {
            id,
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
            by_path: BTreeMap::new(),
            dependents: BTreeMap::new(),
            queue: VecDeque::new(),
            active: BTreeMap::new(),
            changed: BTreeMap::new(),
            next_ticket: 0,
        }
    }
}

impl<T> Assets<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Includes live handles still waiting for their first successful load.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn allocate(&mut self, path: Option<AssetPath>, value: Option<T>) -> Handle<T> {
        let index = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 0,
                record: None,
            });
            self.slots.len() - 1
        });
        let slot = &mut self.slots[index];
        let ready = value.is_some();
        slot.record = Some(Record {
            path,
            value,
            revision: u64::from(ready),
            state: if ready {
                LoadState::Ready
            } else {
                LoadState::Queued
            },
            good_dependencies: BTreeSet::new(),
            watched: BTreeSet::new(),
        });
        self.len += 1;
        Handle(
            Key {
                store: self.id,
                index,
                generation: slot.generation,
            },
            PhantomData,
        )
    }

    fn record(&self, handle: Handle<T>) -> Option<&Record<T>> {
        let key = handle.0;
        if key.store != self.id {
            return None;
        }
        let slot = self.slots.get(key.index)?;
        if slot.generation != key.generation {
            return None;
        }
        slot.record.as_ref()
    }

    /// Insert an immediately available, unnamed asset.
    pub fn insert(&mut self, value: T) -> Handle<T> {
        self.allocate(None, Some(value))
    }

    pub fn contains(&self, handle: Handle<T>) -> bool {
        self.record(handle).is_some()
    }

    /// The last good value remains readable while reloading and after errors.
    pub fn get(&self, handle: Handle<T>) -> Option<&T> {
        self.record(handle)?.value.as_ref()
    }

    /// Grant mutable access and advance the revision. For file-backed values
    /// the next successful reload will replace any local edits.
    pub fn get_mut(&mut self, handle: Handle<T>) -> Option<&mut T> {
        self.record(handle)?;
        let record = self.slots[handle.0.index].record.as_mut()?;
        let value = record.value.as_mut()?;
        record.revision = record.revision.saturating_add(1);
        Some(value)
    }

    /// Current values in slot order. Pending first loads have no value.
    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            let value = slot.record.as_ref()?.value.as_ref()?;
            let key = Key {
                store: self.id,
                index,
                generation: slot.generation,
            };
            Some((Handle(key, PhantomData), value))
        })
    }

    /// Zero before the first publication. Advances on successful publication
    /// and mutable access, including during a pending reload.
    pub fn revision(&self, handle: Handle<T>) -> Option<u64> {
        Some(self.record(handle)?.revision)
    }

    pub fn state(&self, handle: Handle<T>) -> Option<&LoadState> {
        Some(&self.record(handle)?.state)
    }

    pub fn path(&self, handle: Handle<T>) -> Option<&str> {
        Some(self.record(handle)?.path.as_ref()?.as_str())
    }

    pub fn handle(&self, path: &str) -> Option<Handle<T>> {
        self.by_path.get(path).copied()
    }

    /// Direct paths watched for invalidation, including missing dependencies
    /// from the latest failed attempt and inputs of the last successful load.
    pub fn dependencies(&self, handle: Handle<T>) -> Option<&BTreeSet<AssetPath>> {
        Some(&self.record(handle)?.watched)
    }

    /// Evict a slot and cancel outstanding work. Returns the last good value,
    /// if any. A pending first load is removed even though it returns `None`.
    pub fn remove(&mut self, handle: Handle<T>) -> Option<T> {
        self.record(handle)?;
        let slot = &mut self.slots[handle.0.index];
        let record = slot.record.take()?;
        // Retire the slot permanently on overflow instead of reviving an old handle.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(handle.0.index);
        }
        self.len -= 1;
        self.end_attempt(handle);
        if let Some(path) = record.path {
            self.by_path.remove(&path);
            self.unlink(&path, &record.watched);
            if record.state == LoadState::Queued {
                self.queue.retain(|h| *h != handle);
            }
        }
        record.value
    }

    fn end_attempt(&mut self, handle: Handle<T>) {
        self.active.remove(&handle);
        if self.active.is_empty() {
            self.changed.clear();
        }
    }

    fn unlink(&mut self, path: &AssetPath, old: &BTreeSet<AssetPath>) {
        for input in old {
            if let Some(users) = self.dependents.get_mut(input) {
                users.remove(path);
                if users.is_empty() {
                    self.dependents.remove(input);
                }
            }
        }
    }

    /// Cache a name and queue its initial load once. Repeated requests return
    /// the same handle. Use [`Self::invalidate`] to retry or force a reload.
    pub fn request(&mut self, path: &str) -> io::Result<Handle<T>> {
        if let Some(handle) = self.handle(path) {
            return Ok(handle);
        }
        let path = AssetPath::new(path)?;
        let handle = self.allocate(Some(path.clone()), None);
        self.by_path.insert(path, handle);
        self.queue.push_back(handle);
        Ok(handle)
    }

    /// Breadth-first, cycle-safe invalidation of a source and all transitive
    /// dependents. Repeated notifications coalesce while work is queued.
    pub fn invalidate(&mut self, path: &str) -> io::Result<Vec<Handle<T>>> {
        Ok(self.invalidate_path(AssetPath::new(path)?))
    }

    fn invalidate_path(&mut self, path: AssetPath) -> Vec<Handle<T>> {
        let mut pending = VecDeque::from([path]);
        let mut visited = BTreeSet::new();
        let mut affected = Vec::new();
        while let Some(name) = pending.pop_front() {
            if !visited.insert(name.clone()) {
                continue;
            }
            if let Some(users) = self.dependents.get(&name) {
                pending.extend(users.iter().cloned());
            }
            if let Some(&handle) = self.by_path.get(&name) {
                affected.push(handle);
                self.end_attempt(handle);
                let record = self.slots[handle.0.index]
                    .record
                    .as_mut()
                    .expect("live path");
                if record.state != LoadState::Queued {
                    record.state = LoadState::Queued;
                    self.queue.push_back(handle);
                }
            }
        }
        if !self.active.is_empty() {
            for input in visited {
                self.changed.insert(input, self.next_ticket);
            }
        }
        affected
    }

    /// Dispatch the next pending request, transferring it to the caller.
    /// Every dispatched job must be finished, removed, or invalidated.
    pub fn next_load(&mut self) -> Option<LoadRequest<T>> {
        let handle = self.queue.pop_front()?;
        let record = self.slots[handle.0.index]
            .record
            .as_mut()
            .expect("live queued asset");
        let path = record.path.clone().expect("named asset");
        record.state = LoadState::Loading;
        let ticket = self.next_ticket;
        self.next_ticket = ticket.checked_add(1).expect("load ticket IDs exhausted");
        self.active.insert(handle, ticket);
        Some(LoadRequest {
            handle,
            path,
            ticket,
            dependencies: BTreeSet::new(),
        })
    }

    /// Publish on the owning thread. Late results cannot touch a replacement
    /// asset or cancel a newer request for the same handle.
    pub fn finish(&mut self, load: LoadResult<T>) -> Completion {
        let LoadRequest {
            handle,
            ticket,
            path,
            mut dependencies,
        } = load.request;
        if self.active.get(&handle) != Some(&ticket) {
            return Completion::Superseded;
        }
        if dependencies.iter().any(|input| {
            self.changed
                .get(input)
                .is_some_and(|&first_fresh| ticket < first_fresh)
        }) {
            self.invalidate_path(path);
            return Completion::Superseded;
        }
        self.end_attempt(handle);
        let record = self.slots[handle.0.index]
            .record
            .as_mut()
            .expect("live flight");
        let outcome = match load.result {
            Ok(value) => {
                record.value = Some(value);
                record.revision = record.revision.saturating_add(1);
                record.state = LoadState::Ready;
                record.good_dependencies.clone_from(&dependencies);
                Completion::Published
            }
            Err(e) => {
                record.state = LoadState::Failed(e.to_string());
                dependencies.extend(record.good_dependencies.iter().cloned());
                Completion::Failed
            }
        };
        let old = std::mem::replace(&mut record.watched, dependencies);
        for input in record.watched.difference(&old) {
            self.dependents
                .entry(input.clone())
                .or_default()
                .insert(path.clone());
        }
        let removed = old.difference(&record.watched).cloned().collect();
        self.unlink(&path, &removed);
        outcome
    }

    /// Synchronously drain pending work, using the same publication rules
    /// as background jobs. Useful during startup and in headless tests.
    pub fn load_pending(
        &mut self,
        vfs: &Vfs,
        mut decoder: impl FnMut(&mut LoadContext<'_>, &[u8]) -> io::Result<T>,
    ) -> Vec<(Handle<T>, Completion)> {
        let mut events = Vec::new();
        while let Some(job) = self.next_load() {
            let handle = job.handle;
            let result = job.run(vfs, &mut decoder);
            events.push((handle, self.finish(result)));
        }
        events
    }
}

/// One transferable load attempt. Use [`Self::run`] with a VFS or attach
/// dependencies and call [`Self::complete`] after external asynchronous I/O.
#[must_use = "finish this request or invalidate its path to requeue it"]
pub struct LoadRequest<T> {
    handle: Handle<T>,
    path: AssetPath,
    ticket: u64,
    dependencies: BTreeSet<AssetPath>,
}

impl<T> LoadRequest<T> {
    pub fn handle(&self) -> Handle<T> {
        self.handle
    }

    pub fn path(&self) -> &str {
        self.path.as_str()
    }

    pub fn depend_on(&mut self, path: &str) -> io::Result<()> {
        self.dependencies.insert(AssetPath::new(path)?);
        Ok(())
    }

    pub fn run(
        mut self,
        vfs: &Vfs,
        decoder: impl FnOnce(&mut LoadContext<'_>, &[u8]) -> io::Result<T>,
    ) -> LoadResult<T> {
        let result = vfs.read(self.path()).and_then(|data| {
            let mut context = LoadContext {
                vfs,
                path: &self.path,
                dependencies: &mut self.dependencies,
            };
            decoder(&mut context, &data)
        });
        self.complete(result)
    }

    pub fn complete(self, result: io::Result<T>) -> LoadResult<T> {
        LoadResult {
            request: self,
            result,
        }
    }
}

/// Decoder access to the VFS. All dependency names are VFS-root relative.
pub struct LoadContext<'a> {
    vfs: &'a Vfs,
    path: &'a AssetPath,
    dependencies: &'a mut BTreeSet<AssetPath>,
}

impl LoadContext<'_> {
    pub fn path(&self) -> &str {
        self.path.as_str()
    }

    pub fn depend_on(&mut self, path: &str) -> io::Result<()> {
        self.dependencies.insert(AssetPath::new(path)?);
        Ok(())
    }

    /// Register even missing files, so creation can repair a broken load.
    pub fn read(&mut self, path: &str) -> io::Result<Arc<[u8]>> {
        self.depend_on(path)?;
        self.vfs.read(path)
    }
}

/// A completed result awaiting publication via [`Assets::finish`].
#[must_use = "publish the load with Assets::finish"]
pub struct LoadResult<T> {
    request: LoadRequest<T>,
    result: io::Result<T>,
}

impl<T> LoadResult<T> {
    pub fn handle(&self) -> Handle<T> {
        self.request.handle
    }
}

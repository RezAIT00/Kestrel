//! Gameplay scripts are ordinary Rust modules built by rustc for WebAssembly.
//! The same interpreter runs scripts in native games, web builds and tools.
#![forbid(unsafe_code)]
mod context;
pub use context::Context;
#[cfg(not(target_arch = "wasm32"))]
pub mod build;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use context::WORDS;
use wasmi::{
    Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc,
};

const SOURCE_SECTION: &str = "kestrel.rust.v1";
/// Upper bound on UTF-8 input for one Rust module.
pub const MAX_SOURCE: usize = 32 * 1024;
/// Upper bound on the compiled artifact, including its embedded source.
pub const MAX_MODULE: usize = 256 * 1024;
/// Per-instance linear memory bound, in bytes.
pub const MAX_MEMORY: usize = 512 * 1024;
/// Wasmi fuel replenished for every tick and instantiation.
pub const FUEL: u64 = 65536;
const BYTES: usize = WORDS * 4;

/// Decodes only the bounded base64 module field from a scene document.
pub fn decode(encoded: &str) -> Result<Vec<u8>, String> {
    if encoded.len() > MAX_MODULE.div_ceil(3) * 4 {
        return Err("Rust module exceeds the 256 KiB budget".into());
    }
    let code = STANDARD
        .decode(encoded)
        .map_err(|_| "Invalid base64 Rust module")?;
    if code.len() > MAX_MODULE {
        return Err("Rust module exceeds the 256 KiB budget".into());
    }
    Ok(code)
}
/// Encodes compiled WebAssembly for a portable scene.
pub fn encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// A validated, shareable module. Its instances never share guest memory.
#[derive(Clone)]
pub struct Program {
    module: Module,
}
impl Program {
    /// Load a portable module with no filesystem, network or other host imports.
    pub fn load(binary: &[u8]) -> Result<Self, String> {
        if binary.len() > MAX_MODULE {
            return Err("Rust module exceeds the 256 KiB budget".into());
        }
        let mut config = Config::default();
        config
            .consume_fuel(true)
            .set_max_recursion_depth(64)
            .set_max_stack_height(128 * 1024)
            .set_max_cached_stacks(1);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, binary)
            .map_err(|e| format!("Invalid Rust WebAssembly module. {e}"))?;
        if module.imports().next().is_some() {
            return Err("Script modules cannot import host functions or memory".into());
        }
        let program = Self { module };
        program.source()?;
        Ok(program)
    }
    /// Source is for editing and detecting stale artifacts. It is never
    /// compiled on load and is not a certificate of a module's behavior.
    pub fn source(&self) -> Result<&str, String> {
        let mut sources = self
            .module
            .custom_sections()
            .filter(|s| s.name() == SOURCE_SECTION);
        let section = sources
            .next()
            .ok_or("Expected a Rust script built with kestrel script build")?;
        if section.data().is_empty()
            || section.data().len() > MAX_SOURCE
            || sources.next().is_some()
        {
            return Err("Invalid Rust source section".into());
        }
        std::str::from_utf8(section.data()).map_err(|_| "Rust source is not UTF-8".to_owned())
    }
    /// Validate the scene's editable source and its corresponding artifact.
    pub fn from_scene(source: &str, encoded: &str) -> Result<Self, String> {
        if encoded.is_empty() {
            return Err("Build the Rust script first with kestrel script build FILE.rs".into());
        }
        let program = Self::load(&decode(encoded)?)?;
        if program.source()? != normalize(source) {
            return Err("Rust source changed. Run kestrel script build on the .rs file or scripts directory".into());
        }
        Ok(program)
    }
    /// Allocate isolated memory and check all entry points and bounds.
    pub fn instantiate(&self) -> Result<Instance, String> {
        let engine = self.module.engine();
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .memories(1)
            .tables(1)
            .table_elements(2048)
            .instances(1)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL).map_err(|e| e.to_string())?;
        let instance = Linker::new(engine)
            .instantiate_and_start(&mut store, &self.module)
            .map_err(|e| format!("Rust module initialization failed. {e}"))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or("Missing script memory")?;
        let update = instance
            .get_typed_func::<(), ()>(&store, "kestrel_tick_v1")
            .map_err(|e| e.to_string())?;
        let ptr = instance
            .get_typed_func::<(), u32>(&store, "kestrel_frame_v1")
            .map_err(|e| e.to_string())?
            .call(&mut store, ())
            .map_err(|e| e.to_string())? as usize;
        if !ptr.is_multiple_of(4)
            || ptr
                .checked_add(BYTES)
                .is_none_or(|end| end > memory.data(&store).len())
        {
            return Err("Rust script returned an invalid context buffer".into());
        }
        Ok(Instance {
            store,
            memory,
            update,
            ptr,
            initialized: false,
            state: [0.; 32],
        })
    }
}

/// Normalize BOM and Windows line endings before compilation and comparison.
pub fn normalize(source: &str) -> String {
    source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
}

/// One node's guest VM and persistent values.
pub struct Instance {
    store: Store<StoreLimits>,
    memory: Memory,
    update: TypedFunc<(), ()>,
    ptr: usize,
    initialized: bool,
    state: [f32; 32],
}
impl Instance {
    /// Hot reload retains only the documented state, never stale guest pointers.
    pub fn inherit(&mut self, old: &Self) {
        self.initialized = old.initialized;
        self.state = old.state;
    }
    pub fn state(&self) -> &[f32; 32] {
        &self.state
    }
    /// Fuel charged since the last invocation began. This measures interpreter
    /// work, not elapsed time. Read only after invoking the guest.
    pub fn consumed_fuel(&self) -> u64 {
        FUEL.saturating_sub(self.store.get_fuel().unwrap_or(FUEL))
    }
    /// Feed one tick to the guest. Only the documented, validated outputs
    /// commit to the caller. A failed guest cannot partially move a node.
    pub fn update(&mut self, context: &mut Context) -> Result<(), String> {
        let mut input = *context;
        input.state = self.state;
        input.first = !self.initialized;
        let mut bytes = [0u8; BYTES];
        for (dst, w) in bytes.chunks_exact_mut(4).zip(input.to_words()) {
            dst.copy_from_slice(&w.to_le_bytes());
        }
        self.memory
            .write(&mut self.store, self.ptr, &bytes)
            .map_err(|e| e.to_string())?;
        self.store.set_fuel(FUEL).map_err(|e| e.to_string())?;
        self.update
            .call(&mut self.store, ())
            .map_err(|e| format!("Rust script trapped. {e}"))?;
        self.memory
            .read(&self.store, self.ptr, &mut bytes)
            .map_err(|e| e.to_string())?;
        let out = Context::from_words(core::array::from_fn(|i| {
            let j = i * 4;
            u32::from_le_bytes([bytes[j], bytes[j + 1], bytes[j + 2], bytes[j + 3]])
        }));
        if out.position.iter().any(|x| !x.is_finite() || x.abs() > 1e5)
            || out
                .rotation_delta
                .iter()
                .any(|x| !x.is_finite() || x.abs() > 1e4)
            || out
                .state
                .iter()
                .chain(out.tint.iter())
                .any(|x| !x.is_finite())
        {
            return Err("Rust script wrote non-finite or out-of-range values".into());
        }
        self.initialized = true;
        self.state = out.state;
        context.state = out.state;
        context.first = input.first;
        context.rotation_delta = out.rotation_delta;
        context.position = out.position;
        context.tint = out.tint.map(|n| n.clamp(0., 1.));
        context.enable = out.enable;
        context.disable = out.disable;
        context.ping = out.ping;
        Ok(())
    }
}

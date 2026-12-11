//! The state every thread of one run shares: the engine, the module, the two
//! shared memories, the abort flag and the worker handles.

use crate::ctl::{CTL_ACTIVE_WORKERS, CTL_EPOCH, CTL_TRAP_FLAG, WASM_PAGE_BYTES};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use wasmtime::{Engine, Module, SharedMemory};

/// The module name of the memories and host functions the runner provides.
pub const ENV_MODULE: &str = "env";
/// The import name of the world memory (memory 0).
pub const MEM_WORLD: &str = "mem_world";
/// The import name of a threaded module's single shared memory (the wasm
/// backend's layout, #6877): the runner treats it as the world memory.
pub const MEM_SINGLE: &str = "memory";
/// The export thread 0 calls after its entry returns, to stop the module's
/// own worker pool.
pub const POOL_STOP_EXPORT: &str = "vesper_pool_stop";
/// The import name of the slab memory (memory 1).
pub const MEM_SLABS: &str = "mem_slabs";
/// The import that bulk-releases a page range of a shared memory.
pub const DECOMMIT_IMPORT: &str = "vesper_mem_decommit";
/// The `decommit` memory selectors.
pub const DECOMMIT_WORLD: i32 = 0;
pub const DECOMMIT_SLABS: i32 = 1;
/// The module and name of the wasi-threads spawn import, and the export a
/// new thread starts at (`wasi_thread_start(tid, start_arg)`).
pub const THREAD_SPAWN_MODULE: &str = "wasi";
pub const THREAD_SPAWN_IMPORT: &str = "thread-spawn";
pub const THREAD_START_EXPORT: &str = "wasi_thread_start";
/// What `thread-spawn` returns when it cannot start a thread.
pub const SPAWN_FAILED: i32 = -1;
/// The first thread id handed to a spawned thread; thread 0 is the entry.
pub const FIRST_WORKER_TID: i32 = 1;
/// The stack of each worker and of thread 0: Stage 2 recurses deeply.
pub const THREAD_STACK_BYTES: usize = 16 * 1024 * 1024;
/// How many engine epochs a store may run before it traps: the first
/// `increment_epoch` is the abort signal.
pub const EPOCH_TRAP_TICKS: u64 = 1;
/// How long thread 0's return waits for workers to notice the shutdown flag
/// before the host interrupts them.
pub const SHUTDOWN_GRACE_MS: u64 = 5_000;
/// How often the host repeats the wake-up of an aborted run.
pub const ABORT_NUDGE_MS: u64 = 5;
/// The most threads a run may start when the options set no limit.
pub const DEFAULT_MAX_THREADS: i32 = 64;

/// Shared by thread 0 and every worker.
pub struct SharedEnv {
    pub engine: Engine,
    pub module: Module,
    pub mem_world: Option<SharedMemory>,
    pub mem_slabs: Option<SharedMemory>,
    /// Bytes at the bottom of the world memory that [`SharedEnv::decommit`]
    /// refuses to release: the control page and the packed sources.
    pub protected_world_bytes: AtomicU32,
    /// Whether the engine has epoch interruption (the module spawns threads and
    /// the run asked for the checks, `RunOptions::epoch_interrupts`).
    pub threaded: bool,
    pub max_threads: i32,
    pub next_tid: AtomicI32,
    pub aborted: AtomicBool,
    pub first_trap: Mutex<Option<String>>,
    pub workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl SharedEnv {
    /// A 32-bit atomic word of the control page. `None` when the module has
    /// no world memory.
    pub fn ctl_word(&self, offset: usize) -> Option<&AtomicU32> {
        let world = self.mem_world.as_ref()?;
        let data = world.data();
        assert!(
            offset.is_multiple_of(4) && offset + 4 <= data.len(),
            "ctl word"
        );
        // SAFETY: the offset is in bounds and 4-aligned, and the memory is
        // only ever accessed atomically at this address.
        Some(unsafe { &*(data.as_ptr().add(offset) as *const AtomicU32) })
    }

    /// Wakes every thread parked on the barrier or the job futex.
    pub fn wake_all(&self) {
        let Some(world) = self.mem_world.as_ref() else {
            return;
        };
        for word in [CTL_ACTIVE_WORKERS, CTL_EPOCH] {
            let _ = world.atomic_notify(word as u64, u32::MAX);
        }
    }

    /// Records the first failure, tells the guest through the control page,
    /// wakes parked threads and interrupts running ones. Thread 0 may be
    /// parked in `memory.atomic.wait32` on a word only a dead worker would
    /// have written: the notify wakes it, and the epoch interrupts it the
    /// moment it runs Wasm again, so it never waits for a worker that is
    /// gone.
    pub fn abort(&self, message: String) {
        {
            let mut first = self.first_trap.lock().unwrap();
            if first.is_none() {
                *first = Some(message);
            }
        }
        self.aborted.store(true, Ordering::SeqCst);
        if let Some(flag) = self.ctl_word(CTL_TRAP_FLAG) {
            flag.store(1, Ordering::SeqCst);
        }
        self.wake_all();
        if self.threaded {
            self.engine.increment_epoch();
        }
    }

    /// Releases the pages `[offset, offset + len)` of a shared memory back
    /// to the operating system; they read as zero afterwards. Both ends must
    /// be page-aligned and the range must stay inside the memory and outside
    /// the protected world prefix.
    pub fn decommit(&self, which: i32, offset: u32, len: u32) -> Result<(), String> {
        let (memory, protected) = match which {
            DECOMMIT_WORLD => (
                self.mem_world.as_ref(),
                self.protected_world_bytes.load(Ordering::SeqCst),
            ),
            DECOMMIT_SLABS => (self.mem_slabs.as_ref(), 0),
            other => return Err(format!("decommit: no memory {other}")),
        };
        let memory = memory.ok_or_else(|| format!("decommit: module has no memory {which}"))?;
        if !(offset as usize).is_multiple_of(WASM_PAGE_BYTES)
            || !(len as usize).is_multiple_of(WASM_PAGE_BYTES)
        {
            return Err(format!(
                "decommit: {offset:#x}+{len:#x} is not page-aligned"
            ));
        }
        let data = memory.data();
        let end = offset as usize + len as usize;
        if end > data.len() {
            return Err(format!("decommit: {offset:#x}+{len:#x} is past the memory"));
        }
        if offset < protected {
            return Err(format!("decommit: {offset:#x} is in the protected prefix"));
        }
        if len == 0 {
            return Ok(());
        }
        // SAFETY: the range is inside the memory's mapping.
        unsafe { release_pages(data.as_ptr().add(offset as usize) as *mut u8, len as usize) };
        Ok(())
    }
}

/// Zero-fills `len` bytes at `ptr` and hands their pages back to the OS.
///
/// # Safety
/// `[ptr, ptr + len)` must be inside a mapping this process owns, page
/// aligned, and no thread may rely on its contents.
unsafe fn release_pages(ptr: *mut u8, len: usize) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: the caller's contract. MADV_DONTNEED on a private
        // anonymous mapping zero-fills the pages on the next touch.
        let rc = unsafe { libc::madvise(ptr as *mut libc::c_void, len, libc::MADV_DONTNEED) };
        if rc == 0 {
            return;
        }
    }
    // Elsewhere (macOS) MADV_DONTNEED is only a hint and keeps the contents,
    // so map fresh anonymous pages over the range instead.
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        // SAFETY: the caller's contract; MAP_FIXED replaces only this range.
        let mapped = unsafe {
            libc::mmap(
                ptr as *mut libc::c_void,
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_FIXED,
                -1,
                0,
            )
        };
        if mapped == ptr as *mut libc::c_void {
            return;
        }
    }
    // SAFETY: the caller's contract.
    unsafe { std::ptr::write_bytes(ptr, 0, len) };
}

/// Builds a [`SharedEnv`]'s memories from the module's shared-memory imports.
pub fn shared_memory_for(
    engine: &Engine,
    module: &Module,
    name: &str,
) -> wasmtime::Result<Option<SharedMemory>> {
    for import in module.imports() {
        if import.module() == ENV_MODULE
            && import.name() == name
            && let wasmtime::ExternType::Memory(ty) = import.ty()
            && ty.is_shared()
        {
            return Ok(Some(SharedMemory::new(engine, ty)?));
        }
    }
    Ok(None)
}

/// The runner's shared handle on a run.
pub type Shared = Arc<SharedEnv>;

//! Bounded binary WebAssembly interpreter implemented by @vesper/nexus.
//!
//! The entry and internal functions accept integer and floating-point
//! arguments and results encoded as raw bits. For reference types zero
//! denotes null. Nonzero externrefs are opaque host identifiers. A
//! non-null funcref result is the function index plus one. Struct and
//! array references are opaque. An i31 result carries `I31_MARKER` and
//! the low 31 payload bits. Only externrefs can enter as non-null
//! references through host arguments.
//! Use `wasm_core` for zero or one result. Use `wasm_values` with an exact
//! result slice for any arity. On success, the slice receives the results
//! in declaration order and `value` reports the number written. A trap
//! leaves the result slice unchanged. Core modules can import `nexus.ring`.
//! Pass the complete linear memory as bytes.
//! `wasm_filter_ring` brokers up to 4,096 slots on that same fixed image.
//! Give each ring a unique issuer. Unless explicitly shared, a ring admits
//! one filter. Keep the backing slices of private rings disjoint. Add a
//! binary or text filter, lease a slot, write at most `capacity` bytes at `payload`,
//! call `wasm_apply_filter` and release the slot. A host-side error returns
//! `Err` before publication. Guest traps and invalid returned lengths
//! update metrics and return a `WasmRun` with a nonzero status.
//! `wasm_publish_grant` writes a descriptor with caller-defined flags
//! without invoking a filter. `wasm_read_grant` and `wasm_tenant_grant`
//! decode its five fields, locating it by the validated lease even when
//! the guest has changed its contents.
//! `wasm_add_wasmi_filter` and `wasm_tenant_add_wasmi` select the
//! ring-host fuel schedule. Each guest function pays for translation
//! once, then prepays blocks. This profile accepts numeric scalar and
//! SIMD filters. Bulk and table operations return `LINK_ERROR`.
//! `wasm_filter_text` lowers the ring's WAT subset to a binary module.
//! Registration accepts either encoding and validates the binary before
//! running startup. `wasm_core_text` also lowers the WasmFX Yield profile.
//! Pass its result to `wasm_validate_core` for validation or to `wasm_core`
//! for validation and execution.
//! `wasm_tenant_rings` owns a private image per tenant under one unique
//! issuer. Use `wasm_tenant_write` to copy records into the leased slot
//! and `wasm_tenant_apply` to run the filter there. `wasm_tenant_read`
//! copies either a payload prefix or the complete 24-byte grant.
//! `wasm_tenant_remove` revokes and counts outstanding leases before
//! dropping the image and filter. Serials stay unique across removals.
//! Unsupported encodings and invalid bodies fail before guest execution.
//! The status and fuel counter are available after a trap.
//! Exception handlers unwind ordinary calls and preserve payloads across
//! `throw_ref`. Uncaught exceptions return `UNHANDLED_TAG`.
//!
//! `wasm_validate_core` checks a module's declared types and instruction
//! bodies without resolving imports, allocating guest memory or running
//! startup. It returns `OK` or `INVALID` for the supported binary profile.
//! A valid module can still fail to link, initialize or run.
//!
//! `wasm_open_core` validates and instantiates a module with an independent
//! startup fuel budget. Use `wasm_invoke` with that instance, the same
//! memory image, an exact result slice and a fresh fuel budget per call.
//! For a defined memory, pass an image of at least the initial number
//! of 64 KiB pages. Extra pages reserve capacity for `memory.grow`.
//! Data segments and startup effects apply once. A trap during a call
//! preserves writes to memory, globals and tables and allows further
//! calls. Indirect calls distinguish out-of-bounds table indices, null
//! elements and mismatched signatures.
//! `wasm_read_global` reads an exported global as raw bits, including
//! before the first call or after a trap. Missing exports yield `LINK_ERROR`.
//!
//! `wasm_link_core` resolves functions, scalar, externref and callback
//! globals, tag signatures, a standalone table or memory against one named Wasm
//! library. The consumer must import any memory
//! defined by the library. Both modules share the caller's backing slice,
//! the guest's fuel and stack. Both are validated before startup.
//! `wasm_link_libraries` adds an independent namespace for stateless
//! functions. Mutable global imports alias their provider's private slots.
//! `wasm_attach_core` resolves functions and globals against a running
//! owner. Use the returned member number with `wasm_invoke_member` or
//! `wasm_read_member` on that owner. Member exports have their own namespace.
//! `wasm_attach_member` also supports shared memory, startup and re-exports.
//! Use provider zero for the owner or supply an earlier member number.
//! `wasm_attach_pair` adds another member under a distinct namespace.
//! Repeated imports refer to the same live memory, table, global or tag.
//! `wasm_install_elements` applies a table initializer module to an
//! existing instance and retains its private callbacks. The initializer
//! must import the table, have no startup and expose no exports.
//!
//! Call `wasm_share_memory` or `wasm_share_table` once to share a live
//! export. Use the same `CoreStore` and backing slice with `wasm_import_storage` and
//! `wasm_invoke_shared` for the exporter and all importers. The caller
//! must keep that pairing intact. A failed start function can still grow
//! memory, modify bytes or change table entries before trapping. Table
//! sharing supports a single externref or null-only funcref table in
//! modules without linear memory or element segments.
//!
//! `wasm_plugin`, `wasm_job` and `wasm_schedule` accept a binary plugin
//! component or the UTF-8 text profile of `wasm_component_text`.
//! For `wasm_plugin` supply the two canonical run arguments and separate
//! slot and ticket arenas. Each call runs on a fresh core image. Use the
//! reusable host to retain guest state.
//!
//! `wasm_epoch_host` enables a shared epoch clock ticking once per
//! dispatched slice. `wasm_epoch` reads the clock. Each instance gets a
//! separate deadline relative to its creation, including across batches.
//! `wasm_host` compiles a reusable blob plugin with shared, bounded
//! resource and ticket tables. Both registration paths accept component
//! binaries or the plugin text profile of `wasm_component_text`.
//! Register additional plugins with
//! `wasm_register_component` and pass the returned component index to
//! `wasm_instantiate_component`. Index zero selects the initial plugin,
//! as does `wasm_instantiate`. A host accepts at most one
//! live instance per tenant. Instances retain private mutable globals,
//! tables and memory across calls and scheduler slices. The first memory
//! can grow to at most four pages. The blob world accepts defined memory
//! only. Keep the returned ID for `wasm_call`,
//! `wasm_state` and `wasm_destroy`. Fuel is cumulative. A trap poisons
//! that instance until destruction. The final state reports reclaimed
//! resources and lends, and afterward the ID returns `FINISHED`.
//! `wasm_take_rejections` drains the host's ordered rejection log.
//! The returned count includes any records beyond the output slice or
//! the 4,096-entry storage limit. The status uses `table::TABLE_STATUS_*`.
//!
//! `wasm_admit` validates an entire batch on the host. While
//! `wasm_progress` shows work remaining, pass a zero-based scheduler
//! choice to `wasm_dispatch` for a single quantum. Invalid choices
//! (including `u64::MAX` for an idle scheduler) count as violations
//! and trigger a round-robin fallback. `wasm_cancel` releases a batch
//! and poisons partially executed guests. To check a trace, admit the
//! same requests on a fresh equivalent host and call `wasm_replay`
//! with both the original choices and the resulting events. Discard
//! that host on divergence because replay runs real guest operations.
//!
//! `wasm_run_plan` admits the requests and executes recorded scheduler
//! choices until the trace fills or the batch ends. Provide one outcome
//! per input request and one notification byte per choice. An idle poll
//! or exhausted plan invokes fallback while work remains. Only terminal
//! events write an outcome. A partial batch stays active and can continue
//! with `wasm_dispatch` or be cancelled with `wasm_cancel`.
//!
//! `wasm_record_journal` drives an admitted batch with SimPulse and
//! returns its version-one JSON journal. `wasm_play_journal` accepts
//! the scheduler subset (spawn, dispatch, yield, finish), reports
//! replay faults and unconsumed events, and falls back to round robin
//! if a diverged replay no longer dispatches a runnable task. Both fill
//! the supplied trace. `wasm_progress().epoch` gives the length used.
//! `wasm_inspect_replay` also writes the attempted transitions in order.
//! Its `steps` count includes any suffix beyond the caller's buffer.
//! `complete` reports SimPulse completion independently of host fallback.
//! For replay mismatches, `index` is the zero-based journal position.
//! The actual transition uses `task` and `round`, with scheduler time zero.
//! The expected fields describe the entry there when `expected` is set.
//!
//! `wasm_job` links one plugin invocation for a caller-driven scheduler.
//! Call `wasm_poll` with the same slot and ticket arrays until its status
//! differs from `PREEMPTED`. Further polls return `FINISHED`.
//! `wasm_schedule` runs a batch sharing compiled code with private tables
//! per tenant. Set `seeded` to select SimPulse, or clear it for round robin.
//! The virtual epoch increments once per dispatch. Use `u64::MAX` for
//! `PluginCall::deadline` to disable the epoch limit.
//! It returns the event count. A short trace buffer yields `BOUNDS`.
//!
//! `wasm_drain` cancels the active batch and reclaims all guest instances,
//! including their active lends. It keeps the compiled components, rejection
//! log and next instance ID. `wasm_run_scoped` creates a fresh host and runs
//! calls in round-robin order. Trace length bounds the number of slices.
//! Its `HostExit` reports admission failures or `PREEMPTED` for a full trace
//! with unfinished jobs. Guest statuses remain in individual events.
//!
//! `wasm_run_isolated` runs one scheduled request in a fresh host. It
//! cancels when `max_slices` is reached, destroys the instance and returns
//! the execution outcome with the counts of reclaimed resources and
//! outstanding lends. `PREEMPTED` here means a terminal cancellation.
//!
//! The plugin-kv and handles worlds accept binary or UTF-8 component text.
//! `wasm_kv` takes the plugin-kv component, either `run` or
//! `set-level`, a single argument, call fuel, the host's low and high
//! floor results, and a buffer for UTF-8 messages. Each call instantiates
//! a fresh one-page memory. A successful call can return a WIT error
//! in `failed`, with the variant discriminant in `fault` and its payload
//! in `value`. Guest traps use the separate `status` field.
//! `wasm_open_kv` validates a reusable guest. `wasm_start_kv` runs the
//! optional start function once, or `wasm_call_kv` starts the instance
//! on first use. Before startup, `wasm_kv_capacity` can enable a private
//! key-value store of up to 4,096 entries. Zero keeps the default read-only
//! store. Each call has its own fuel and message budget. Guest traps and
//! invalid lifted results poison the instance.
//! `wasm_open_handles` links the handles world with a private resource
//! table. `wasm_call_handles` passes a borrowed representation to inspect,
//! an owned one to swap and a pair of an owner and a u32 to unpack. The
//! output slice receives representations destroyed by guest drops.
pub use crate::binding::{
    CoreInstance, CoreStore, FilterRing, HandleInstance, KvInstance, PluginHost, PluginJob,
    TenantRings,
    repr::{
        BatchState, BlobSlot, FilterMetrics, HandleRun, HostExit, JournalRun, KvRun, PluginCall,
        PluginEvent, PluginExit, PluginRejection, PluginRequest, PluginState, RingLease,
        ScheduleResult, WasmRun,
    },
    wasm_add_filter, wasm_add_wasmi_filter, wasm_admit, wasm_apply_filter, wasm_attach_core,
    wasm_attach_member, wasm_attach_pair, wasm_call, wasm_call_handles, wasm_call_kv, wasm_cancel,
    wasm_component_text, wasm_core, wasm_core_text, wasm_destroy, wasm_dispatch, wasm_drain,
    wasm_epoch, wasm_epoch_host, wasm_filter_metrics, wasm_filter_ring, wasm_filter_text,
    wasm_host, wasm_import_storage, wasm_install_elements, wasm_instantiate,
    wasm_instantiate_component, wasm_invoke, wasm_invoke_member, wasm_invoke_shared, wasm_job,
    wasm_kv, wasm_kv_capacity, wasm_lease_slot, wasm_link_core, wasm_link_libraries,
    wasm_open_core, wasm_open_handles, wasm_open_kv, wasm_play_journal, wasm_plugin, wasm_poll,
    wasm_progress, wasm_read_global, wasm_read_member, wasm_record_journal,
    wasm_register_component, wasm_release_slot, wasm_replay, wasm_run_isolated, wasm_run_plan,
    wasm_run_scoped, wasm_schedule, wasm_share_memory, wasm_share_table, wasm_start_kv, wasm_state,
    wasm_take_rejections, wasm_tenant_add, wasm_tenant_add_wasmi, wasm_tenant_apply,
    wasm_tenant_free, wasm_tenant_id, wasm_tenant_lease, wasm_tenant_metrics, wasm_tenant_read,
    wasm_tenant_release, wasm_tenant_remove, wasm_tenant_rings, wasm_tenant_write,
    wasm_validate_core, wasm_values,
};

/// Maximum recorded scheduler offers in one plan, including idle polls.
pub const MAX_PLAN_OFFERS: usize = 65_536;
/// An idle poll or unused choice received no scheduler callback.
pub const PLAN_NONE: u8 = 0;
/// The scheduler received the token back for requeue.
pub const PLAN_PREEMPTED: u8 = 1;
/// The scheduler retired the token, including invalid and final offers.
pub const PLAN_FINISHED: u8 = 2;

/// Blob host operations that can report table rejections.
pub const REJECT_UNLEND: u64 = 5;
pub const REJECT_CONSUME: u64 = 6;
pub const REJECT_PEEK_RAW: u64 = 7;
pub const REJECT_DROP: u64 = 8;

impl PluginRejection {
    /// Unused entry for a host-provided rejection buffer.
    pub fn vacant() -> Self {
        Self {
            tenant: 0,
            operation: 0,
            handle: 0,
            status: Default::default(),
            active_borrows: Default::default(),
        }
    }
}

impl BlobSlot {
    /// Initial state of an unoccupied resource or ticket slot.
    pub fn vacant() -> Self {
        Self {
            tenant: 0,
            value: 0,
            generation: Default::default(),
            borrows: Default::default(),
            live: Default::default(),
            retired: Default::default(),
        }
    }
}

pub use crate::binding::{
    repr::{JournalInspection, JournalStep},
    wasm_inspect_replay,
};

// Transition kinds and error codes from the SimPulse kernel.
pub const JOURNAL_SPAWN: u64 = 0;
pub const JOURNAL_DISPATCH: u64 = 1;
pub const JOURNAL_YIELD: u64 = 2;
pub const JOURNAL_SLEEP: u64 = 3;
pub const JOURNAL_SUBMIT_IO: u64 = 4;
pub const JOURNAL_CLOCK_ADVANCE: u64 = 5;
pub const JOURNAL_TIMER_ELAPSED: u64 = 6;
pub const JOURNAL_IO_COMPLETED: u64 = 7;
pub const JOURNAL_CANCEL_REQUESTED: u64 = 8;
pub const JOURNAL_FINISH: u64 = 9;
pub const JOURNAL_IO_SUCCESS: u64 = 0;
pub const JOURNAL_IO_ERROR: u64 = 1;
pub const JOURNAL_IO_CANCELLED: u64 = 2;
pub const JOURNAL_TASK_RUNNING: u64 = 4;
pub const JOURNAL_MISMATCH: u64 = 10;

pub use crate::binding::{
    repr::PluginGrant, wasm_publish_grant, wasm_read_grant, wasm_tenant_grant,
};

pub const OK: u64 = 0;
pub const INVALID: u64 = 1;
pub const LINK_ERROR: u64 = 2;
pub const OUT_OF_FUEL: u64 = 3;
pub const UNREACHABLE: u64 = 4;
pub const BOUNDS: u64 = 5;
pub const DIV_ZERO: u64 = 6;
pub const OVERFLOW: u64 = 7;
pub const RESOURCE: u64 = 8;
pub const BORROWED: u64 = 9;
pub const STACK_OVERFLOW: u64 = 10;
pub const INVALID_CONTINUATION: u64 = 11;
pub const UNHANDLED_TAG: u64 = 12;
pub const NULL_REFERENCE: u64 = 13;
pub const PREEMPTED: u64 = 14;
pub const CONFIG: u64 = 15;
pub const FINISHED: u64 = 16;
pub const EPOCH_DEADLINE: u64 = 17;
pub const TENANT_BUSY: u64 = 18;
pub const POISONED: u64 = 19;
pub const BATCH_ACTIVE: u64 = 20;
pub const REPLAY_MISMATCH: u64 = 21;
pub const INVALID_JOURNAL: u64 = 22;
pub const BAD_VERSION: u64 = 23;
pub const BAD_CONVERSION: u64 = 24;
pub const TABLE_BOUNDS: u64 = 25;
pub const NULL_ELEMENT: u64 = 26;
pub const BAD_SIGNATURE: u64 = 27;
pub const BAD_CAST: u64 = 28;
pub const ARRAY_BOUNDS: u64 = 29;
pub const RING_FULL: u64 = 30;
pub const FOREIGN_LEASE: u64 = 31;
pub const UNKNOWN_TENANT: u64 = 32;
pub const UNALIGNED_INPUT: u64 = 33;
pub const FILTER_CONTRACT: u64 = 34;
pub const UNSUPPORTED_WAT: u64 = 35;
/// Bit set on immediate i31 values, including zero.
pub const I31_MARKER: u64 = 1 << 31;

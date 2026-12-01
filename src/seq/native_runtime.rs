//! JIT runtime for `ChunkSeq[T]` (§13): header allocation and growth.
//!
//! A sequence handle points at a three-word header `{len, cap, data}`
//! ([`crate::seq::HEADER_BYTES`]). Generated code reads and writes elements
//! in place; only allocation, growth and drops call into this runtime.
//! Executables define the same symbols in generated code, with the same
//! memory layout (`src/seq/aot_runtime.rs`, which explains it):
//! [`vesper_seq_make`] puts the header and up to [`INLINE_BYTES`] of
//! elements in one `malloc`
//! block, growth moves the elements to a separate buffer that starts
//! [`BUFFER_PREFIX`] bytes into its own block, and `data == header + 24`
//! tells the two apart. Nothing is looked up per sequence.
//!
//! Generated code frees the sequences and strings it drops
//! ([`vesper_seq_free`], [`vesper_str_release`]). [`live_allocations`]
//! counts the live headers and separate buffers of this thread, as the
//! library ABI's `vesper_seq_live` counter does.
//!
//! The JIT also records each live header and string buffer, so that
//! [`finish`] frees what generated code left (a sequence or string a JIT
//! entry returns is copied out and then freed there) and [`stray_frees`]
//! counts drops of something that is not live, which would be a double free
//! in an executable. Libraries that expose live allocations keep a counter
//! for their callers.
//!
//! An allocation that cannot be satisfied (including a capacity whose size
//! overflows) ends the process with a message, as an executable exits with
//! status [`crate::seq::FAULT_STATUS`]: generated code has no way to continue
//! without the buffer it asked for.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};
use vesper_native_link::sequence_storage::{self as storage, Header, Policy, Storage};

pub const INLINE_BYTES: i64 = storage::INLINE_BYTES as i64;
pub const NEW_INLINE_BYTES: i64 = storage::FIRST_INLINE_BYTES as i64;
pub const BUFFER_PREFIX: i64 = storage::BUFFER_PREFIX as i64;

static EMPTY: Header = Header::EMPTY;

pub fn empty_header() -> u64 {
    &EMPTY as *const Header as u64
}

/// Hashes an address with one multiply (the Fx hash), rotated so the
/// product's well-mixed high bits pick the bucket (aligned addresses end
/// in zero bits). Every allocation, growth and drop of a JIT sequence looks
/// its address up, and SipHash made that bookkeeping a large share of port
/// timings.
#[derive(Default)]
struct AddressHasher(u64);

/// The Fx hash's multiplier.
const ADDRESS_HASH_SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;
/// The rotation each Fx mixing step applies before the multiply.
const ADDRESS_HASH_MIX_ROTATE: u32 = 5;
/// The rotation `finish` applies (rustc-hash 2's).
const ADDRESS_HASH_ROTATE: u32 = 26;

impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0.rotate_left(ADDRESS_HASH_ROTATE)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(ADDRESS_HASH_MIX_ROTATE) ^ n).wrapping_mul(ADDRESS_HASH_SEED);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

/// A set of addresses.
type Addresses = HashSet<usize, BuildHasherDefault<AddressHasher>>;

thread_local! {
    /// Live headers and separate buffers of this thread.
    static LIVE: Cell<usize> = const { Cell::new(0) };
    /// Live headers.
    static HEADERS: RefCell<Addresses> = RefCell::new(Addresses::default());
    /// Separate buffers grown for values this runtime did
    /// not allocate (native strings, §13), by data address.
    static BUFFERS: RefCell<Addresses> = RefCell::new(Addresses::default());
    static FAULT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Allocations the last [`finish`] found live because generated code
    /// had not freed them.
    static TEARDOWN: Cell<usize> = const { Cell::new(0) };
    /// Drops of a sequence or string buffer this runtime does not hold: a
    /// double free in an executable.
    static STRAY: Cell<usize> = const { Cell::new(0) };
}

fn live(delta: isize) {
    LIVE.with(|l| l.set(l.get().wrapping_add_signed(delta)));
}

/// Records a recoverable fault (code 1: a slice interval out of bounds;
/// code 2: a string interval off a char boundary). Generated code continues
/// with an empty view; [`finish`] reports it.
pub extern "C" fn vesper_seq_fault(code: u64) -> u64 {
    let message = match code {
        1 => "native ChunkSeq fault: slice interval out of bounds",
        2 => "native String fault: interval is not on char boundaries",
        _ => fault("out of memory"),
    };
    FAULT.with(|f| {
        f.borrow_mut().get_or_insert_with(|| message.into());
    });
    0
}

/// Takes this thread's recorded fault: a scoped worker
/// ([`crate::atomics::workers`]) hands it to the thread that runs the JIT
/// entry, whose [`finish`] reports it.
pub(crate) fn take_fault() -> Option<String> {
    FAULT.with(|f| f.borrow_mut().take())
}

/// The first fault recorded by a Vesper function C called (§16.3): C may
/// call it on a thread the JIT entry never sees, whose own record no
/// [`finish`] would read.
static FOREIGN_FAULT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Called by a JIT trampoline when the Vesper function C called returns:
/// moves this thread's fault to the record [`finish`] reads on the entry
/// thread.
pub extern "C" fn vesper_callback_return() {
    if let Some(fault) = take_fault() {
        FOREIGN_FAULT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(fault);
    }
}

/// Records `message` as this thread's fault unless one is already recorded.
pub(crate) fn record_fault(message: String) {
    FAULT.with(|f| {
        f.borrow_mut().get_or_insert(message);
    });
}

fn fault(message: &str) -> ! {
    eprintln!("vesper: ChunkSeq {message}");
    std::process::abort()
}

struct Jit;
type Allocations = Storage<Jit>;

impl Policy for Jit {
    fn empty() -> &'static Header {
        &EMPTY
    }
    fn out_of_memory() -> ! {
        fault("out of memory")
    }
    fn capacity_overflow() -> ! {
        fault("capacity overflows the address space")
    }

    fn count(delta: i64) {
        live(delta as isize);
    }

    fn record_header(header: u64) {
        HEADERS.with(|h| h.borrow_mut().insert(header as usize));
    }

    fn record_growth(header: u64, old_data: u64, new_data: u64) {
        if !HEADERS.with(|h| h.borrow().contains(&(header as usize))) {
            BUFFERS.with(|buffers| {
                let mut buffers = buffers.borrow_mut();
                buffers.remove(&(old_data as usize));
                buffers.insert(new_data as usize);
            });
        }
    }

    fn take_header(handle: u64) -> bool {
        take(&HEADERS, handle)
    }

    fn take_buffer(data: u64) -> bool {
        take(&BUFFERS, data)
    }
}

fn take(ledger: &'static std::thread::LocalKey<RefCell<Addresses>>, address: u64) -> bool {
    let recorded = ledger.with(|addresses| addresses.borrow_mut().remove(&(address as usize)));
    if !recorded {
        STRAY.with(|s| s.set(s.get() + 1));
    }
    recorded
}

pub extern "C" fn vesper_seq_new(cap: u64, stride: u64) -> u64 {
    Allocations::new_sequence(cap, stride)
}

pub extern "C" fn vesper_seq_make(cap: u64, stride: u64) -> u64 {
    Allocations::make(cap, stride)
}

pub extern "C" fn vesper_seq_grow(handle: u64, stride: u64, needed: u64) -> u64 {
    // SAFETY: the native caller owns the sequence or inline String.
    unsafe { Allocations::grow(handle, stride, needed) }
}

pub extern "C" fn vesper_seq_free(handle: u64) -> u64 {
    // SAFETY: only recorded live sequence headers reach the allocator.
    unsafe { Allocations::drop_sequence(handle) };
    0
}

pub extern "C" fn vesper_str_release(owner: u64) -> u64 {
    // SAFETY: the native caller supplies an inline owner, kept live during the call.
    unsafe { Allocations::drop_string(owner) };
    0
}

pub fn symbols() -> Vec<(&'static str, *const u8)> {
    vec![
        ("vesper_seq_new", vesper_seq_new as *const u8),
        ("vesper_seq_make", vesper_seq_make as *const u8),
        ("vesper_seq_grow", vesper_seq_grow as *const u8),
        ("vesper_seq_fault", vesper_seq_fault as *const u8),
        ("vesper_seq_free", vesper_seq_free as *const u8),
        ("vesper_str_release", vesper_str_release as *const u8),
        (
            "vesper_callback_return",
            vesper_callback_return as *const u8,
        ),
    ]
}

/// The live sequence headers and separate buffers of this thread's JIT (a
/// header with inline elements counts once, as in executables).
pub fn live_allocations() -> usize {
    LIVE.with(Cell::get)
}

/// How many sequence allocations (as [`live_allocations`] counts them) the
/// last [`finish`] on this thread found live because generated code had not
/// freed them: 0 when every sequence and string was dropped by the program
/// itself.
pub fn teardown_frees() -> usize {
    TEARDOWN.with(Cell::get)
}

/// Drops on this thread of a sequence or string buffer that was not live,
/// which would be a double free in an executable. The count only grows:
/// compare it before and after a run.
pub fn stray_frees() -> usize {
    STRAY.with(Cell::get)
}

/// Ends a JIT run on this thread: frees every sequence and string buffer
/// generated code did not drop, and returns the first recorded fault.
pub fn finish() -> Result<(), String> {
    TEARDOWN.with(|t| t.set(live_allocations()));
    let headers: Vec<usize> = HEADERS.with(|h| h.borrow_mut().drain().collect());
    for header in headers {
        // SAFETY: each recorded header is live and is freed once.
        unsafe { Allocations::drop_recorded_sequence(header as u64) };
    }
    let buffers: Vec<usize> = BUFFERS.with(|b| b.borrow_mut().drain().collect());
    for data in buffers {
        // SAFETY: each recorded buffer came from `vesper_seq_grow` and
        // is freed once.
        unsafe { Allocations::drop_recorded_buffer(data as u64) };
    }
    LIVE.with(|l| l.set(0));
    let foreign = FOREIGN_FAULT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    FAULT
        .with(|f| f.borrow_mut().take())
        .or(foreign)
        .map_or(Ok(()), Err)
}

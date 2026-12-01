//! The allocation core shared by native sequence runtimes. Policies handle
//! failure reporting and ownership bookkeeping around the same C allocator.
use core::ffi::c_void;
use core::marker::PhantomData;

#[repr(C)]
pub struct Header {
    len: u64,
    cap: u64,
    data: u64,
}

impl Header {
    pub const EMPTY: Self = Self {
        len: 0,
        cap: 0,
        data: 0,
    };
}

const HEADER_BYTES: usize = size_of::<Header>();
pub const INLINE_BYTES: usize = 65_536;
pub const FIRST_INLINE_BYTES: u64 = 32;
pub const BUFFER_PREFIX: usize = size_of::<u64>();
const MIN_CAPACITY: u64 = 4;
const GROWTH_FACTOR: u64 = 2;
const BYTE_STRIDE: u64 = 1;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
}

pub trait Policy {
    fn empty() -> &'static Header;
    fn out_of_memory() -> !;
    fn capacity_overflow() -> !;
    fn count(delta: i64);
    fn record_header(_header: u64) {}
    fn record_growth(_header: u64, _old_data: u64, _new_data: u64) {}
    fn take_header(_header: u64) -> bool {
        true
    }
    fn take_buffer(_data: u64) -> bool {
        true
    }
}

pub struct Storage<P>(PhantomData<P>);

fn separate(header: u64, value: &Header) -> bool {
    value.cap != 0 && value.data != 0 && value.data != header.wrapping_add(HEADER_BYTES as u64)
}

impl<P: Policy> Storage<P> {
    fn bytes(count: u64, stride: u64) -> usize {
        count
            .checked_mul(stride.max(1))
            .filter(|&bytes| bytes <= isize::MAX as u64)
            .unwrap_or_else(|| P::capacity_overflow()) as usize
    }

    fn allocate(bytes: usize) -> *mut u8 {
        // SAFETY: the C allocator accepts any requested byte count.
        let ptr = unsafe { malloc(bytes).cast::<u8>() };
        if ptr.is_null() {
            P::out_of_memory();
        }
        ptr
    }

    fn capacity_with(extra: usize, bytes: usize) -> usize {
        bytes
            .checked_add(extra)
            .unwrap_or_else(|| P::capacity_overflow())
    }

    fn buffer(bytes: usize) -> *mut u8 {
        let block = Self::allocate(Self::capacity_with(BUFFER_PREFIX, bytes));
        P::count(1);
        // SAFETY: the prefix is inside the new allocation.
        unsafe { block.add(BUFFER_PREFIX) }
    }

    pub fn new_sequence(cap: u64, stride: u64) -> u64 {
        let header = Self::allocate(HEADER_BYTES).cast::<Header>();
        P::count(1);
        let data = if cap == 0 {
            0
        } else {
            Self::buffer(Self::bytes(cap, stride)) as u64
        };
        // SAFETY: `header` is a new aligned allocation of HEADER_BYTES.
        unsafe { header.write(Header { len: 0, cap, data }) };
        P::record_header(header as u64);
        header as u64
    }

    pub fn make(cap: u64, stride: u64) -> u64 {
        if cap == 0 {
            return P::empty() as *const Header as u64;
        }
        let bytes = Self::bytes(cap, stride);
        if bytes > INLINE_BYTES {
            return Self::new_sequence(cap, stride);
        }
        let block = Self::allocate(Self::capacity_with(HEADER_BYTES, bytes));
        let header = block.cast::<Header>();
        // SAFETY: the first HEADER_BYTES is the header, followed by `bytes`
        // writable bytes in the same allocation.
        let data = unsafe { block.add(HEADER_BYTES) } as u64;
        unsafe { header.write(Header { len: 0, cap, data }) };
        P::count(1);
        P::record_header(header as u64);
        header as u64
    }

    /// # Safety
    /// A unique live sequence header or inline String, or the shared empty
    /// header. The old data has `len` initialized elements of `stride` bytes.
    pub unsafe fn grow(handle: u64, stride: u64, needed: u64) -> u64 {
        if handle == P::empty() as *const Header as u64 {
            let floor = (FIRST_INLINE_BYTES / stride.max(1)).max(MIN_CAPACITY);
            return Self::make(needed.max(floor), stride);
        }
        // SAFETY: the caller supplies an exclusive live header.
        let header = unsafe { &mut *(handle as *mut Header) };
        if needed <= header.cap {
            return handle;
        }
        let cap = header
            .cap
            .saturating_mul(GROWTH_FACTOR)
            .max(MIN_CAPACITY)
            .max(needed);
        let bytes = Self::bytes(cap, stride);
        let old_data = header.data;
        let data = if separate(handle, header) {
            // SAFETY: this is the prefixed, separate C allocation.
            let base = unsafe { (old_data as *mut u8).sub(BUFFER_PREFIX) };
            let total = Self::capacity_with(BUFFER_PREFIX, bytes);
            let block = unsafe { realloc(base.cast(), total).cast::<u8>() };
            if block.is_null() {
                P::out_of_memory();
            }
            // SAFETY: the prefix is inside the successful new allocation.
            unsafe { block.add(BUFFER_PREFIX) }
        } else {
            let fresh = Self::buffer(bytes);
            if old_data != 0 {
                let initialized = Self::bytes(header.len, stride);
                // SAFETY: the caller's valid header guarantees its initialized
                // contents fit. The destination is a new disjoint allocation.
                unsafe {
                    core::ptr::copy_nonoverlapping(old_data as *const u8, fresh, initialized)
                };
            }
            fresh
        };
        P::record_growth(handle, old_data, data as u64);
        header.cap = cap;
        header.data = data as u64;
        handle
    }

    /// # Safety
    /// `owner` is a unique live String header. `suffix` is an initialized,
    /// valid UTF-8 view that stays live for the append, or borrows a range
    /// of the initialized `owner` bytes. Both headers must be live.
    pub unsafe fn push_str(owner: u64, suffix: u64) {
        // SAFETY: the caller supplies a live, aligned view header. End the
        // borrow before touching the owner in case they refer to the same header.
        let (data, len) = unsafe {
            let view = &*(suffix as *const Header);
            (view.data, view.len)
        };
        // SAFETY: `data, len` are the initialized byte range of that view.
        unsafe { Self::append(owner, data, len) };
    }

    /// # Safety
    /// `owner` is a unique live String header.
    pub unsafe fn push_char(owner: u64, scalar: u64) -> u64 {
        let Some(character) = u32::try_from(scalar).ok().and_then(char::from_u32) else {
            return 0;
        };
        let mut bytes = [0; char::MAX.len_utf8()];
        let suffix = character.encode_utf8(&mut bytes).as_bytes();
        // SAFETY: the local encoding stays initialized and live until it is copied.
        unsafe { Self::append(owner, suffix.as_ptr() as u64, suffix.len() as u64) };
        1
    }

    unsafe fn append(owner: u64, source: u64, n: u64) {
        if n == 0 {
            return;
        }
        let original = unsafe { &*(owner as *const Header) };
        let len = original.len;
        // If the source borrows the owner itself, retain the original offset
        // so an allocator move cannot invalidate the source before the copy.
        let offset = source
            .checked_sub(original.data)
            .filter(|&offset| offset <= len && n <= len.wrapping_sub(offset));
        let needed = len.checked_add(n).unwrap_or_else(|| P::capacity_overflow());
        // SAFETY: this is a live inline String; its header address never changes.
        unsafe { Self::grow(owner, BYTE_STRIDE, needed) };
        let grown = unsafe { &mut *(owner as *mut Header) };
        let data = grown.data as *mut u8;
        let source = match offset {
            // SAFETY: the identified range is backed by the preserved old contents.
            Some(offset) => unsafe { data.add(offset as usize) }.cast_const(),
            None => source as *const u8,
        };
        // SAFETY: the backing store now has `needed` bytes. Its appended
        // part is past the initialized bytes any alias may have borrowed.
        unsafe { core::ptr::copy_nonoverlapping(source, data.add(len as usize), n as usize) };
        grown.len = needed;
    }

    /// # Safety
    /// A live owned sequence handle, the shared empty header, or zero.
    pub unsafe fn drop_sequence(handle: u64) {
        if handle == 0 || handle == P::empty() as *const Header as u64 || !P::take_header(handle) {
            return;
        }
        // SAFETY: the live allocation was claimed by the caller's policy.
        unsafe { Self::drop_recorded_sequence(handle) };
    }

    /// # Safety
    /// A unique live allocation retired from a policy's sequence ledger.
    pub unsafe fn drop_recorded_sequence(handle: u64) {
        // SAFETY: this unique header allocation is live.
        let header = unsafe { &*(handle as *const Header) };
        if separate(handle, header) {
            // SAFETY: the separately owned buffer has the allocator prefix.
            unsafe { Self::drop_recorded_buffer(header.data) };
        }
        // SAFETY: the header itself was allocated by C malloc.
        unsafe { free((handle as *mut Header).cast()) };
        P::count(-1);
    }

    /// # Safety
    /// A live inline String owner address or zero. Only one caller can
    /// consume an owner. Cap zero is a read-only literal, not an allocation.
    pub unsafe fn drop_string(owner: u64) {
        if owner == 0 {
            return;
        }
        // SAFETY: the caller supplies an aligned live String header.
        let header = unsafe { &*(owner as *const Header) };
        if header.cap != 0 && header.data != 0 && P::take_buffer(header.data) {
            // SAFETY: owned String data is always a separate prefixed buffer.
            unsafe { Self::drop_recorded_buffer(header.data) };
        }
    }

    /// # Safety
    /// A unique prefixed buffer retired from a policy's buffer ledger.
    pub unsafe fn drop_recorded_buffer(data: u64) {
        // SAFETY: the pointer came from this runtime's buffer allocation.
        unsafe { free((data as *mut u8).sub(BUFFER_PREFIX).cast()) };
        P::count(-1);
    }
}

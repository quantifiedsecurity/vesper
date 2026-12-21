//! The host side of `vesper:run/foreign@0.1.0` ([`wit/run-foreign/run-foreign.wit`]):
//! how a `wasm32-wasip2` Vesper component calls the native libraries a
//! package's `.vsys` files import (#8174, part of #7767). The interface has two
//! functions: `exchange` sends one request frame and answers the byte length
//! of the reply it leaves pending, and `next` reads the pending reply eight
//! bytes at a time ([`ForeignHost::exchange_pending`], [`ForeignHost::next`]).
//! Both are scalar-valued, so a component lowers them without returning a
//! list.
//!
//! A WASI guest has its own linear memory, so no native pointer is valid on
//! both sides. The guest therefore never sees an address: it sends *frames*
//! (little-endian) that name libraries and symbols by index and carry every
//! buffer's bytes, and this host owns the native memory. A frame is `op:
//! u32` and the op's fields; a reply is `status: u32` and, for [`STATUS_OK`],
//! the op's fields, or a message (`u32` length and UTF-8 bytes) for any other
//! status. A request that cannot be decoded gets [`STATUS_INVALID`]; no
//! request makes the host trap.
//!
//! The authority is the one `vesper run` has natively: call a function of a
//! library the package declares, with integer words and buffers. It is off
//! unless the embedder allows it ([`ForeignHost::new`]): every operation but
//! [`OP_HELLO`] is then [`STATUS_DENIED`], and the guest declines the run with
//! the text it always had. A guest can call only symbols this host bound, or,
//! for an indirect call, an address this host handed out as a call result.
//!
//! The ops, in the order of a run:
//!
//! * [`OP_HELLO`]: no fields. Reply: `version: u32`, `allowed: u8`.
//! * [`OP_OPEN`]: `name: bytes`, `count: u32`, `dir: bytes` * count. A link
//!   name the process already links resolves in the process; any other is
//!   `dlopen`ed from each search directory, then the system path. Reply:
//!   `library: u32`, `path: bytes` (the file `dlopen`ed, empty for a library
//!   the process links). On failure, [`STATUS_NOT_FOUND`] and what each attempt
//!   said.
//! * [`OP_BIND`]: `library: u32`, `check: u8`, `symbol: bytes`. Reply:
//!   `symbol: u32`. With `check`, two names that resolve to different
//!   functions are [`STATUS_CONFLICT`].
//! * [`OP_CALL`]: `kind: u8` ([`TARGET_SYMBOL`] or [`TARGET_ADDRESS`]),
//!   `target: u64`, `count: u32`, (`value: u64`, `buffer: u32`) * count,
//!   `count: u32`, (`flags: u8`, `data: bytes`) * count, `result: u8`.
//!   A word whose buffer is not [`NO_BUFFER`] is replaced by that buffer's
//!   native address. Reply: `raw: u64`, `errno: u32`, `count: u32`, (`index:
//!   u32`, `data: bytes`) * count for each buffer flagged [`BUFFER_WRITTEN`],
//!   `has_text: u8` and, if set, `text: bytes`.
//! * [`OP_STDOUT_ASIDE`]: `on: u8`. Points the process's standard output at
//!   its standard error (and back), flushing C's buffers around the switch.
//! * [`OP_REPLAY`]: no fields. Reply: the previous reply again.
//!
//! [`wit/run-foreign/run-foreign.wit`]: ../wit/run-foreign/run-foreign.wit

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;

/// The interface a component imports.
pub const INTERFACE: &str = "vesper:run/foreign@0.1.0";
/// The interface's one function.
pub const EXCHANGE: &str = "exchange";
/// The interface's other function.
pub const NEXT: &str = "next";
/// The protocol revision [`OP_HELLO`] reports.
pub const PROTOCOL_VERSION: u32 = 1;

/// Request ops.
pub const OP_HELLO: u32 = 0;
/// See the module documentation.
pub const OP_OPEN: u32 = 1;
/// See the module documentation.
pub const OP_BIND: u32 = 2;
/// See the module documentation.
pub const OP_CALL: u32 = 3;
/// See the module documentation.
pub const OP_STDOUT_ASIDE: u32 = 4;
/// See the module documentation.
pub const OP_REPLAY: u32 = 5;

/// Reply statuses.
pub const STATUS_OK: u32 = 0;
/// The embedder did not allow native libraries, or the guest named an
/// address the host never handed out.
pub const STATUS_DENIED: u32 = 1;
/// The frame is malformed or over a limit.
pub const STATUS_INVALID: u32 = 2;
/// A library or symbol is not there, or a wide string address is not valid.
pub const STATUS_NOT_FOUND: u32 = 3;
/// Two names resolve to different functions in one run.
pub const STATUS_CONFLICT: u32 = 4;
/// A library or symbol index the host did not issue.
pub const STATUS_UNKNOWN_HANDLE: u32 = 5;

/// What a call's target field names.
pub const TARGET_SYMBOL: u8 = 0;
/// See [`TARGET_SYMBOL`].
pub const TARGET_ADDRESS: u8 = 1;
/// A word that is a plain value, not a buffer's address.
pub const NO_BUFFER: u32 = u32::MAX;
/// A buffer the call may write: its bytes come back.
pub const BUFFER_WRITTEN: u8 = 1;
/// A buffer of NUL-separated strings (and one extra NUL) that C receives as
/// a `char**` of the strings, ended by a null pointer.
pub const BUFFER_STRING_LIST: u8 = 2;
/// A call result the host reads as a NUL-terminated byte string.
pub const RESULT_CSTR: u8 = 1;
/// A call result the host reads as a NUL-terminated array of `u16`.
pub const RESULT_CWSTR: u8 = 2;
/// A call result that is the word itself.
pub const RESULT_WORD: u8 = 0;

/// Most argument words of a call (`@vesper/run`'s `MAX_WORDS`).
pub const MAX_WORDS: usize = 10;
/// Most bytes of one buffer.
pub const MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;
/// Most buffers of one call.
pub const MAX_BUFFERS: usize = 256;
/// Most search directories of an open.
pub const MAX_SEARCH_DIRS: usize = 1024;
/// Most bytes of a name, a directory or a symbol.
pub const MAX_NAME_BYTES: usize = 4096;
/// Most bytes of a request.
pub const MAX_REQUEST_BYTES: usize = 256 * 1024 * 1024;

/// The link names the process already links, as `@vesper/run-host` lists them.
#[cfg(not(target_os = "macos"))]
const PROCESS_LIBRARIES: [&str; 4] = ["c", "m", "pthread", "dl"];
#[cfg(target_os = "macos")]
const PROCESS_LIBRARIES: [&str; 5] = ["c", "m", "pthread", "dl", "System"];
#[cfg(target_os = "macos")]
const LIBRARY_SUFFIX: &str = ".dylib";
#[cfg(not(target_os = "macos"))]
const LIBRARY_SUFFIX: &str = ".so";
const LIBRARY_PREFIX: &str = "lib";
#[cfg(any(not(vesper_port), test))]
const SPACE_FOR_TERMINATOR: usize = 1;
const POINTER_BYTES: usize = std::mem::size_of::<u64>();
/// The wire widths of the frame fields.
const U32_BYTES: usize = std::mem::size_of::<u32>();
const U64_BYTES: usize = std::mem::size_of::<u64>();
/// A frame starts with its `op: u32`.
const OPCODE_BYTES: usize = U32_BYTES;
/// `next` reads the pending reply this many bytes at a time.
const REPLY_WORD_BYTES: usize = U64_BYTES;
/// A guest directory the preopens name relative paths against.
#[cfg(any(not(vesper_port), test))]
const GUEST_CWD: &str = ".";
const UTF16_UNIT_BYTES: usize = 2;
const STDOUT_FD: c_int = 1;
const STDERR_FD: c_int = 2;
/// `fflush`'s null stream: every open output stream.
const ALL_STREAMS: *mut c_void = ptr::null_mut();
const INVALID_WIDE_ADDRESS: &str = "run: invalid wide C string address";
const DLOPEN_FAILED: &str = "dlopen failed";

unsafe extern "C" {
    fn fflush(stream: *mut c_void) -> c_int;
}

/// A block of `malloc`ed memory, so C sees the alignment it expects.
struct CBuffer {
    address: *mut u8,
}

impl CBuffer {
    fn new(bytes: &[u8]) -> Option<CBuffer> {
        // SAFETY: `malloc` of a nonzero size; the copy stays inside it.
        unsafe {
            let address = libc::malloc(bytes.len().max(1)) as *mut u8;
            if address.is_null() {
                return None;
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), address, bytes.len());
            Some(CBuffer { address })
        }
    }
}

impl Drop for CBuffer {
    fn drop(&mut self) {
        // SAFETY: `address` came from `malloc` in `new`.
        unsafe { libc::free(self.address as *mut c_void) }
    }
}

/// The native libraries one component has opened.
pub struct ForeignHost {
    allowed: bool,
    libraries: Vec<(String, usize, String)>,
    symbols: Vec<usize>,
    bound: Vec<(Vec<u8>, usize)>,
    issued: HashSet<u64>,
    last_reply: Vec<u8>,
    pending: Vec<u8>,
    cursor: usize,
    aside: Option<c_int>,
    /// The guest path and host path of each preopened directory. Empty when
    /// the guest and the host share one namespace.
    mappings: Vec<(String, String)>,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let bytes = self.data.get(self.at..end)?;
        self.at = end;
        Some(bytes)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(U32_BYTES)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn u64(&mut self) -> Option<u64> {
        self.take(U64_BYTES)
            .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn bytes(&mut self, limit: usize) -> Option<&'a [u8]> {
        let length = self.u32()? as usize;
        if length > limit {
            return None;
        }
        self.take(length)
    }

    fn finished(&self) -> bool {
        self.at == self.data.len()
    }
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn failure(status: u32, message: &str) -> Vec<u8> {
    let mut out = status.to_le_bytes().to_vec();
    put_bytes(&mut out, message.as_bytes());
    out
}

fn success() -> Vec<u8> {
    STATUS_OK.to_le_bytes().to_vec()
}

fn invalid() -> Vec<u8> {
    failure(STATUS_INVALID, "run: malformed foreign request")
}

impl ForeignHost {
    /// A host that serves libraries only when `allowed`.
    pub fn new(allowed: bool) -> ForeignHost {
        ForeignHost {
            allowed,
            libraries: Vec::new(),
            symbols: Vec::new(),
            bound: Vec::new(),
            issued: HashSet::new(),
            last_reply: Vec::new(),
            pending: Vec::new(),
            cursor: 0,
            aside: None,
            mappings: Vec::new(),
        }
    }

    /// A host that serves libraries only when `allowed`, resolving the
    /// search directories a guest names through its preopened directories
    /// (`guest`, `host`): a directory outside every preopen is not searched.
    pub fn with_mappings(allowed: bool, mappings: Vec<(String, String)>) -> ForeignHost {
        let mut host = ForeignHost::new(allowed);
        host.mappings = mappings;
        host
    }

    /// The host path of a guest search directory, if the guest can see it.
    fn host_directory(&self, guest: &str) -> Option<String> {
        #[cfg(vesper_port)]
        {
            const HOST_DIR_NONE: u8 = 0;
            const HOST_DIR_PASSTHROUGH: u8 = 1;
            const HOST_DIR_RELATIVE: u8 = 2;
            const HOST_DIR_MATCHED: u8 = 3;

            let mut prefix_bytes = Vec::new();
            let mut prefix_spans = Vec::with_capacity(self.mappings.len() * 2);
            for (prefix, _) in &self.mappings {
                prefix_spans.push(prefix_bytes.len() as u64);
                prefix_spans.push(prefix.len() as u64);
                prefix_bytes.extend_from_slice(prefix.as_bytes());
            }
            let (code, idx, rest_start) =
                crate::binding::foreign_host_directory(guest, &prefix_bytes, &prefix_spans);
            match code {
                HOST_DIR_NONE => None,
                HOST_DIR_PASSTHROUGH => Some(guest.to_owned()),
                HOST_DIR_RELATIVE => {
                    let (_, host) = &self.mappings[idx as usize];
                    Some(format!("{}/{}", host.trim_end_matches('/'), guest))
                }
                HOST_DIR_MATCHED => {
                    let (_, host) = &self.mappings[idx as usize];
                    let rest = &guest[rest_start as usize..];
                    Some(if rest.is_empty() {
                        host.to_owned()
                    } else {
                        format!("{}/{}", host.trim_end_matches('/'), rest)
                    })
                }
                other => unreachable!("unexpected foreign_host_directory code {other}"),
            }
        }
        #[cfg(not(vesper_port))]
        {
            host_directory_ref(&self.mappings, guest)
        }
    }

    /// Answers one request frame and leaves the reply pending: its length.
    pub fn exchange_pending(&mut self, request: &[u8]) -> u32 {
        self.pending = self.exchange(request);
        self.cursor = 0;
        self.pending.len() as u32
    }

    /// The next eight bytes of the pending reply, little-endian, zero padded
    /// past its end.
    pub fn next_word(&mut self) -> u64 {
        let mut word = [0u8; REPLY_WORD_BYTES];
        let end = (self.cursor + word.len()).min(self.pending.len());
        if self.cursor < end {
            word[..end - self.cursor].copy_from_slice(&self.pending[self.cursor..end]);
        }
        self.cursor = end.max(self.cursor);
        u64::from_le_bytes(word)
    }

    /// Answers one request frame.
    pub fn exchange(&mut self, request: &[u8]) -> Vec<u8> {
        let reply = self.answer(request);
        if request.get(..OPCODE_BYTES) != Some(&OP_REPLAY.to_le_bytes()) {
            self.last_reply = reply.clone();
        }
        reply
    }

    fn answer(&mut self, request: &[u8]) -> Vec<u8> {
        if request.len() > MAX_REQUEST_BYTES {
            return invalid();
        }
        let mut reader = Reader {
            data: request,
            at: 0,
        };
        let Some(op) = reader.u32() else {
            return invalid();
        };
        if op == OP_HELLO {
            let mut out = success();
            out.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
            out.push(u8::from(self.allowed));
            return out;
        }
        if !self.allowed {
            return failure(
                STATUS_DENIED,
                "native libraries are not allowed in this host",
            );
        }
        let reply = match op {
            OP_OPEN => self.open(&mut reader),
            OP_BIND => self.bind(&mut reader),
            OP_CALL => self.call(&mut reader),
            OP_STDOUT_ASIDE => self.stdout_aside(&mut reader),
            OP_REPLAY => return self.last_reply.clone(),
            _ => None,
        };
        match reply {
            Some(reply) if reader.finished() => reply,
            _ => invalid(),
        }
    }

    fn open(&mut self, reader: &mut Reader) -> Option<Vec<u8>> {
        let name = std::str::from_utf8(reader.bytes(MAX_NAME_BYTES)?).ok()?;
        let count = reader.u32()? as usize;
        if count > MAX_SEARCH_DIRS {
            return None;
        }
        let mut guest_dirs = Vec::with_capacity(count);
        for _ in 0..count {
            guest_dirs.push(std::str::from_utf8(reader.bytes(MAX_NAME_BYTES)?).ok()?);
        }
        if !reader.finished() {
            return None;
        }
        let host_dirs: Vec<String> = guest_dirs
            .iter()
            .filter_map(|dir| self.host_directory(dir))
            .collect();
        let dirs: Vec<&str> = host_dirs.iter().map(String::as_str).collect();
        if let Some(index) = self
            .libraries
            .iter()
            .position(|(known, _, _)| known == name)
        {
            return Some(self.opened(index));
        }
        let (handle, path) = if PROCESS_LIBRARIES.contains(&name) {
            (libc::RTLD_DEFAULT as usize, String::new())
        } else {
            match open_library(name, &dirs) {
                Ok(opened) => opened,
                Err(tried) => return Some(failure(STATUS_NOT_FOUND, &tried)),
            }
        };
        self.libraries.push((name.to_owned(), handle, path));
        Some(self.opened(self.libraries.len() - 1))
    }

    fn opened(&self, index: usize) -> Vec<u8> {
        let mut out = success();
        out.extend_from_slice(&(index as u32).to_le_bytes());
        put_bytes(&mut out, self.libraries[index].2.as_bytes());
        out
    }

    fn bind(&mut self, reader: &mut Reader) -> Option<Vec<u8>> {
        let library = reader.u32()? as usize;
        let check = reader.u8()? != 0;
        let symbol = reader.bytes(MAX_NAME_BYTES)?;
        let Some(&(_, handle, _)) = self.libraries.get(library) else {
            return Some(failure(
                STATUS_UNKNOWN_HANDLE,
                "run: unknown foreign library",
            ));
        };
        let name = CString::new(symbol).ok()?;
        // SAFETY: `handle` came from `dlopen` or is `RTLD_DEFAULT`, and `name`
        // is NUL-terminated.
        let address = unsafe { libc::dlsym(handle as *mut c_void, name.as_ptr()) } as usize;
        if address == 0 {
            return Some(failure(
                STATUS_NOT_FOUND,
                "run: symbol is not in the library",
            ));
        }
        if check {
            match self.bound.iter().find(|(known, _)| known == symbol) {
                Some(&(_, previous)) if previous != address => {
                    return Some(failure(
                        STATUS_CONFLICT,
                        &format!(
                            "run: symbol '{}' resolves to different functions in two imported libraries",
                            String::from_utf8_lossy(symbol)
                        ),
                    ));
                }
                Some(_) => {}
                None => self.bound.push((symbol.to_vec(), address)),
            }
        }
        self.issued.insert(address as u64);
        let index = match self.symbols.iter().position(|&known| known == address) {
            Some(index) => index,
            None => {
                self.symbols.push(address);
                self.symbols.len() - 1
            }
        };
        let mut out = success();
        out.extend_from_slice(&(index as u32).to_le_bytes());
        Some(out)
    }

    fn call(&mut self, reader: &mut Reader) -> Option<Vec<u8>> {
        let kind = reader.u8()?;
        let target = reader.u64()?;
        let word_count = reader.u32()? as usize;
        if word_count > MAX_WORDS {
            return None;
        }
        let mut words = Vec::with_capacity(word_count);
        for _ in 0..word_count {
            words.push((reader.u64()?, reader.u32()?));
        }
        let buffer_count = reader.u32()? as usize;
        if buffer_count > MAX_BUFFERS {
            return None;
        }
        let mut specs = Vec::with_capacity(buffer_count);
        for _ in 0..buffer_count {
            specs.push((reader.u8()?, reader.bytes(MAX_BUFFER_BYTES)?));
        }
        let result = reader.u8()?;
        if result > RESULT_CWSTR || !reader.finished() {
            return None;
        }
        let callee = match kind {
            TARGET_SYMBOL => match self.symbols.get(target as usize) {
                Some(&address) => address,
                None => {
                    return Some(failure(
                        STATUS_UNKNOWN_HANDLE,
                        "run: unknown foreign symbol",
                    ));
                }
            },
            TARGET_ADDRESS => {
                if !self.issued.contains(&target) {
                    return Some(failure(
                        STATUS_DENIED,
                        "run: indirect call to an address the host did not hand out",
                    ));
                }
                target as usize
            }
            _ => return None,
        };
        // The buffers' native copies, kept alive past the call and the reads
        // of a result that may point into them.
        let mut buffers = Vec::with_capacity(specs.len());
        let mut addresses = Vec::with_capacity(specs.len());
        let mut keep = Vec::new();
        for &(flags, data) in &specs {
            let Some(buffer) = CBuffer::new(data) else {
                return Some(failure(
                    STATUS_INVALID,
                    "run: could not allocate a foreign argument buffer",
                ));
            };
            let mut address = buffer.address as usize;
            if flags & BUFFER_STRING_LIST != 0 {
                let Some(pointers) = string_pointers(address as u64, data) else {
                    return Some(failure(
                        STATUS_INVALID,
                        "run: could not allocate a foreign argument buffer",
                    ));
                };
                let Some(array) = CBuffer::new(&pointers) else {
                    return Some(failure(
                        STATUS_INVALID,
                        "run: could not allocate a foreign argument buffer",
                    ));
                };
                address = array.address as usize;
                keep.push(array);
            }
            addresses.push(address);
            buffers.push(buffer);
        }
        let mut arguments = Vec::with_capacity(words.len());
        for &(value, buffer) in &words {
            if buffer == NO_BUFFER {
                arguments.push(value);
            } else {
                arguments.push(*addresses.get(buffer as usize)? as u64);
            }
        }
        clear_errno();
        // SAFETY: the caller of the import asked for exactly this call of a
        // function of a library it declared; the words are the integers the
        // C ABI of its parameters carries.
        let raw = unsafe { call_words(callee, &arguments) };
        let os_error = last_errno();
        self.issued.insert(raw);
        let mut out = success();
        out.extend_from_slice(&raw.to_le_bytes());
        out.extend_from_slice(&os_error.to_le_bytes());
        let written: Vec<usize> = specs
            .iter()
            .enumerate()
            .filter(|(_, (flags, data))| flags & BUFFER_WRITTEN != 0 && !data.is_empty())
            .map(|(index, _)| index)
            .collect();
        out.extend_from_slice(&(written.len() as u32).to_le_bytes());
        for index in written {
            out.extend_from_slice(&(index as u32).to_le_bytes());
            // SAFETY: the buffer holds `data.len()` bytes.
            let bytes =
                unsafe { std::slice::from_raw_parts(buffers[index].address, specs[index].1.len()) };
            put_bytes(&mut out, bytes);
        }
        match result {
            // A null string result is `None`: no text follows.
            RESULT_CSTR | RESULT_CWSTR if raw == 0 => out.push(0),
            RESULT_CSTR => {
                out.push(1);
                // SAFETY: the library returned a NUL-terminated string.
                let text = unsafe { CStr::from_ptr(raw as usize as *const c_char) };
                put_bytes(&mut out, text.to_bytes());
            }
            RESULT_CWSTR => {
                let Some(text) = (unsafe { wide_string(raw) }) else {
                    return Some(failure(STATUS_NOT_FOUND, INVALID_WIDE_ADDRESS));
                };
                out.push(1);
                put_bytes(&mut out, &text);
            }
            _ => out.push(0),
        }
        Some(out)
    }

    fn stdout_aside(&mut self, reader: &mut Reader) -> Option<Vec<u8>> {
        let on = reader.u8()? != 0;
        // SAFETY: `fflush(NULL)`, `dup`, `dup2` and `close` on the process's
        // own descriptors.
        unsafe {
            fflush(ALL_STREAMS);
            if on && self.aside.is_none() {
                let saved = libc::dup(STDOUT_FD);
                if saved >= 0 {
                    libc::dup2(STDERR_FD, STDOUT_FD);
                    self.aside = Some(saved);
                }
            } else if !on && let Some(saved) = self.aside.take() {
                libc::dup2(saved, STDOUT_FD);
                libc::close(saved);
            }
        }
        Some(success())
    }
}

impl Drop for ForeignHost {
    fn drop(&mut self) {
        if let Some(saved) = self.aside.take() {
            // SAFETY: a descriptor this host duplicated.
            unsafe {
                fflush(ALL_STREAMS);
                libc::dup2(saved, STDOUT_FD);
                libc::close(saved);
            }
        }
    }
}

/// `dlopen`s `lib<name>` from each directory, then from the system's path:
/// the handle, or what each attempt said.
fn open_library(name: &str, dirs: &[&str]) -> Result<(usize, String), String> {
    let file = format!("{LIBRARY_PREFIX}{name}{LIBRARY_SUFFIX}");
    let mut candidates: Vec<String> = dirs.iter().map(|dir| format!("{dir}/{file}")).collect();
    candidates.push(file);
    let mut tried = String::new();
    for candidate in candidates {
        let Ok(path) = CString::new(candidate.as_bytes()) else {
            continue;
        };
        // SAFETY: `path` is NUL-terminated.
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
        if !handle.is_null() {
            return Ok((handle as usize, candidate));
        }
        // SAFETY: `dlerror` returns this thread's message or null.
        let reason = unsafe {
            let message = libc::dlerror();
            if message.is_null() {
                String::new()
            } else {
                CStr::from_ptr(message).to_string_lossy().into_owned()
            }
        };
        if !tried.is_empty() {
            tried.push_str("; ");
        }
        tried.push_str(&candidate);
        tried.push_str(": ");
        tried.push_str(if reason.is_empty() {
            DLOPEN_FAILED
        } else {
            &reason
        });
    }
    Err(tried)
}

/// The pointer array of a string list: one pointer per NUL-terminated string
/// of `data` less its extra final NUL, then a null pointer. An empty list is
/// just the null pointer.
fn string_pointers(base: u64, data: &[u8]) -> Option<Vec<u8>> {
    #[cfg(vesper_port)]
    {
        let (ok_count, count) = crate::binding::foreign_string_pointer_count(data);
        if !ok_count {
            return None;
        }
        let mut pointers = vec![0u8; count as usize * POINTER_BYTES];
        let (ok_write, written) =
            crate::binding::foreign_string_pointers_write(base, data, &mut pointers);
        if !ok_write {
            return None;
        }
        pointers.truncate(written as usize);
        Some(pointers)
    }
    #[cfg(not(vesper_port))]
    {
        string_pointers_ref(base, data)
    }
}

#[cfg(any(not(vesper_port), test))]
fn host_directory_ref(mappings: &[(String, String)], guest: &str) -> Option<String> {
    if mappings.is_empty() {
        return Some(guest.to_owned());
    }
    let mut best: Option<(usize, &str, &str)> = None;
    if !guest.starts_with('/') {
        // A relative path resolves against the `.` preopen, else the
        // first one, as the guest's own filesystem resolver does.
        let (_, host) = mappings
            .iter()
            .find(|(prefix, _)| prefix == GUEST_CWD)
            .unwrap_or(&mappings[0]);
        return Some(format!("{}/{}", host.trim_end_matches('/'), guest));
    }
    for (prefix, host) in mappings {
        let rest = if guest == prefix {
            Some("")
        } else {
            guest.strip_prefix(prefix.as_str()).and_then(|rest| {
                rest.strip_prefix('/')
                    .or(prefix.ends_with('/').then_some(rest))
            })
        };
        if let Some(rest) = rest
            && best.is_none_or(|(length, _, _)| prefix.len() > length)
        {
            best = Some((prefix.len(), host, rest));
        }
    }
    let (_, host, rest) = best?;
    Some(if rest.is_empty() {
        host.to_owned()
    } else {
        format!("{}/{}", host.trim_end_matches('/'), rest)
    })
}

#[cfg(any(not(vesper_port), test))]
fn string_pointers_ref(base: u64, data: &[u8]) -> Option<Vec<u8>> {
    let strings = data.get(..data.len().checked_sub(SPACE_FOR_TERMINATOR)?)?;
    let mut pointers = Vec::new();
    let mut start = true;
    for (offset, &byte) in strings.iter().enumerate() {
        if start {
            pointers.extend_from_slice(&(base + offset as u64).to_le_bytes());
        }
        start = byte == 0;
    }
    pointers.extend_from_slice(&[0; POINTER_BYTES]);
    Some(pointers)
}

/// The bytes of the `u16` array at `address`, up to its zero unit.
///
/// # Safety
/// `address` is null, misaligned, or the start of a terminated array.
unsafe fn wide_string(address: u64) -> Option<Vec<u8>> {
    if address == 0 || !address.is_multiple_of(UTF16_UNIT_BYTES as u64) {
        return None;
    }
    let mut text = Vec::new();
    let mut at = address as usize as *const u8;
    loop {
        // SAFETY: the caller promises the array is terminated.
        let unit = unsafe { [*at, *at.add(1)] };
        if unit == [0, 0] {
            return Some(text);
        }
        text.extend_from_slice(&unit);
        // SAFETY: still inside the array.
        at = unsafe { at.add(UTF16_UNIT_BYTES) };
    }
}

#[cfg(target_os = "macos")]
fn errno_location() -> *mut c_int {
    // SAFETY: always valid for the calling thread.
    unsafe { libc::__error() }
}

#[cfg(not(target_os = "macos"))]
fn errno_location() -> *mut c_int {
    // SAFETY: always valid for the calling thread.
    unsafe { libc::__errno_location() }
}

fn clear_errno() {
    // SAFETY: the thread's own errno.
    unsafe { *errno_location() = 0 }
}

fn last_errno() -> u32 {
    // SAFETY: the thread's own errno.
    unsafe { *errno_location() as u32 }
}

macro_rules! ladder {
    ($address:expr, $words:expr; $($count:literal => ($($index:literal),*)),*) => {
        match $words.len() {
            $($count => {
                let function: unsafe extern "C" fn($(ladder!(@word $index)),*) -> u64 =
                    unsafe { std::mem::transmute($address) };
                unsafe { function($($words[$index]),*) }
            })*
            _ => unreachable!("a call has at most MAX_WORDS words"),
        }
    };
    (@word $index:literal) => { u64 };
}

/// Calls the C function at `address` with `words` as its integer arguments.
///
/// # Safety
/// `address` is a function taking `words.len()` integer arguments.
unsafe fn call_words(address: usize, words: &[u64]) -> u64 {
    ladder!(address, words;
        0 => (),
        1 => (0),
        2 => (0, 1),
        3 => (0, 1, 2),
        4 => (0, 1, 2, 3),
        5 => (0, 1, 2, 3, 4),
        6 => (0, 1, 2, 3, 4, 5),
        7 => (0, 1, 2, 3, 4, 5, 6),
        8 => (0, 1, 2, 3, 4, 5, 6, 7),
        9 => (0, 1, 2, 3, 4, 5, 6, 7, 8),
        10 => (0, 1, 2, 3, 4, 5, 6, 7, 8, 9)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(op: u32) -> Vec<u8> {
        op.to_le_bytes().to_vec()
    }

    fn status(reply: &[u8]) -> u32 {
        u32::from_le_bytes(reply[..4].try_into().unwrap())
    }

    fn message(reply: &[u8]) -> String {
        let length = u32::from_le_bytes(reply[4..8].try_into().unwrap()) as usize;
        String::from_utf8_lossy(&reply[8..8 + length]).into_owned()
    }

    fn open(host: &mut ForeignHost, name: &str) -> Vec<u8> {
        let mut frame = request(OP_OPEN);
        put_bytes(&mut frame, name.as_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        host.exchange(&frame)
    }

    fn bind(host: &mut ForeignHost, library: u32, symbol: &str, check: bool) -> Vec<u8> {
        let mut frame = request(OP_BIND);
        frame.extend_from_slice(&library.to_le_bytes());
        frame.push(u8::from(check));
        put_bytes(&mut frame, symbol.as_bytes());
        host.exchange(&frame)
    }

    fn word(reply: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(reply[at..at + 4].try_into().unwrap())
    }

    /// A call frame of `kind` and `target` with `words`, `buffers` and a result kind.
    fn call(
        kind: u8,
        target: u64,
        words: &[(u64, u32)],
        buffers: &[(u8, &[u8])],
        result: u8,
    ) -> Vec<u8> {
        let mut frame = request(OP_CALL);
        frame.push(kind);
        frame.extend_from_slice(&target.to_le_bytes());
        frame.extend_from_slice(&(words.len() as u32).to_le_bytes());
        for &(value, buffer) in words {
            frame.extend_from_slice(&value.to_le_bytes());
            frame.extend_from_slice(&buffer.to_le_bytes());
        }
        frame.extend_from_slice(&(buffers.len() as u32).to_le_bytes());
        for &(flags, data) in buffers {
            frame.push(flags);
            put_bytes(&mut frame, data);
        }
        frame.push(result);
        frame
    }

    #[test]
    fn a_reply_is_read_eight_bytes_at_a_time() {
        let mut host = ForeignHost::new(false);
        let length = host.exchange_pending(&request(OP_HELLO));
        assert_eq!(length, 9);
        let mut bytes = Vec::new();
        for _ in 0..2 {
            bytes.extend_from_slice(&host.next_word().to_le_bytes());
        }
        assert_eq!(&bytes[..4], &STATUS_OK.to_le_bytes());
        assert_eq!(&bytes[4..8], &PROTOCOL_VERSION.to_le_bytes());
        assert_eq!(bytes[8], 0);
        assert_eq!(host.next_word(), 0);
    }

    #[test]
    fn a_denying_host_answers_hello_and_nothing_else() {
        let mut host = ForeignHost::new(false);
        let hello = host.exchange(&request(OP_HELLO));
        assert_eq!(status(&hello), STATUS_OK);
        assert_eq!(word(&hello, 4), PROTOCOL_VERSION);
        assert_eq!(hello[8], 0);
        assert_eq!(status(&open(&mut host, "c")), STATUS_DENIED);
        let reply = host.exchange(&call(TARGET_SYMBOL, 0, &[], &[], RESULT_WORD));
        assert_eq!(status(&reply), STATUS_DENIED);
    }

    #[test]
    fn malformed_requests_are_invalid_and_never_trap() {
        let mut host = ForeignHost::new(true);
        for frame in [
            vec![],
            vec![1],
            request(99),
            request(OP_OPEN),
            [request(OP_CALL), vec![0; 3]].concat(),
            [request(OP_STDOUT_ASIDE), vec![1, 1]].concat(),
        ] {
            assert_eq!(status(&host.exchange(&frame)), STATUS_INVALID, "{frame:?}");
        }
        let mut long = request(OP_CALL);
        long.push(TARGET_SYMBOL);
        long.extend_from_slice(&0u64.to_le_bytes());
        long.extend_from_slice(&(MAX_WORDS as u32 + 1).to_le_bytes());
        assert_eq!(status(&host.exchange(&long)), STATUS_INVALID);
    }

    #[test]
    fn strlen_runs_on_a_buffer_the_host_owns() {
        let mut host = ForeignHost::new(true);
        let library = open(&mut host, "c");
        assert_eq!(status(&library), STATUS_OK);
        let symbol = bind(&mut host, word(&library, 4), "strlen", false);
        assert_eq!(status(&symbol), STATUS_OK);
        let reply = host.exchange(&call(
            TARGET_SYMBOL,
            u64::from(word(&symbol, 4)),
            &[(0, 0)],
            &[(0, b"vesper\0")],
            RESULT_WORD,
        ));
        assert_eq!(status(&reply), STATUS_OK);
        assert_eq!(u64::from_le_bytes(reply[4..12].try_into().unwrap()), 6);
        // No written buffers and no text.
        assert_eq!(word(&reply, 16), 0);
        assert_eq!(reply[20], 0);
        // A replay answers the same bytes without a second call.
        assert_eq!(host.exchange(&request(OP_REPLAY)), reply);
    }

    #[test]
    fn a_written_buffer_comes_back() {
        let mut host = ForeignHost::new(true);
        let library = open(&mut host, "c");
        let symbol = bind(&mut host, word(&library, 4), "memset", false);
        // memset(buffer, 'x', 4)
        let reply = host.exchange(&call(
            TARGET_SYMBOL,
            u64::from(word(&symbol, 4)),
            &[(0, 0), (u64::from(b'x'), NO_BUFFER), (4, NO_BUFFER)],
            &[(BUFFER_WRITTEN, &[0, 0, 0, 0])],
            RESULT_WORD,
        ));
        assert_eq!(status(&reply), STATUS_OK);
        assert_eq!(word(&reply, 16), 1);
        assert_eq!(word(&reply, 20), 0);
        assert_eq!(word(&reply, 24), 4);
        assert_eq!(&reply[28..32], b"xxxx");
    }

    #[test]
    fn a_cstr_result_is_read_before_the_buffers_are_freed() {
        let mut host = ForeignHost::new(true);
        let library = open(&mut host, "c");
        let symbol = bind(&mut host, word(&library, 4), "strchr", false);
        // strchr("a/b", '/') points into the argument buffer.
        let reply = host.exchange(&call(
            TARGET_SYMBOL,
            u64::from(word(&symbol, 4)),
            &[(0, 0), (u64::from(b'/'), NO_BUFFER)],
            &[(0, b"a/b\0")],
            RESULT_CSTR,
        ));
        assert_eq!(status(&reply), STATUS_OK);
        assert_eq!(reply[20], 1);
        assert_eq!(word(&reply, 21), 2);
        assert_eq!(&reply[25..27], b"/b");
    }

    #[test]
    fn a_null_cstr_result_has_no_text() {
        let mut host = ForeignHost::new(true);
        let library = open(&mut host, "c");
        let symbol = bind(&mut host, word(&library, 4), "strchr", false);
        // strchr("abc", '/') finds nothing and answers NULL.
        let reply = host.exchange(&call(
            TARGET_SYMBOL,
            u64::from(word(&symbol, 4)),
            &[(0, 0), (u64::from(b'/'), NO_BUFFER)],
            &[(0, b"abc\0")],
            RESULT_CSTR,
        ));
        assert_eq!(status(&reply), STATUS_OK);
        assert_eq!(reply[20], 0);
        assert_eq!(reply.len(), 21);
    }

    #[test]
    fn search_directories_go_through_the_preopens() {
        let host = ForeignHost::with_mappings(
            true,
            vec![
                ("/project".into(), "/srv/project".into()),
                ("/project/deep".into(), "/mnt/deep".into()),
                (".".into(), "/work".into()),
            ],
        );
        let host_path = |guest: &str| host.host_directory(guest);
        assert_eq!(
            host_path("/project/lib").as_deref(),
            Some("/srv/project/lib")
        );
        assert_eq!(host_path("/project").as_deref(), Some("/srv/project"));
        assert_eq!(host_path("/project/deep/x").as_deref(), Some("/mnt/deep/x"));
        assert_eq!(host_path("/projectile"), None);
        assert_eq!(host_path("/etc"), None);
        assert_eq!(host_path("tests/lib").as_deref(), Some("/work/tests/lib"));
        let only =
            ForeignHost::with_mappings(true, vec![("/project".into(), "/srv/project".into())]);
        assert_eq!(
            only.host_directory("lib").as_deref(),
            Some("/srv/project/lib")
        );
        let shared = ForeignHost::new(true);
        assert_eq!(shared.host_directory("/etc").as_deref(), Some("/etc"));
    }

    #[test]
    fn a_string_list_becomes_a_null_ended_pointer_array() {
        let pointers = string_pointers(100, b"ab\0c\0\0d\0").unwrap();
        let addresses: Vec<u64> = pointers
            .chunks(POINTER_BYTES)
            .map(|chunk| u64::from_le_bytes(chunk.try_into().unwrap()))
            .collect();
        // "ab", "c", "" and "d" (the final NUL is the extra one), then null.
        assert_eq!(addresses, [100, 103, 105, 106, 0]);
        assert_eq!(
            string_pointers(100, b"\0").map(|bytes| bytes.len()),
            Some(POINTER_BYTES)
        );
    }

    #[test]
    fn symbol_conflicts_are_reported_when_checked() {
        let mut host = ForeignHost::new(true);
        let library = open(&mut host, "c");
        let index = word(&library, 4);
        assert_eq!(status(&bind(&mut host, index, "strlen", true)), STATUS_OK);
        assert_eq!(status(&bind(&mut host, index, "strlen", true)), STATUS_OK);
        let missing = bind(&mut host, index, "vesper_no_such_symbol", true);
        assert_eq!(status(&missing), STATUS_NOT_FOUND);
    }

    #[test]
    fn indirect_calls_need_an_address_the_host_handed_out() {
        let mut host = ForeignHost::new(true);
        let library = open(&mut host, "c");
        let forged = host.exchange(&call(TARGET_ADDRESS, 0x1000, &[], &[], RESULT_WORD));
        assert_eq!(status(&forged), STATUS_DENIED);
        let symbol = bind(&mut host, word(&library, 4), "getpid", false);
        let first = host.exchange(&call(
            TARGET_SYMBOL,
            u64::from(word(&symbol, 4)),
            &[],
            &[],
            RESULT_WORD,
        ));
        assert_eq!(status(&first), STATUS_OK);
        // An address `dlsym` returned is issued: recover it from the table.
        let address = host.symbols[word(&symbol, 4) as usize] as u64;
        let second = host.exchange(&call(TARGET_ADDRESS, address, &[], &[], RESULT_WORD));
        assert_eq!(status(&second), STATUS_OK);
        assert_eq!(first[4..12], second[4..12]);
    }

    #[test]
    fn a_missing_library_lists_each_attempt() {
        let mut host = ForeignHost::new(true);
        let mut frame = request(OP_OPEN);
        put_bytes(&mut frame, b"vesper_no_such_library");
        frame.extend_from_slice(&1u32.to_le_bytes());
        put_bytes(&mut frame, b"/nonexistent-dir");
        let reply = host.exchange(&frame);
        assert_eq!(status(&reply), STATUS_NOT_FOUND);
        let tried = message(&reply);
        assert!(
            tried.starts_with("/nonexistent-dir/libvesper_no_such_library"),
            "{tried}"
        );
        assert!(tried.contains("; libvesper_no_such_library"), "{tried}");
    }

    #[test]
    fn a_wide_string_stops_at_a_whole_zero_unit() {
        let units: [u16; 5] = [0x0100, 0xd83d, 0xde00, 0, 0x61];
        // SAFETY: the array ends in a zero unit.
        let text = unsafe { wide_string(units.as_ptr() as u64) }.unwrap();
        assert_eq!(text, [0, 1, 0x3d, 0xd8, 0, 0xde]);
        assert!(unsafe { wide_string(0) }.is_none());
        assert!(unsafe { wide_string(units.as_ptr() as u64 + 1) }.is_none());
    }

    #[cfg(vesper_port)]
    #[test]
    fn host_directory_matches_rust_reference() {
        let mapping_sets: Vec<Vec<(String, String)>> = vec![
            vec![],
            vec![("/in".into(), "/host/in".into())],
            vec![
                ("/".into(), "/root/".into()),
                ("/in".into(), "/host/in/".into()),
                ("/in/sub".into(), "/host/sub".into()),
                ("/trailing/".into(), "/host/trail/".into()),
                (".".into(), "/host/cwd/".into()),
            ],
            vec![
                ("/first".into(), "/host/first".into()),
                ("/second".into(), "/host/second".into()),
            ],
        ];
        let guests = [
            "",
            ".",
            "rel/lib",
            "/",
            "/in",
            "/in/",
            "/in/foo",
            "/in/sub",
            "/in/sub/bar",
            "/input",
            "/trailing",
            "/trailing/x",
            "/trailingx",
            "/first/a",
            "/firstly",
            "/other",
        ];
        for mappings in &mapping_sets {
            let host = ForeignHost::with_mappings(true, mappings.clone());
            for guest in guests {
                assert_eq!(
                    host.host_directory(guest),
                    host_directory_ref(mappings, guest),
                    "host_directory mismatch for guest `{guest}` with {mappings:?}"
                );
            }
        }
    }

    #[cfg(vesper_port)]
    #[test]
    fn string_pointers_matches_rust_reference() {
        let bases = [0u64, 0x1000, 0xDEAD_BEEF_0000_0000, u64::MAX - 32];
        let data_cases: &[&[u8]] = &[
            b"",
            b"\0",
            b"a\0\0",
            b"hello\0world\0\0",
            b"\0a\0\0",
            b"\0\0\0",
            b"one\0two\0three\0four\0\0",
        ];
        for &base in &bases {
            for &data in data_cases {
                assert_eq!(
                    string_pointers(base, data),
                    string_pointers_ref(base, data),
                    "string_pointers mismatch for base={base:#x} data={data:?}"
                );
            }
        }
    }
}

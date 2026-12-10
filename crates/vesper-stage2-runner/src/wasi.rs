//! The WASI 0.2 imports of a Stage 2 core module, served natively.
//!
//! A WASI 0.2 component's first core module imports the *lowered* canonical
//! ABI functions (`wasi:cli/environment@0.2.0` `get-arguments`, and so on):
//! plain core functions that write their results through a return pointer.
//! The component model is not needed to serve them, which is how Stage 2 runs
//! on shared memories and threads (a component cannot, #6872). This module is
//! the whole set the compiler's core module imports: arguments, environment,
//! preopens, the filesystem calls Stage 2 makes, and stdout/stderr.
//!
//! Layouts follow the canonical ABI of wasi:filesystem@0.2.0 and
//! wasi:io/streams@0.2.0; `tests/seed_core.rs` checks them against the seed.

use crate::threads::HostState;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use wasmtime::{Caller, Extern, Linker};

const ENVIRONMENT: &str = "wasi:cli/environment@0.2.0";
const PREOPENS: &str = "wasi:filesystem/preopens@0.2.0";
const TYPES: &str = "wasi:filesystem/types@0.2.0";
const STDOUT: &str = "wasi:cli/stdout@0.2.0";
const STDERR: &str = "wasi:cli/stderr@0.2.0";
const STREAMS: &str = "wasi:io/streams@0.2.0";
/// The guest's allocator and memory, as a component's core module exports
/// them.
const REALLOC_EXPORT: &str = "cabi_realloc";
const MEMORY_EXPORT: &str = "memory";

/// `error-code` of wasi:filesystem@0.2.0 (the cases Stage 2 can see).
mod code {
    pub const ACCESS: u8 = 0;
    pub const BAD_DESCRIPTOR: u8 = 3;
    pub const EXIST: u8 = 7;
    pub const INVALID: u8 = 12;
    pub const IO: u8 = 13;
    pub const IS_DIRECTORY: u8 = 14;
    pub const NO_ENTRY: u8 = 20;
    pub const NOT_DIRECTORY: u8 = 24;
    pub const NOT_EMPTY: u8 = 25;
}
/// `descriptor-type`.
const TYPE_UNKNOWN: u8 = 0;
const TYPE_DIRECTORY: u8 = 3;
const TYPE_SYMLINK: u8 = 5;
const TYPE_REGULAR: u8 = 6;
/// `open-flags` bits.
const OPEN_CREATE: u32 = 1;
const OPEN_DIRECTORY: u32 = 2;
const OPEN_EXCLUSIVE: u32 = 4;
const OPEN_TRUNCATE: u32 = 8;
/// `descriptor-flags` bits.
const DESC_WRITE: u32 = 2;
/// `stream-error::closed`, the second case of the variant.
const STREAM_CLOSED: u32 = 1;
/// A `result` that holds an error: its tag.
const RESULT_OK: u8 = 0;
const RESULT_ERR: u8 = 1;
/// Offsets inside the canonical-ABI results.
const PAYLOAD_32: u32 = 4;
const PAYLOAD_64: u32 = 8;
/// The size of a `list<string>` element and of an environment pair.
const STRING_BYTES: u32 = 8;
const PAIR_BYTES: u32 = 16;
/// A preopen entry: descriptor, name pointer, name length.
const PREOPEN_BYTES: u32 = 12;
/// `descriptor-stat` fields (relative to the result's start).
const STAT_TYPE: u32 = 8;
const STAT_LINKS: u32 = 16;
const STAT_SIZE: u32 = 24;
const STAT_ATIME: u32 = 32;
const STAT_MTIME: u32 = 56;
const STAT_CTIME: u32 = 80;
/// An `option<datetime>`: tag, then the seconds at +8 and nanoseconds at +16.
const DATETIME_SECONDS: u32 = 8;
const DATETIME_NANOS: u32 = 16;
/// Byte alignment of the strings and lists the runner allocates.
const BYTE_ALIGN: i32 = 1;
const WORD_ALIGN: i32 = 4;

/// A process-wide handle table entry.
enum Resource {
    Dir(PathBuf),
    File { file: Arc<File>, path: PathBuf },
    Entries(VecDeque<(u8, String)>),
    Stdout,
    Stderr,
}

/// The state every thread of a run shares: the process arguments, the
/// preopened directories and the handles.
pub struct WasiHost {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    /// (host directory, guest name)
    pub preopens: Vec<(PathBuf, String)>,
    table: Mutex<Vec<Option<Resource>>>,
}

impl WasiHost {
    pub fn new(
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: Option<String>,
        preopens: Vec<(PathBuf, String)>,
    ) -> Self {
        WasiHost {
            args,
            env,
            cwd,
            preopens,
            table: Mutex::new(Vec::new()),
        }
    }

    fn insert(&self, r: Resource) -> u32 {
        let mut t = self.table.lock().unwrap();
        if let Some(i) = t.iter().position(|s| s.is_none()) {
            t[i] = Some(r);
            return i as u32 + 1;
        }
        t.push(Some(r));
        t.len() as u32
    }

    fn drop_handle(&self, h: u32) {
        let mut t = self.table.lock().unwrap();
        if let Some(slot) = (h as usize).checked_sub(1).and_then(|i| t.get_mut(i)) {
            *slot = None;
        }
    }

    fn dir_path(&self, h: u32) -> Result<PathBuf, u8> {
        let t = self.table.lock().unwrap();
        match (h as usize).checked_sub(1).and_then(|i| t.get(i)) {
            Some(Some(Resource::Dir(p))) => Ok(p.clone()),
            Some(Some(_)) => Err(code::NOT_DIRECTORY),
            _ => Err(code::BAD_DESCRIPTOR),
        }
    }

    fn file(&self, h: u32) -> Result<Arc<File>, u8> {
        let t = self.table.lock().unwrap();
        match (h as usize).checked_sub(1).and_then(|i| t.get(i)) {
            Some(Some(Resource::File { file, .. })) => Ok(file.clone()),
            Some(Some(Resource::Dir(_))) => Err(code::IS_DIRECTORY),
            _ => Err(code::BAD_DESCRIPTOR),
        }
    }

    fn path_of(&self, h: u32) -> Result<PathBuf, u8> {
        let t = self.table.lock().unwrap();
        match (h as usize).checked_sub(1).and_then(|i| t.get(i)) {
            Some(Some(Resource::Dir(p))) => Ok(p.clone()),
            Some(Some(Resource::File { path, .. })) => Ok(path.clone()),
            _ => Err(code::BAD_DESCRIPTOR),
        }
    }
}

fn io_code(e: &std::io::Error) -> u8 {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => code::NO_ENTRY,
        PermissionDenied => code::ACCESS,
        AlreadyExists => code::EXIST,
        InvalidInput | InvalidData => code::INVALID,
        NotADirectory => code::NOT_DIRECTORY,
        IsADirectory => code::IS_DIRECTORY,
        DirectoryNotEmpty => code::NOT_EMPTY,
        _ => code::IO,
    }
}

/// `rel` under `base`, refusing absolute paths and `..` above `base`.
fn resolve(base: &Path, rel: &str) -> Result<PathBuf, u8> {
    let mut out = base.to_path_buf();
    let mut depth = 0usize;
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(n) => {
                out.push(n);
                depth += 1;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if depth == 0 {
                    return Err(code::ACCESS);
                }
                out.pop();
                depth -= 1;
            }
            Component::RootDir | Component::Prefix(_) => return Err(code::ACCESS),
        }
    }
    Ok(out)
}

fn type_of(m: &std::fs::Metadata) -> u8 {
    let t = m.file_type();
    if t.is_dir() {
        TYPE_DIRECTORY
    } else if t.is_symlink() {
        TYPE_SYMLINK
    } else if t.is_file() {
        TYPE_REGULAR
    } else {
        TYPE_UNKNOWN
    }
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, buf, off)
}
#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, buf, off)
}
#[cfg(unix)]
fn write_at(f: &File, buf: &[u8], off: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(f, buf, off)
}
#[cfg(windows)]
fn write_at(f: &File, buf: &[u8], off: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_write(f, buf, off)
}

/// The guest's linear memory as raw bytes. It is re-read after every guest
/// call, because `cabi_realloc` may grow (and move) it.
pub(crate) struct Guest {
    ptr: *mut u8,
    len: usize,
}

pub(crate) fn guest(c: &mut Caller<'_, HostState>) -> wasmtime::Result<Guest> {
    // Looking the export up by name costs a hash per call; the handle is
    // the same for the life of the instance.
    let cached = c.data().memory.get().cloned();
    let export = match cached {
        Some(e) => Some(e),
        None => {
            let e = c.get_export(MEMORY_EXPORT);
            if let Some(found) = e.clone() {
                let _ = c.data().memory.set(found);
            }
            e
        }
    };
    match export {
        Some(Extern::Memory(m)) => Ok(Guest {
            ptr: m.data_ptr(&*c),
            len: m.data_size(&*c),
        }),
        Some(Extern::SharedMemory(m)) => {
            let d = m.data();
            Ok(Guest {
                ptr: d.as_ptr() as *mut u8,
                len: d.len(),
            })
        }
        _ => Err(wasmtime::format_err!("the module exports no `memory`")),
    }
}

impl Guest {
    pub(crate) fn base(&self) -> *mut u8 {
        self.ptr
    }
    pub(crate) fn slice(&self, at: u32, len: u32) -> wasmtime::Result<&[u8]> {
        let end = at as usize + len as usize;
        if end > self.len {
            wasmtime::bail!("guest pointer {at:#x}+{len:#x} is out of bounds");
        }
        // SAFETY: bounds checked; the guest does not run during a host call
        // on this thread.
        Ok(unsafe { std::slice::from_raw_parts(self.ptr.add(at as usize), len as usize) })
    }
    pub(crate) fn put(&self, at: u32, bytes: &[u8]) -> wasmtime::Result<()> {
        let end = at as usize + bytes.len();
        if end > self.len {
            wasmtime::bail!("guest pointer {at:#x}+{:#x} is out of bounds", bytes.len());
        }
        // SAFETY: bounds checked.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(at as usize), bytes.len())
        };
        Ok(())
    }
    fn str(&self, at: u32, len: u32) -> wasmtime::Result<String> {
        Ok(String::from_utf8_lossy(self.slice(at, len)?).into_owned())
    }
}

fn alloc(c: &mut Caller<'_, HostState>, len: u32, align: i32) -> wasmtime::Result<u32> {
    let Some(Extern::Func(f)) = c.get_export(REALLOC_EXPORT) else {
        wasmtime::bail!("the module exports no `cabi_realloc`");
    };
    let p = f
        .typed::<(i32, i32, i32, i32), i32>(&*c)?
        .call(&mut *c, (0, 0, align, len as i32))?;
    Ok(p as u32)
}

/// Allocates a copy of `bytes` in the guest.
fn alloc_bytes(c: &mut Caller<'_, HostState>, bytes: &[u8]) -> wasmtime::Result<u32> {
    let p = alloc(c, bytes.len() as u32, BYTE_ALIGN)?;
    guest(c)?.put(p, bytes)?;
    Ok(p)
}

fn put_u32(g: &Guest, at: u32, v: u32) -> wasmtime::Result<()> {
    g.put(at, &v.to_le_bytes())
}
fn put_u64(g: &Guest, at: u32, v: u64) -> wasmtime::Result<()> {
    g.put(at, &v.to_le_bytes())
}

/// `result<_, error-code>` at `ret`.
fn unit_result(c: &mut Caller<'_, HostState>, ret: u32, r: Result<(), u8>) -> wasmtime::Result<()> {
    let g = guest(c)?;
    match r {
        Ok(()) => g.put(ret, &[RESULT_OK]),
        Err(e) => g.put(ret, &[RESULT_ERR, e]),
    }
}

/// `result<u32 handle, error-code>` at `ret`.
fn handle_result(
    c: &mut Caller<'_, HostState>,
    ret: u32,
    r: Result<u32, u8>,
) -> wasmtime::Result<()> {
    let g = guest(c)?;
    match r {
        Ok(h) => {
            g.put(ret, &[RESULT_OK])?;
            put_u32(&g, ret + PAYLOAD_32, h)
        }
        Err(e) => {
            g.put(ret, &[RESULT_ERR])?;
            g.put(ret + PAYLOAD_32, &[e])
        }
    }
}

fn datetime(g: &Guest, at: u32, t: std::io::Result<SystemTime>) -> wasmtime::Result<()> {
    match t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
        Some(d) => {
            g.put(at, &[1])?;
            put_u64(g, at + DATETIME_SECONDS, d.as_secs())?;
            put_u32(g, at + DATETIME_NANOS, d.subsec_nanos())
        }
        None => g.put(at, &[0]),
    }
}

fn stat_result(
    c: &mut Caller<'_, HostState>,
    ret: u32,
    r: std::io::Result<std::fs::Metadata>,
) -> wasmtime::Result<()> {
    let g = guest(c)?;
    match r {
        Ok(m) => {
            g.put(ret, &[RESULT_OK])?;
            g.put(ret + STAT_TYPE, &[type_of(&m)])?;
            put_u64(&g, ret + STAT_LINKS, 1)?;
            put_u64(&g, ret + STAT_SIZE, m.len())?;
            datetime(&g, ret + STAT_ATIME, m.accessed())?;
            datetime(&g, ret + STAT_MTIME, m.modified())?;
            datetime(&g, ret + STAT_CTIME, m.modified())
        }
        Err(e) => {
            g.put(ret, &[RESULT_ERR])?;
            g.put(ret + PAYLOAD_64, &[io_code(&e)])
        }
    }
}

macro_rules! host {
    ($c:ident) => {
        $c.data().wasi.clone()
    };
}

/// Defines every import a Stage 2 core module has.
pub fn add_to_linker(l: &mut Linker<HostState>) -> wasmtime::Result<()> {
    l.func_wrap(
        ENVIRONMENT,
        "get-arguments",
        |mut c: Caller<'_, HostState>, ret: i32| {
            let args = host!(c).args.clone();
            write_strings(
                &mut c,
                ret as u32,
                args.iter().map(|s| vec![s.as_str()]).collect(),
                1,
            )
        },
    )?;
    l.func_wrap(
        ENVIRONMENT,
        "get-environment",
        |mut c: Caller<'_, HostState>, ret: i32| {
            let env = host!(c).env.clone();
            write_strings(
                &mut c,
                ret as u32,
                env.iter()
                    .map(|(k, v)| vec![k.as_str(), v.as_str()])
                    .collect(),
                2,
            )
        },
    )?;
    l.func_wrap(
        ENVIRONMENT,
        "initial-cwd",
        |mut c: Caller<'_, HostState>, ret: i32| {
            let cwd = host!(c).cwd.clone();
            match cwd {
                Some(s) => {
                    let p = alloc_bytes(&mut c, s.as_bytes())?;
                    let g = guest(&mut c)?;
                    g.put(ret as u32, &[1])?;
                    put_u32(&g, ret as u32 + PAYLOAD_32, p)?;
                    put_u32(&g, ret as u32 + PAYLOAD_64, s.len() as u32)
                }
                None => guest(&mut c)?.put(ret as u32, &[0]),
            }
        },
    )?;
    l.func_wrap(
        PREOPENS,
        "get-directories",
        |mut c: Caller<'_, HostState>, ret: i32| {
            let w = host!(c);
            let n = w.preopens.len() as u32;
            let list = alloc(&mut c, n * PREOPEN_BYTES, WORD_ALIGN)?;
            for (i, (host_dir, name)) in w.preopens.iter().enumerate() {
                let h = w.insert(Resource::Dir(host_dir.clone()));
                let p = alloc_bytes(&mut c, name.as_bytes())?;
                let g = guest(&mut c)?;
                let at = list + i as u32 * PREOPEN_BYTES;
                put_u32(&g, at, h)?;
                put_u32(&g, at + PAYLOAD_32, p)?;
                put_u32(&g, at + PAYLOAD_64, name.len() as u32)?;
            }
            let g = guest(&mut c)?;
            put_u32(&g, ret as u32, list)?;
            put_u32(&g, ret as u32 + PAYLOAD_32, n)
        },
    )?;
    l.func_wrap(STDOUT, "get-stdout", |c: Caller<'_, HostState>| {
        host!(c).insert(Resource::Stdout) as i32
    })?;
    l.func_wrap(STDERR, "get-stderr", |c: Caller<'_, HostState>| {
        host!(c).insert(Resource::Stderr) as i32
    })?;
    l.func_wrap(
        STREAMS,
        "[method]output-stream.blocking-write-and-flush",
        |mut c: Caller<'_, HostState>, this: i32, ptr: i32, len: i32, ret: i32| {
            let bytes = guest(&mut c)?.slice(ptr as u32, len as u32)?.to_vec();
            let w = host!(c);
            let to_err = {
                let t = w.table.lock().unwrap();
                matches!(
                    (this as usize).checked_sub(1).and_then(|i| t.get(i)),
                    Some(Some(Resource::Stderr))
                )
            };
            let ok = if to_err {
                std::io::stderr().write_all(&bytes).is_ok()
            } else {
                let mut o = std::io::stdout().lock();
                o.write_all(&bytes).is_ok() && o.flush().is_ok()
            };
            let g = guest(&mut c)?;
            g.put(ret as u32, &[if ok { RESULT_OK } else { RESULT_ERR }])?;
            if !ok {
                put_u32(&g, ret as u32 + PAYLOAD_32, STREAM_CLOSED)?;
            }
            Ok(())
        },
    )?;
    for (module, name) in [
        (STREAMS, "[resource-drop]output-stream"),
        (TYPES, "[resource-drop]descriptor"),
        (TYPES, "[resource-drop]directory-entry-stream"),
    ] {
        l.func_wrap(module, name, |c: Caller<'_, HostState>, h: i32| {
            host!(c).drop_handle(h as u32);
        })?;
    }
    l.func_wrap(
        TYPES,
        "[method]descriptor.open-at",
        |mut c: Caller<'_, HostState>,
         this: i32,
         _pflags: i32,
         p: i32,
         n: i32,
         oflags: i32,
         dflags: i32,
         ret: i32| {
            let path = guest(&mut c)?.str(p as u32, n as u32)?;
            let w = host!(c);
            let r = open_at(&w, this as u32, &path, oflags as u32, dflags as u32);
            handle_result(&mut c, ret as u32, r)
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]descriptor.read",
        |mut c: Caller<'_, HostState>, this: i32, len: i64, off: i64, ret: i32| {
            // The signature is (self, length, offset, ret).
            let w = host!(c);
            let r = w.file(this as u32).and_then(|f| {
                let mut buf = vec![0u8; len as usize];
                let n = read_at(&f, &mut buf, off as u64).map_err(|e| io_code(&e))?;
                buf.truncate(n);
                Ok((buf, n == 0))
            });
            match r {
                Ok((buf, eof)) => {
                    let p = alloc_bytes(&mut c, &buf)?;
                    let g = guest(&mut c)?;
                    g.put(ret as u32, &[RESULT_OK])?;
                    put_u32(&g, ret as u32 + PAYLOAD_32, p)?;
                    put_u32(&g, ret as u32 + PAYLOAD_64, buf.len() as u32)?;
                    g.put(ret as u32 + 12, &[eof as u8])
                }
                Err(e) => {
                    let g = guest(&mut c)?;
                    g.put(ret as u32, &[RESULT_ERR])?;
                    g.put(ret as u32 + PAYLOAD_32, &[e])
                }
            }
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]descriptor.write",
        |mut c: Caller<'_, HostState>, this: i32, p: i32, n: i32, off: i64, ret: i32| {
            let bytes = guest(&mut c)?.slice(p as u32, n as u32)?.to_vec();
            let w = host!(c);
            let r = w
                .file(this as u32)
                .and_then(|f| write_all_at(&f, &bytes, off as u64).map_err(|e| io_code(&e)));
            let g = guest(&mut c)?;
            match r {
                Ok(()) => {
                    g.put(ret as u32, &[RESULT_OK])?;
                    put_u64(&g, ret as u32 + PAYLOAD_64, bytes.len() as u64)
                }
                Err(e) => {
                    g.put(ret as u32, &[RESULT_ERR])?;
                    g.put(ret as u32 + PAYLOAD_64, &[e])
                }
            }
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]descriptor.stat",
        |mut c: Caller<'_, HostState>, this: i32, ret: i32| {
            let w = host!(c);
            match w.path_of(this as u32) {
                Ok(p) => stat_result(&mut c, ret as u32, std::fs::metadata(p)),
                Err(e) => stat_err(&mut c, ret as u32, e),
            }
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]descriptor.stat-at",
        |mut c: Caller<'_, HostState>, this: i32, pflags: i32, p: i32, n: i32, ret: i32| {
            let path = guest(&mut c)?.str(p as u32, n as u32)?;
            let w = host!(c);
            // path-flags bit 0 is symlink-follow.
            let follow = pflags & 1 != 0;
            match w.dir_path(this as u32).and_then(|d| resolve(&d, &path)) {
                Ok(full) => {
                    let md = if follow {
                        std::fs::metadata(full)
                    } else {
                        std::fs::symlink_metadata(full)
                    };
                    stat_result(&mut c, ret as u32, md)
                }
                Err(e) => stat_err(&mut c, ret as u32, e),
            }
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]descriptor.sync",
        |mut c: Caller<'_, HostState>, this: i32, ret: i32| {
            let w = host!(c);
            let r = w
                .file(this as u32)
                .and_then(|f| f.sync_all().map_err(|e| io_code(&e)));
            unit_result(&mut c, ret as u32, r)
        },
    )?;
    for (name, op) in [
        ("[method]descriptor.create-directory-at", PathOp::Mkdir),
        ("[method]descriptor.remove-directory-at", PathOp::Rmdir),
        ("[method]descriptor.unlink-file-at", PathOp::Unlink),
    ] {
        l.func_wrap(
            TYPES,
            name,
            move |mut c: Caller<'_, HostState>, this: i32, p: i32, n: i32, ret: i32| {
                let path = guest(&mut c)?.str(p as u32, n as u32)?;
                let w = host!(c);
                let r = w
                    .dir_path(this as u32)
                    .and_then(|d| resolve(&d, &path))
                    .and_then(|full| {
                        match op {
                            PathOp::Mkdir => std::fs::create_dir(full),
                            PathOp::Rmdir => std::fs::remove_dir(full),
                            PathOp::Unlink => std::fs::remove_file(full),
                        }
                        .map_err(|e| io_code(&e))
                    });
                unit_result(&mut c, ret as u32, r)
            },
        )?;
    }
    l.func_wrap(
        TYPES,
        "[method]descriptor.rename-at",
        |mut c: Caller<'_, HostState>,
         this: i32,
         op: i32,
         on: i32,
         new_dir: i32,
         np: i32,
         nn: i32,
         ret: i32| {
            let old = guest(&mut c)?.str(op as u32, on as u32)?;
            let new = guest(&mut c)?.str(np as u32, nn as u32)?;
            let w = host!(c);
            let r = (|| {
                let from = resolve(&w.dir_path(this as u32)?, &old)?;
                let to = resolve(&w.dir_path(new_dir as u32)?, &new)?;
                std::fs::rename(from, to).map_err(|e| io_code(&e))
            })();
            unit_result(&mut c, ret as u32, r)
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]descriptor.read-directory",
        |mut c: Caller<'_, HostState>, this: i32, ret: i32| {
            let w = host!(c);
            let r = w.path_of(this as u32).and_then(|p| {
                let mut entries = VecDeque::new();
                for e in std::fs::read_dir(p).map_err(|e| io_code(&e))? {
                    let e = e.map_err(|e| io_code(&e))?;
                    let t = e.file_type().map(|t| {
                        if t.is_dir() {
                            TYPE_DIRECTORY
                        } else if t.is_symlink() {
                            TYPE_SYMLINK
                        } else if t.is_file() {
                            TYPE_REGULAR
                        } else {
                            TYPE_UNKNOWN
                        }
                    });
                    entries.push_back((
                        t.unwrap_or(TYPE_UNKNOWN),
                        e.file_name().to_string_lossy().into_owned(),
                    ));
                }
                Ok(w.insert(Resource::Entries(entries)))
            });
            handle_result(&mut c, ret as u32, r)
        },
    )?;
    l.func_wrap(
        TYPES,
        "[method]directory-entry-stream.read-directory-entry",
        |mut c: Caller<'_, HostState>, this: i32, ret: i32| {
            let w = host!(c);
            let next = {
                let mut t = w.table.lock().unwrap();
                match (this as usize).checked_sub(1).and_then(|i| t.get_mut(i)) {
                    Some(Some(Resource::Entries(q))) => Ok(q.pop_front()),
                    _ => Err(code::BAD_DESCRIPTOR),
                }
            };
            match next {
                Ok(Some((ty, name))) => {
                    let p = alloc_bytes(&mut c, name.as_bytes())?;
                    let g = guest(&mut c)?;
                    g.put(ret as u32, &[RESULT_OK])?;
                    g.put(ret as u32 + PAYLOAD_32, &[1])?;
                    g.put(ret as u32 + PAYLOAD_64, &[ty])?;
                    put_u32(&g, ret as u32 + 12, p)?;
                    put_u32(&g, ret as u32 + 16, name.len() as u32)
                }
                Ok(None) => {
                    let g = guest(&mut c)?;
                    g.put(ret as u32, &[RESULT_OK])?;
                    g.put(ret as u32 + PAYLOAD_32, &[0])
                }
                Err(e) => {
                    let g = guest(&mut c)?;
                    g.put(ret as u32, &[RESULT_ERR])?;
                    g.put(ret as u32 + PAYLOAD_32, &[e])
                }
            }
        },
    )?;
    Ok(())
}

#[derive(Clone, Copy)]
enum PathOp {
    Mkdir,
    Rmdir,
    Unlink,
}

fn stat_err(c: &mut Caller<'_, HostState>, ret: u32, e: u8) -> wasmtime::Result<()> {
    let g = guest(c)?;
    g.put(ret, &[RESULT_ERR])?;
    g.put(ret + PAYLOAD_64, &[e])
}

fn write_all_at(f: &File, mut buf: &[u8], mut off: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        let n = write_at(f, buf, off)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        off += n as u64;
    }
    Ok(())
}

fn open_at(w: &WasiHost, dir: u32, path: &str, oflags: u32, dflags: u32) -> Result<u32, u8> {
    let full = resolve(&w.dir_path(dir)?, path)?;
    let md = std::fs::metadata(&full);
    let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    if oflags & OPEN_DIRECTORY != 0 || is_dir {
        return match md {
            Ok(m) if m.is_dir() => Ok(w.insert(Resource::Dir(full))),
            Ok(_) => Err(code::NOT_DIRECTORY),
            Err(e) => Err(io_code(&e)),
        };
    }
    let write = dflags & DESC_WRITE != 0;
    let mut o = OpenOptions::new();
    o.read(true)
        .write(write)
        .create(oflags & OPEN_CREATE != 0 && write)
        .truncate(oflags & OPEN_TRUNCATE != 0 && write);
    if oflags & OPEN_CREATE != 0 && oflags & OPEN_EXCLUSIVE != 0 {
        o.create_new(true).write(true);
    }
    let file = o.open(&full).map_err(|e| io_code(&e))?;
    Ok(w.insert(Resource::File {
        file: Arc::new(file),
        path: full,
    }))
}

/// Writes a `list<string>` (or list of `fields` strings per element) to
/// `ret`.
fn write_strings(
    c: &mut Caller<'_, HostState>,
    ret: u32,
    items: Vec<Vec<&str>>,
    fields: u32,
) -> wasmtime::Result<()> {
    let elem = if fields == 1 {
        STRING_BYTES
    } else {
        PAIR_BYTES
    };
    let list = alloc(c, items.len() as u32 * elem, WORD_ALIGN)?;
    for (i, item) in items.iter().enumerate() {
        for (j, s) in item.iter().enumerate() {
            let p = alloc_bytes(c, s.as_bytes())?;
            let g = guest(c)?;
            let at = list + i as u32 * elem + j as u32 * STRING_BYTES;
            put_u32(&g, at, p)?;
            put_u32(&g, at + PAYLOAD_32, s.len() as u32)?;
        }
    }
    let g = guest(c)?;
    put_u32(&g, ret, list)?;
    put_u32(&g, ret + PAYLOAD_32, items.len() as u32)
}

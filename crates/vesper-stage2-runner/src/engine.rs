//! Wasmtime operations used by the two hosts' shared lowered WASI imports.

pub(crate) use crate::threads::HostState;
pub(crate) use wasmtime::{Caller, Extern, Linker, Result as HostResult};

pub(crate) fn host_error(message: impl Into<String>) -> wasmtime::Error {
    wasmtime::format_err!("{}", message.into())
}

pub(crate) fn memory_span(c: &Caller<'_, HostState>, export: &Extern) -> Option<(*mut u8, usize)> {
    match export {
        Extern::Memory(m) => Some((m.data_ptr(c), m.data_size(c))),
        Extern::SharedMemory(m) => {
            let data = m.data();
            Some((data.as_ptr() as *mut u8, data.len()))
        }
        _ => None,
    }
}

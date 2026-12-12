//! Wasmi operations used by the two hosts' shared lowered WASI imports.

use std::{cell::OnceCell, sync::Arc};
pub(crate) use wasmi::{Caller, Extern, Linker};

pub(crate) type HostResult<T> = Result<T, wasmi::Error>;

pub(crate) struct HostState {
    pub(crate) wasi: Arc<crate::wasi::WasiHost>,
    pub(crate) memory: OnceCell<Extern>,
    pub(crate) limits: wasmi::StoreLimits,
}

pub(crate) fn host_error(message: impl Into<String>) -> wasmi::Error {
    wasmi::Error::new(message.into())
}

pub(crate) fn memory_span(c: &Caller<'_, HostState>, export: &Extern) -> Option<(*mut u8, usize)> {
    let Extern::Memory(m) = export else {
        return None;
    };
    Some((m.data_ptr(c), m.data_size(c)))
}

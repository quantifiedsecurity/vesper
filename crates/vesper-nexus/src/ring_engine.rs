//! Core WebAssembly operations shared by the two filter brokers. Engine
//! selection is compile-time only. Rejected modules and traps never retry.

use crate::ring::{FILTER_EXPORT, FilterError, RingError};
#[cfg(feature = "ring-host")]
use wasmi as runtime;
#[cfg(not(feature = "ring-host"))]
use wasmtime as runtime;

pub(crate) use runtime::{
    AsContext, AsContextMut, Engine, Memory, Module, Store, StoreContextMut, TypedFunc,
};
use runtime::{Config, Instance, MemoryType};

pub(crate) fn init(error: runtime::Error) -> FilterError {
    FilterError::InitFailed(format!("{error:?}"))
}

pub(crate) fn engine() -> Result<Engine, FilterError> {
    let mut config = Config::default();
    config.consume_fuel(true);
    #[cfg(not(feature = "ring-host"))]
    return Engine::new(&config).map_err(init);
    #[cfg(feature = "ring-host")]
    Ok(Engine::new(&config))
}

pub(crate) fn memory<T>(store: &mut Store<T>, pages: u32) -> Result<Memory, RingError> {
    let ty = MemoryType::new(pages, Some(pages));
    #[cfg(not(feature = "ring-host"))]
    let ty = ty.map_err(|e| RingError::Config(format!("{e:?}")))?;
    Memory::new(store, ty).map_err(|e| RingError::Config(format!("{e:?}")))
}

pub(crate) fn out_of_fuel(error: &runtime::Error) -> bool {
    #[cfg(not(feature = "ring-host"))]
    return matches!(
        error.downcast_ref::<runtime::Trap>(),
        Some(runtime::Trap::OutOfFuel)
    );
    #[cfg(feature = "ring-host")]
    matches!(error.as_trap_code(), Some(runtime::TrapCode::OutOfFuel))
}

pub(crate) fn instantiate(
    store: &mut Store<()>,
    module: &Module,
    memory: Memory,
    budget: u64,
) -> Result<TypedFunc<i32, i32>, FilterError> {
    // A start function can loop before the first filter call.
    store.set_fuel(budget).map_err(init)?;
    let instance = Instance::new(&mut *store, module, &[memory.into()]).map_err(|e| {
        if out_of_fuel(&e) {
            FilterError::InitOutOfFuel
        } else {
            init(e)
        }
    })?;
    instance.get_typed_func(store, FILTER_EXPORT).map_err(init)
}

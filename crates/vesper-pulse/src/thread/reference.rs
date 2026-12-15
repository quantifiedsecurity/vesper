//! The pool's threads over `std::thread`.
use std::{io, thread};

pub(crate) use thread::{JoinHandle, Scope, ScopedJoinHandle};

/// Run `f` with a scope whose threads are all joined before this returns.
pub(crate) fn scope<'env, F, T>(f: F) -> T
where
    F: for<'scope> FnOnce(&'scope Scope<'scope, 'env>) -> T,
{
    thread::scope(f)
}

/// Start a named thread in `scope`.
pub(crate) fn spawn_scoped<'scope, 'env, F, T>(
    scope: &'scope Scope<'scope, 'env>,
    name: String,
    f: F,
) -> io::Result<ScopedJoinHandle<'scope, T>>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    thread::Builder::new().name(name).spawn_scoped(scope, f)
}

/// Start a named thread that outlives the caller's stack.
pub(crate) fn spawn<F, T>(name: String, f: F) -> io::Result<JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    thread::Builder::new().name(name).spawn(f)
}

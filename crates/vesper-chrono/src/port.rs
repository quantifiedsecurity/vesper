//! The generated binding of the Vesper package (`vesper/src/lib.ves`).

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod vesper;

// The perf_event_open capture edge (`vesper-perf/<arch>/src/lib.ves`), one
// package per Linux architecture with the same binding.
#[cfg(vesper_perf)]
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/perf_binding.rs"]
pub(crate) mod perf;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/watch_binding.rs"]
mod watch;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[derive(Debug)]
pub(crate) struct AsyncWatch(watch::WriteWatch);

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
impl AsyncWatch {
    // Register only a mapping owned by the caller. Collect while it is live
    // and quiescent. Drop releases the descriptors even after a fiber exits.
    pub(crate) fn register((base, end): (u64, u64)) -> std::io::Result<Self> {
        let size = end.checked_sub(base).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad watch range")
        })?;
        match watch::watch_start(base, size) {
            watch::WatchStart::Ready(value) => Ok(Self(value)),
            watch::WatchStart::Unavailable(errno) | watch::WatchStart::SetupFailed(errno) => {
                Err(std::io::Error::from_raw_os_error(errno as i32))
            }
        }
    }

    pub(crate) fn take_dirty(&self) -> std::io::Result<Vec<u64>> {
        match watch::watch_take(self.0) {
            (0, pages) => Ok(pages),
            (errno, _) => Err(std::io::Error::from_raw_os_error(errno as i32)),
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
impl Drop for AsyncWatch {
    fn drop(&mut self) {
        watch::watch_end(self.0);
    }
}

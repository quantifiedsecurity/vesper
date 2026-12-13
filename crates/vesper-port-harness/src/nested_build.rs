//! Running the nested compiler build from a port build script.
//!
//! Every port crate's build script calls [`crate::compiler`]. The first one
//! runs the nested optimized compiler build, and the rest wait for it. Cargo
//! counts each running build script as one job, so the waiting scripts used
//! to hold every outer job slot: on 2026-12-12 a clean `cargo build -j8` sat
//! 28 of its 36 minutes with 8 blocked scripts, the nested build running one
//! rustc at a time and nothing else moving.
//!
//! While it waits and while the nested build runs, a script now returns its
//! implicit token to the outer jobserver and takes one back afterwards, as
//! the `jobserver` crate documents for [`jobserver::Client::release_raw`].
//! The nested build joins the same jobserver, so it and the rest of the
//! outer build share the outer `-j`. The scripts take turns on a lock file
//! before starting Cargo, so the waiting ones are idle build scripts rather
//! than one nested Cargo each (about 100 MB apiece, and a clean build starts
//! some 60 of them at once).

use std::fs::OpenOptions;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// The lock file, in the nested target directory, that port build scripts
/// take turns on.
const LOCK_FILE: &str = "port-build-scripts.lock";

/// Run `command`, the nested Cargo build of `program`, alone among this
/// build's port scripts, with this script's job slot lent to the outer
/// build until it finishes.
pub(crate) fn run_alone(
    command: &mut Command,
    program: &Path,
    target_dir: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(target_dir).map_err(|e| format!("{}: {e}", target_dir.display()))?;
    let path = target_dir.join(LOCK_FILE);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let lent = LentSlot::lend(command);
    lock.lock()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let ran = crate::run(command, program);
    // Let the next script in before waiting for a slot of our own.
    drop(lock);
    drop(lent);
    ran
}

/// The outer build's jobserver, if this process runs under one.
fn outer() -> Option<&'static jobserver::Client> {
    static OUTER: OnceLock<Option<jobserver::Client>> = OnceLock::new();
    OUTER
        .get_or_init(|| {
            // SAFETY: the descriptors CARGO_MAKEFLAGS names were opened for
            // this process by Cargo and stay open for its lifetime; the
            // client duplicates them, and `check_pipe` refuses descriptors
            // that are not a pipe or FIFO.
            unsafe { jobserver::Client::from_env_ext(true) }.client.ok()
        })
        .as_ref()
}

/// This process's job slot, back in the outer pool until dropped.
struct LentSlot(Option<&'static jobserver::Client>);

impl LentSlot {
    /// Lend this build script's slot to the outer build for as long as the
    /// result lives, and let `command` (the nested Cargo) use the outer
    /// jobserver. Outside a jobserver nothing is lent.
    fn lend(command: &mut Command) -> Self {
        Self::lend_to(outer(), command)
    }

    fn lend_to(client: Option<&'static jobserver::Client>, command: &mut Command) -> Self {
        let Some(client) = client else {
            return LentSlot(None);
        };
        client.configure(command);
        LentSlot(client.release_raw().ok().map(|()| client))
    }
}

impl Drop for LentSlot {
    /// Take a slot back, waiting for one if the outer build is using them
    /// all, before the build script goes on working.
    fn drop(&mut self) {
        if let Some(client) = self.0 {
            // A jobserver that fails here is gone; the script finishes on
            // the slot Cargo still counts for it.
            let _ = client.acquire_raw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LentSlot;
    use std::sync::mpsc;
    use std::time::Duration;

    /// How long a free slot may take to reach a waiting thread.
    const FREE: Duration = Duration::from_secs(10);
    /// How long to watch a thread that must keep waiting for a slot.
    const HELD: Duration = Duration::from_millis(200);

    /// Start a thread that takes one slot from `client` and reports when it
    /// has it.
    fn take(client: &'static jobserver::Client) -> mpsc::Receiver<()> {
        let (sent, got) = mpsc::channel();
        std::thread::spawn(move || {
            client.acquire_raw().unwrap();
            sent.send(()).unwrap();
        });
        got
    }

    #[test]
    fn a_waiting_script_lends_its_slot_and_takes_one_back() {
        // One slot, held by this "script".
        let client: &'static jobserver::Client =
            Box::leak(Box::new(jobserver::Client::new(1).unwrap()));
        client.acquire_raw().unwrap();

        let mut command = std::process::Command::new("cargo");
        let lent = LentSlot::lend_to(Some(client), &mut command);
        take(client)
            .recv_timeout(FREE)
            .expect("the lent slot is free to others");
        client.release_raw().unwrap();
        drop(lent);
        let other = take(client);
        assert!(
            other.recv_timeout(HELD).is_err(),
            "the script holds its slot again"
        );
        client.release_raw().unwrap();
        other.recv_timeout(FREE).unwrap();

        let mut command = std::process::Command::new("cargo");
        assert!(LentSlot::lend_to(None, &mut command).0.is_none());
    }
}

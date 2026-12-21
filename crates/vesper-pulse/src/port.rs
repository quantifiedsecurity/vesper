//! The generated bindings of the Vesper ports: `vesper/src/frames.ves` and,
//! on Linux, the epoll and io_uring drivers (`vesper/epoll`, `vesper/uring`) and, on macOS, the kqueue driver (`vesper/kqueue`).

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow them (see the porting recipe).
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod vesper;

// The scheduler queues' binding (`vesper/src/scheduler.ves`), generated and
// committed like the frame stack's.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/scheduler_binding.rs"]
pub(crate) mod scheduler;

// The pool Rng's binding (`vesper/src/pool_rng.ves`), generated and committed
// like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/pool_rng_binding.rs"]
pub(crate) mod pool_rng;

#[cfg(target_os = "linux")]
#[allow(unsafe_code, missing_docs, dead_code, clippy::all, non_camel_case_types)]
#[rustfmt::skip]
#[path = "../port/epoll_binding.rs"]
pub(crate) mod epoll;

// The pool policy's binding (`vesper/src/pool_policy.ves`), generated and
// committed like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/pool_policy_binding.rs"]
pub(crate) mod pool_policy;

// The pool queue's binding (`vesper/src/pool_queue.ves`), generated and
// committed like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/pool_queue_binding.rs"]
pub(crate) mod pool_queue;

// The pool lifecycle's binding (`vesper/src/pool_lifecycle.ves`), generated and
// committed like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/pool_lifecycle_binding.rs"]
pub(crate) mod pool_lifecycle;

#[cfg(target_os = "linux")]
#[allow(unsafe_code, missing_docs, dead_code, clippy::all, non_camel_case_types)]
#[rustfmt::skip]
#[path = "../port/uring_binding.rs"]
pub(crate) mod uring;

#[cfg(target_os = "macos")]
#[allow(unsafe_code, missing_docs, dead_code, clippy::all, non_camel_case_types)]
#[rustfmt::skip]
#[path = "../port/kqueue_binding.rs"]
pub(crate) mod kqueue;

// The worker run queue's binding (`vesper/src/pool_deque.ves`), generated and
// committed like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/pool_deque_binding.rs"]
pub(crate) mod pool_deque;

// The IOCP policy's binding (`vesper/src-windows/iocp_policy.ves`), generated and
// committed like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/iocp_policy_binding.rs"]
pub(crate) mod iocp_policy;

// The driver-selection policy's binding (`vesper/src/select_policy.ves`),
// generated and committed like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/select_policy_binding.rs"]
pub(crate) mod select_policy;

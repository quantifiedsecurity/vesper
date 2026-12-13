mod ergonomics_support;
use ergonomics_support::{accepted, agree, rejects};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use vesper::{
    ast::{Item, Pass, REAP_PREFIX},
    check::fission::Grades,
    ir, parser,
};

const ASYNC: &str = include_str!("../examples/continuation_fission.ves");

struct Counting;
thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}
// SAFETY: pass the original layout and pointer through to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.set(ALLOCATIONS.get() + 1);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}
#[global_allocator]
static COUNTER: Counting = Counting;

fn solver_available() -> bool {
    std::env::var_os("BITWUZLA").is_some()
        || std::process::Command::new("bitwuzla")
            .arg("--version")
            .output()
            .is_ok()
}

const CELLS: u64 = 2;
const PAGE_BYTES: u64 = 8;

const BATCH: &str = include_str!("../examples/continuation_fission_batch.ves");
const RECORD: &str = include_str!("../examples/continuation_fission_record.ves");
const RECORD_BYTES: u64 = 3 * PAGE_BYTES;

#[test]
fn aggregate_loans_are_charged_per_word_and_complete_per_ticket() {
    let checked = accepted(RECORD);
    rejects(
        &RECORD.replace("EscrowMem @<= 24", "EscrowMem @<= 23"),
        "E0406",
    );
    if solver_available() {
        let entry = vesper::native::PulseEntry::compile(&checked.world, "example", 1, RECORD_BYTES)
            .unwrap();
        exercise_record(entry);
    }
}

fn exercise_record<L>(mut entry: vesper::native::PulseEntry<L>) {
    use std::task::Poll;
    assert!(entry.run(&[0, 4096]).is_err());
    assert!(entry.run(&[0, 4096, 2]).is_err());
    let (normal, claimed) = entry.run(&[5, 4096, 0]).unwrap().unwrap();
    assert_eq!(normal, 47);
    assert!(claimed.is_none());
    let (aborted, detached) = entry.run(&[5, 4096, 1]).unwrap().unwrap();
    assert_eq!(aborted, 0);
    let ticket = detached.unwrap();
    assert_eq!(ticket.operations(), 1);
    assert_eq!(entry.poll_one(), Some(Poll::Pending));
    assert!(ticket.complete(0));
    assert_eq!(entry.poll_one(), Some(Poll::Ready(())));
}

#[test]
fn compiled_worker_selects_the_live_ticket_set_at_each_cut() {
    use vesper::native::PulseEntry;
    if !solver_available() {
        return;
    }
    let checked = accepted(BATCH);
    let entry = PulseEntry::compile(&checked.world, "example", 1, 2 * PAGE_BYTES).unwrap();
    exercise_cuts(entry);
}

fn exercise_cuts<L>(mut entry: vesper::native::PulseEntry<L>) {
    use std::task::Poll;
    const ROUNDS: usize = 4096;
    let start = ALLOCATIONS.get();
    for _ in 0..ROUNDS {
        let (value, claim) = entry.run(&[0, 0]).unwrap().unwrap();
        assert_eq!(value, 42);
        assert!(claim.is_none());
        let (value, early) = entry.run(&[1, 0]).unwrap().unwrap();
        assert_eq!(value, 0);
        let early = early.unwrap();
        assert_eq!(early.operations(), 1);
        assert!(early.complete(0));
        assert_eq!(entry.poll_one(), Some(Poll::Ready(())));
        let (value, late) = entry.run(&[0, 1]).unwrap().unwrap();
        assert_eq!(value, 0);
        let late = late.unwrap();
        assert_eq!(late.operations(), 2);
        assert!(!early.complete(0));
        assert!(!late.complete(0));
        assert!(late.complete_at(1, 0));
        assert!(!late.complete_at(1, 0));
        assert_eq!(entry.poll_one(), Some(Poll::Pending));
        assert!(entry.run(&[0, 0]).unwrap().is_none());
        assert!(late.complete_at(0, 0));
        assert_eq!(entry.poll_one(), Some(Poll::Ready(())));
    }
    assert_eq!(ALLOCATIONS.get(), start);
}

#[test]
fn compiled_worker_returns_before_terminal_completion_without_allocating() {
    use vesper::native::PulseEntry;
    if !solver_available() {
        eprintln!("Bitwuzla unavailable, skipping compiled worker");
        return;
    }
    let checked = accepted(ASYNC);
    let entry = PulseEntry::compile(&checked.world, "example", CELLS, CELLS * PAGE_BYTES).unwrap();
    exercise_worker(entry);
}

#[cfg(target_os = "linux")]
#[test]
fn linked_worker_retains_its_image_until_the_last_poll() {
    use std::process::Command;
    use vesper::native::PulseObject;
    if !solver_available() || Command::new("cc").arg("--version").output().is_err() {
        eprintln!("Bitwuzla or cc unavailable, skipping linked worker");
        return;
    }
    let checked = accepted(BATCH);
    let obj = PulseObject::compile(&checked.world, "example", 1, 2 * PAGE_BYTES, None).unwrap();
    let (address, library) = link_worker(c"example", |_, input| {
        std::fs::write(input, obj.bytes()).unwrap()
    });
    // SAFETY: the worker owns the library linked from this object.
    exercise_cuts(unsafe { obj.bind(address, library) }.unwrap());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn stage2_object_detaches_into_an_admitted_shard() {
    if std::env::var_os("VESPER_STAGE2_CLI").is_none() || !solver_available() {
        eprintln!("set VESPER_STAGE2_CLI and BITWUZLA to test the standalone Pulse worker");
        return;
    }
    exercise_cuts(stage2_worker(BATCH, 2 * PAGE_BYTES));
    exercise_record(stage2_worker(RECORD, RECORD_BYTES));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn stage2_worker(source: &str, capacity: u64) -> vesper::native::PulseEntry<Library> {
    use std::{env, fs, process::Command};
    use vesper::native::PulseEntry;
    const CLI: &str = "VESPER_STAGE2_CLI";
    const WASMTIME: &str = "VESPER_PORT_WASMTIME";
    let cli = env::var_os(CLI).expect("set VESPER_STAGE2_CLI to bazel-bin/vesper-cli.wasm");
    let checked = accepted(source);
    let (address, library) = link_worker(c"vesper_pulse_example", |root, _| {
        fs::write(root.join("batch.ves"), source).unwrap();
        let output = Command::new(env::var_os(WASMTIME).unwrap_or_else(|| "wasmtime".into()))
            .args(["run", "--dir"])
            .arg(format!("{}::.", root.display()))
            .args(["--env", "TMPDIR=.", "--argv0", "vesper"])
            .arg(cli)
            .args([
                "emit",
                "--emit",
                "object",
                "--target",
                "x86_64-unknown-linux-gnu",
                "batch.ves",
                "-o",
                "worker.o",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    });
    // SAFETY: the CLI emitted the checked source, and the library owns the image.
    unsafe {
        PulseEntry::bind_checked_stage2(address, library, &checked.world, "example", 1, capacity)
    }
    .unwrap()
}

#[cfg(target_os = "linux")]
struct Library(*mut libc::c_void);

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod hardware {
    use super::*;
    use std::{
        fs::OpenOptions,
        io::{ErrorKind, Write},
        os::unix::fs::OpenOptionsExt,
    };
    use vesper::native::pulse_reads::{PAGE_BYTES as BLOCK, PulseReads};

    const ROUNDS: usize = 4096;
    const PATTERNS: [u8; 2] = [0x57, 0xab];
    const BUDGET: u64 = (BLOCK * PATTERNS.len()) as u64;

    #[repr(align(4096))]
    struct Aligned([u8; BLOCK]);

    // Run explicitly on an io_uring host from a direct-I/O filesystem.
    #[test]
    #[ignore = "requires Linux O_DIRECT, io_uring, Bitwuzla and VESPER_STAGE2_CLI"]
    fn stage2_direct_reads() {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_TMPFILE | libc::O_DIRECT)
            .mode(0o600)
            .open(".")
            .unwrap();
        for byte in PATTERNS {
            file.write_all(&Aligned([byte; BLOCK]).0).unwrap();
        }
        file.sync_all().unwrap();
        let entry = stage2_worker(BATCH, 2 * PAGE_BYTES);
        let mut reads = PulseReads::new(entry, file.into(), PATTERNS.len() as u16, BUDGET).unwrap();
        let offsets = [0, BLOCK as u64];
        assert!(reads.start(&[0, 2], &offsets).is_err());
        assert!(reads.start(&[0, 1], &[]).is_err());
        assert!(reads.start(&[0, 1], &[0, 0, 0]).is_err());
        assert!(reads.read_and_claim(&[0, 1], &offsets).is_err());
        assert_eq!(reads.read_and_claim(&[0, 0], &offsets).unwrap(), 42);
        assert_eq!(reads.page(1).unwrap(), &[PATTERNS[1]; BLOCK]);
        assert_eq!(reads.read_and_claim(&[0, 0], &[0, BUDGET]).unwrap(), 42);
        assert!(reads.page(1).unwrap().is_empty());
        let before = ALLOCATIONS.get();
        for _ in 0..ROUNDS {
            assert_eq!(reads.start(&[0, 1], &offsets).unwrap(), 0);
            assert_eq!(reads.page(0).unwrap_err().kind(), ErrorKind::WouldBlock);
            assert!(reads.poll(true).unwrap().is_pending());
            assert_eq!(
                reads.start(&[0, 1], &offsets).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
            assert!(reads.poll(true).unwrap().is_ready());
            for (i, byte) in PATTERNS.iter().enumerate() {
                assert_eq!(reads.page(i).unwrap(), &[*byte; BLOCK]);
            }
        }
        assert_eq!(ALLOCATIONS.get(), before);
        let mut cancelled = 0;
        for _ in 0..ROUNDS {
            reads.start(&[1, 0], &offsets[..1]).unwrap();
            reads.cancel().unwrap();
            assert!(reads.poll(true).unwrap().is_pending());
            assert_eq!(reads.page(0).unwrap_err().kind(), ErrorKind::WouldBlock);
            assert!(reads.poll(true).unwrap().is_ready());
            match reads.page(0) {
                Ok(bytes) => assert_eq!(bytes, &[PATTERNS[0]; BLOCK]),
                Err(e) => {
                    assert_eq!(e.raw_os_error(), Some(libc::ECANCELED));
                    cancelled += 1;
                }
            }
        }
        assert_eq!(ALLOCATIONS.get(), before);
        eprintln!("{cancelled} of {ROUNDS} direct reads cancelled");
        reads.shutdown().unwrap();
    }

    #[test]
    #[ignore = "requires Linux io_uring, Bitwuzla and VESPER_STAGE2_CLI"]
    fn stage2_cancel_blocked_read() {
        let (reader, _writer) = std::io::pipe().unwrap();
        let entry = stage2_worker(RECORD, RECORD_BYTES);
        let mut reads = PulseReads::new(entry, reader.into(), 1, BLOCK as u64).unwrap();
        let before = ALLOCATIONS.get();
        for _ in 0..ROUNDS {
            reads.start(&[0, BLOCK as u64, 1], &[0]).unwrap();
            reads.cancel().unwrap();
            reads.cancel().unwrap();
            assert!(reads.poll(true).unwrap().is_pending());
            assert_eq!(reads.page(0).unwrap_err().kind(), ErrorKind::WouldBlock);
            assert!(reads.poll(true).unwrap().is_ready());
            assert_eq!(
                reads.page(0).unwrap_err().raw_os_error(),
                Some(libc::ECANCELED)
            );
        }
        assert_eq!(ALLOCATIONS.get(), before);
        reads.start(&[0, BLOCK as u64, 1], &[0]).unwrap();
        assert!(reads.poll(false).unwrap().is_pending());
        reads.shutdown().unwrap();
    }
}

#[cfg(target_os = "linux")]
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the only owner of a successful dlopen handle.
        unsafe {
            libc::dlclose(self.0);
        }
    }
}

#[cfg(target_os = "linux")]
fn link_worker(
    symbol: &std::ffi::CStr,
    emit: impl FnOnce(&std::path::Path, &std::path::Path),
) -> (std::ptr::NonNull<u8>, Library) {
    use std::{ffi::CString, fs, process::Command, ptr::NonNull};
    let root = std::env::temp_dir().join(format!(
        "vesper-pulse-{}-{}-{:?}",
        symbol.to_str().unwrap(),
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&root).unwrap();
    let input = root.join("worker.o");
    let output = root.join("worker.so");
    emit(&root, &input);
    let linked = Command::new("cc")
        .arg("-shared")
        .arg(input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        linked.status.success(),
        "{}",
        String::from_utf8_lossy(&linked.stderr)
    );
    let path = CString::new(output.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: the test links this compiler's private object, loads its
    // declared entry and transfers ownership of the image to the worker.
    let linked = unsafe {
        let handle = libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        assert!(!handle.is_null());
        let library = Library(handle);
        let address = NonNull::new(libc::dlsym(handle, symbol.as_ptr()).cast()).unwrap();
        (address, library)
    };
    fs::remove_dir_all(root).unwrap();
    linked
}

fn exercise_worker<L>(mut entry: vesper::native::PulseEntry<L>) {
    use std::task::Poll;
    const ROUNDS: usize = 4096;
    assert!(entry.run(&[2]).is_err());
    let start = ALLOCATIONS.get();
    for _ in 0..ROUNDS {
        let (answer, token) = entry.run(&[0]).unwrap().unwrap();
        assert_eq!(answer, 42);
        assert!(token.is_none());
        let (answer, token) = entry.run(&[1]).unwrap().unwrap();
        assert_eq!(answer, 0);
        let first = token.unwrap();
        let second = entry.run(&[1]).unwrap().unwrap().1.unwrap();
        assert_eq!(entry.pending(), CELLS as usize);
        assert!(entry.run(&[1]).unwrap().is_none());
        assert_eq!(entry.poll_one(), Some(Poll::Pending));
        assert!(second.complete(1));
        assert_eq!(entry.poll_one(), Some(Poll::Ready(())));
        assert_eq!(entry.pending(), 1);
        assert!(first.complete(0));
        assert_eq!(entry.poll_one(), Some(Poll::Ready(())));
        assert!(!first.complete(0));
    }
    assert_eq!(ALLOCATIONS.get(), start);
}

#[test]
fn worker_admission_checks_the_entry_grade_without_wrapping() {
    use vesper::check::fission::admission::Admission;
    let checked = accepted(ASYNC);
    let prove = |fibers, capacity| Admission::for_worker(&checked.world, "main", fibers, capacity);
    assert!(prove(0, 1).is_err());
    assert!(
        prove(u64::MAX / 8 + 1, u64::MAX)
            .unwrap_err()
            .contains("overflows")
    );
    if !solver_available() {
        eprintln!("Bitwuzla unavailable, skipping solver invocation");
        return;
    }
    assert!(prove(4, 31).unwrap_err().contains("requires 32 bytes"));
    assert!(prove(4, 32).unwrap().allocate().unwrap().is_some());
    assert!(prove(u64::MAX / 8, u64::MAX).is_ok());
}
const SYNC: &str = r#"effect Stop { fn stop() -> u64; }
linear struct Tx {
    id: u64,
    reap(sink self, inout count: u64) {
        let Tx { id } = self;
        count = count +% id;
    }
}
fn done(sink tx: Tx) { let Tx { id } = tx; }
fn main() -> u64 {
    let mut count = 0u64;
    handle Stop in {
        let tx = Tx { id: 42 };
        let result = Stop::stop();
        done(sink tx);
        result
    } with {
        return x => x,
        stop(k) => { k.reap(); 0u64 },
    };
    count
}
"#;

#[test]
fn reaper_is_a_private_checked_function_and_reap_can_be_a_field() {
    let p = parser::parse(
        "linear struct Tx { reap: u64, reap(sink self, escrow dst: u64) eff [IoReap @ <= 1] { let Tx { reap } = self; } }",
    );
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let [Item::Adt(a), Item::Function(f)] = p.module.items.as_slice() else {
        panic!()
    };
    assert_eq!(a.variants[0].fields[0].name, "reap");
    assert_eq!(f.name, format!("{REAP_PREFIX}Tx"));
    assert_eq!(f.params[0].ty.name(), "Tx");
    assert_eq!(f.params[1].pass, Pass::Escrow);
    for input in [
        "linear struct Tx { reap(in self) {} }",
        "linear struct Tx { reap(sink self) {} reap(sink self) {} }",
        "linear struct Tx { reap(sink self) {} x: u64 }",
    ] {
        assert!(!parser::parse(input).diagnostics.is_empty(), "{input}");
    }
}

#[test]
fn wf_reap_and_normal_exhaustion() {
    rejects("copy struct T { x: u64, reap(sink self) {} }", "E0301");
    rejects("linear struct T { x: u64, reap(sink self) {} }", "E0302");
    rejects(
        "linear struct T { x: u64, reap(sink self) eff [Fail[u64]] { let T { x } = self; } }",
        "E0402",
    );
    rejects(
        "linear struct T { x: u64, reap(sink self, sink n: u64) { let T { x } = self; } }",
        "E0301",
    );
    rejects(&SYNC.replace("done(sink tx);", ""), "E0302");
    rejects(
        "effect Stop { fn stop() -> u64; }
        linear struct Guard { id: u64 }
        fn main() -> u64 {
            handle Stop in {
                let g = Guard { id: 0 };
                let value = Stop::stop(); let Guard { id } = g; value
            } with { return x => x, stop(k) => { k.reap(); 0u64 }, }
        }",
        "E0301",
    );
    rejects(
        "effect Stop { fn stop() -> u64; }
        linear struct Guard { id: u64 }
        fn work(sink g: Guard) -> u64 eff [Stop] {
            let value = Stop::stop(); let Guard { id } = g; value
        }",
        "E0402",
    );
}

#[test]
fn both_projections_and_sync_writeback() {
    assert_eq!(agree("reap_tx", SYNC), 42);
    assert_eq!(
        agree(
            "resume_tx",
            &SYNC.replace("{ k.reap(); 0u64 }", "k.resume(7u64)")
        ),
        0
    );
    assert_eq!(agree("escrow_entry", ASYNC), 42);
    assert_eq!(agree("escrow_batch", BATCH), 42);
}

#[test]
fn stateful_projection_and_grade_declarations() {
    let source = r#"effect Ask { fn ask() -> u64; }
        fn main() -> u64 {
            handle Ask state s = 1u64 in { Ask::ask() } with {
                return (x, s) => x +% s,
                ask(s, k) => k.resume(40u64, s +% 1u64),
            }
        }"#;
    assert_eq!(agree("resume_state", source), 42);
    rejects(&source.replace("effect Ask", "linear effect Ask"), "E0405");
    for row in [
        "IoReap",
        "EscrowMem @ <= -1",
        "IoReap @ <= 1, IoReap @ <= 2",
    ] {
        rejects(&format!("fn bad() eff [{row}] {{}}"), "E0406");
    }
    rejects("fn budget() eff [Stack @ <= 8] {}", "E1594");
}

#[test]
fn detachment_precedes_host_completion() {
    use vesper::runtime::{Execution, Runtime, Value};
    let source = ASYNC
        .replace(
            "effect Checkpoint",
            "linear effect Completion { fn wait(id: u64); } effect Checkpoint",
        )
        .replace("eff [IoReap", "eff [Completion, IoReap")
        .replace(
            "let Ticket { id } = self;",
            "let Ticket { id } = self; Completion::wait(id);",
        )
        .replace(
            "example(true) +% example(false)",
            "let n = example(true); Completion::wait(99u64); n",
        );
    let checked = accepted(&source);
    let mut execution = Runtime::new(&checked.world)
        .begin_external("main", vec![])
        .unwrap();
    // First the ordinary continuation after the handler, then the detached
    // reaper. The host can leave either operation pending.
    for id in [99, 7] {
        let Execution::Suspended(token) = execution else {
            panic!("missing completion request")
        };
        assert_eq!(token.request().operation, "wait");
        assert!(matches!(&token.request().arguments[..], [Value::UInt(n, _)] if *n == id));
        execution = token.resume(Value::Tuple(vec![])).unwrap();
    }
    assert!(matches!(execution, Execution::Complete(Value::UInt(0, _))));
}

#[test]
fn outward_fission_reaches_the_catching_handler() {
    let src = r#"
        effect Stop { fn stop() -> u64; }
        linear struct Tx {
            id: u64,
            reap(sink self) { let Tx { id } = self; }
        }
        fn work() -> u64 eff [Stop] {
            let tx = Tx { id: 8 };
            let result = Stop::stop();
            let Tx { id } = tx;
            result
        }
        fn relay() -> u64 eff [Stop] { work() }
        fn main() -> u64 {
            handle Stop in { relay() } with {
                return x => x,
                stop(k) => { k.reap(); 42u64 },
            }
        }
    "#;
    rejects(&src.replace("k.reap();", ""), "E0302");
    assert_eq!(agree("outward_reap", src), 42);
}

#[test]
fn handled_question_mark_reaps_before_returning() {
    let src = SYNC
        .replace(
            "effect Stop { fn stop() -> u64; }",
            "fn attempt() -> Result[u64, u64] { Result::Err(8u64) }",
        )
        .replace("handle Stop", "handle Fail[u64]")
        .replace("Stop::stop()", "attempt()?")
        .replace("stop(k)", "raise(e, k)");
    assert_eq!(agree("question_reap", &src), 42);
    assert_eq!(
        agree("question_ok", &src.replace("Result::Err", "Result::Ok")),
        0
    );
}

#[test]
fn mutable_footprints_and_quarantine_cannot_alias() {
    let overlap = SYNC
        .replace("let result =", "let other = Tx { id: 3 }; let result =")
        .replace("done(sink tx);", "done(sink tx); done(sink other);");
    rejects(&overlap, "E0301");
    let escapes = ASYNC
        .replace("let page = 0u64;", "")
        .replace("handle Checkpoint", "let page = 0u64; handle Checkpoint");
    rejects(&escapes, "E0301");
}

#[test]
fn static_slice_escrow_is_charged_by_extent() {
    let src = ASYNC
        .replace("escrow page: u64", "escrow page: Slice[u8]")
        .replace("escrow page)", "escrow page[0..1])")
        .replace(
            "let page = 0u64;",
            "let mut page = ChunkSeq::new[u8](); page.push(0u8);",
        );
    assert_eq!(accepted(&src).world.fission.grades["example"].escrow_mem, 1);
    assert_eq!(agree("slice_reap", &src), 42);
    rejects(
        &src.replace(
            "claim(sink ticket, escrow page[0..1])",
            "claim(sink ticket, escrow page[1..2])",
        ),
        "E0301",
    );
}

#[test]
fn projection_is_linear_and_pinned() {
    for (body, code) in [
        ("0u64", "E0302"),
        ("{ k.reap(); k.resume(1u64) }", "E0303"),
        ("{ let other = k; 0u64 }", "E0405"),
        ("{ k.reap(1u64); 0u64 }", "E0405"),
        ("k(1u64)", "E0405"),
        ("if true { k.reap(); 0u64 } else { 0u64 }", "E0309"),
    ] {
        rejects(&SYNC.replace("{ k.reap(); 0u64 }", body), code);
    }
}

#[test]
fn frozen_until_matching_claim() {
    let src = ASYNC.replace("let page =", "let mut page =");
    rejects(&src.replace("submit(escrow page)", "submit(0u64)"), "E0314");
    rejects(
        &src.replacen("escrow page: u64", "escrow page: bool", 1),
        "E0301",
    );
    let during_claim = src
        .replace(
            "ticket: Ticket, escrow page:",
            "ticket: Ticket, extra: u64, escrow page:",
        )
        .replace(
            "claim(sink ticket, escrow page)",
            "claim(sink ticket, page +% 1u64, escrow page)",
        );
    rejects(&during_claim, "E0301");
    for bad in [
        "let x = page;",
        "page = 9u64;",
        "let y = submit(escrow page);",
        "let page = 5u64;",
        "let Ticket { id } = ticket;",
    ] {
        rejects(
            &src.replace("let value =", &format!("{bad} let value =")),
            "E0301",
        );
    }
    rejects(
        &src.replace(
            "claim(sink ticket, escrow page)",
            "claim(sink ticket, escrow value)",
        ),
        "E0301",
    );
    accepted(&src.replace(
        "claim(sink ticket, escrow page) +% value",
        "let x = claim(sink ticket, escrow page); page = x; page +% value",
    ));
}

#[test]
fn split_frame_object_relocates_both_entry_points() {
    use cranelift_module::{Linkage, Module, default_libcall_names};
    use cranelift_object::{ObjectBuilder, ObjectModule};
    use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};
    use std::collections::BTreeMap;
    use vesper::native;
    use vesper_fiber_abi::escrow::LANDING_PAD_BYTES;

    let program = ir::lower(&accepted(ASYNC));
    let frame = &program
        .functions
        .values()
        .find(|f| !f.fission.is_empty())
        .unwrap()
        .fission;
    let dest = *frame.pads.keys().next().unwrap();
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let isa = native::object_isa(Some(target)).unwrap();
        let mut m =
            ObjectModule::new(ObjectBuilder::new(isa, "pads", default_libcall_names()).unwrap());
        let sig = m.make_signature();
        let resume = m.declare_function("resume", Linkage::Import, &sig).unwrap();
        let reap = m.declare_function("reap", Linkage::Import, &sig).unwrap();
        assert!(native::define_fission_pads(&mut m, "worker", frame, &BTreeMap::new()).is_err());
        let targets = BTreeMap::from([(dest, (resume, reap))]);
        native::define_fission_pads(&mut m, "worker", frame, &targets).unwrap();
        let bytes = m.finish().emit().unwrap();
        let obj = object::File::parse(&*bytes).unwrap();
        let pair = obj
            .symbols()
            .find(|s| s.name().unwrap_or_default().starts_with("worker.fission."))
            .unwrap();
        assert_eq!(pair.size(), LANDING_PAD_BYTES as u64);
        let section = obj.section_by_index(pair.section_index().unwrap()).unwrap();
        assert!(
            matches!(
                section.kind(),
                object::SectionKind::ReadOnlyData | object::SectionKind::ReadOnlyDataWithRel
            ) || section.name().unwrap().starts_with(".data.rel.ro")
        );
        let relocs = section
            .relocations()
            .map(|(offset, r)| {
                let RelocationTarget::Symbol(id) = r.target() else {
                    panic!()
                };
                (offset, obj.symbol_by_index(id).unwrap().name().unwrap())
            })
            .collect::<Vec<_>>();
        assert_eq!(relocs, [(0, "resume"), (size_of::<u64>() as u64, "reap")]);

        // The executable path must reference its descriptor from code
        // and resolve both IPs to distinct local definitions.
        let checked = accepted(ASYNC);
        let (bytes, _) = native::object_for_target(&checked.world, "main", Some(target)).unwrap();
        let object = object::File::parse(&*bytes).unwrap();
        let pair = object
            .symbols()
            .find(|s| s.name().unwrap_or_default().starts_with("vesper.fission."))
            .unwrap();
        assert_eq!(pair.size(), LANDING_PAD_BYTES as u64);
        let storage = object
            .section_by_index(pair.section_index().unwrap())
            .unwrap();
        let mut targets = std::collections::HashSet::new();
        for (offset, reloc) in storage.relocations() {
            if (pair.address()..pair.address() + pair.size()).contains(&offset) {
                let RelocationTarget::Symbol(id) = reloc.target() else {
                    panic!()
                };
                let target = object.symbol_by_index(id).unwrap();
                assert!(target.is_definition());
                targets.insert(target.address());
            }
        }
        assert_eq!(targets.len(), 2);
        assert!(object.sections().any(|section| {
            section.kind() == object::SectionKind::Text
                && section
                    .relocations()
                    .any(|(_, r)| r.target() == RelocationTarget::Symbol(pair.index()))
        }));
    }
}

#[test]
fn lifo_parallel_sum_and_sequential_peak() {
    let src = ASYNC
        .replace(
            "let value =",
            "let second = 1u64; let z = submit(escrow second); let value =",
        )
        .replace(
            "claim(sink ticket, escrow page) +%",
            "claim(sink z, escrow second); claim(sink ticket, escrow page) +%",
        );
    rejects(&src, "E0406");
    let src = src
        .replace("EscrowMem @<= 8", "EscrowMem @<= 16")
        .replace("IoReap @<= 1,", "IoReap @<= 2,");
    let checked = accepted(&src);
    let peak = checked.world.fission.grades["example"];
    assert_eq!(
        peak,
        Grades {
            escrow_mem: 16,
            io_reap: 2
        }
    );
    assert!(peak.admits(4, 64));
    assert!(!peak.admits(4, 63));
    assert!(!peak.admits(u64::MAX, u64::MAX));
    let program = ir::lower(&checked);
    let graph = program
        .functions
        .values()
        .find(|f| !f.fission.is_empty())
        .unwrap();
    let pad = graph.fission.pads.values().next().unwrap();
    assert_eq!(graph.fission.bytes, 16);
    assert!(graph.fission.admit(4, 63, || ()).is_none());
    let mut pool = graph.fission.admit(4, 64, || ()).unwrap();
    let mut cell = pool.acquire().unwrap();
    assert_eq!(cell.payload().len(), 16);
    pad.storage[0].project(&mut cell).unwrap().fill(1);
    pad.storage[1].project(&mut cell).unwrap().fill(2);
    assert_eq!(cell.payload(), [[1; 8], [2; 8]].as_flattened());
    pool.claim(cell);
    assert_eq!(pad.storage[1].offset, 8);
    assert!(pad.steps[0].ticket.ends_with("_z"));
    assert!(pad.steps[1].ticket.ends_with("_ticket"));
    let mut corrupt = program.clone();
    let frame = &mut corrupt.functions.get_mut(&graph.name).unwrap().fission;
    frame.pads.values_mut().next().unwrap().storage[1].offset = 0;
    assert!(frame.admit(4, 64, || ()).is_none());
    assert!(!vesper::ir_check::validate(&checked.world, &corrupt).is_empty());
    let sequential = ASYNC.replace("let ticket =", "let first = submit(escrow page); Checkpoint::poll(); claim(sink first, escrow page); let ticket =");
    assert_eq!(
        accepted(&sequential).world.fission.grades["example"].escrow_mem,
        8
    );
    rejects(
        &ASYNC.replace("EscrowMem @<= 8", "EscrowMem @<= 7"),
        "E0406",
    );
    rejects(&ASYNC.replace("IoReap @<= 1,", "IoReap @<= 0,"), "E0406");
}

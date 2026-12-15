//! `vesper-chroma.wasm` (§43.1 item 4): the `vesper-highlight` crate built
//! for `wasm32-unknown-unknown` as a `cdylib` with a size profile, run under
//! Wasmi with no imports, compared record-for-record with the native
//! build, and measured (stripped size, re-highlight time for a 4 KiB edit).
//!
//! The module comes from `VESPER_CHROMA_WASM` if set; otherwise the test
//! builds it with the Cargo that runs it, when the `wasm32-unknown-unknown`
//! standard library is installed. Without either (Bazel, or a toolchain
//! without the target) it reports a skip. CI requires an actual comparison.
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};
use vesper_highlight::{highlight_tier0_tokens, wire};
use wasmi::{Engine, Instance, Memory, Module, Store, TypedFunc};

/// The design's size target for the module.
const TARGET_BYTES: usize = 26 * 1024;
/// Regression ceiling for the measured module; the size target is not met.
const CEILING_BYTES: usize = 96 * 1024;

const WAL_TXN: &str = include_str!("../../../../tests/fixtures/highlight/wal_txn.ves");
const ABORT_ACROSS_INOUT: &str =
    include_str!("../../../../tests/fixtures/highlight/abort_across_inout.ves");
const EDIT_BUFFER_BYTES: usize = 4 * 1024;
const EDIT_COUNT: usize = 64;
const EDIT_STRIDE: usize = 61;
const TIMING_ROUNDS: u32 = 8;
const ERR_UTF8: u32 = 2;

fn build_module() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("VESPER_CHROMA_WASM") {
        return Some(PathBuf::from(path));
    }
    let Ok(cargo) = std::env::var("CARGO") else {
        eprintln!("CARGO unset (not run by Cargo); vesper-chroma.wasm build skipped");
        return None;
    };
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let libdir = Command::new(&rustc)
        .args([
            "--print",
            "target-libdir",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    if !libdir.as_deref().is_some_and(Path::is_dir) {
        eprintln!(
            "wasm32-unknown-unknown standard library not installed; vesper-chroma.wasm skipped"
        );
        return None;
    }
    let target_dir = option_env!("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("vesper-chroma-wasm");
    let status = Command::new(cargo)
        // Read at run time: `env!` would embed the sandbox path in the Bazel-built binary.
        .current_dir(std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR"))
        .args([
            "rustc",
            "--locked",
            "--quiet",
            "-p",
            "vesper-highlight",
            "--lib",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--crate-type",
            "cdylib",
        ])
        .env("CARGO_TARGET_DIR", &target_dir)
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z")
        .env("CARGO_PROFILE_RELEASE_LTO", "true")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        .env("CARGO_PROFILE_RELEASE_PANIC", "abort")
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        .env("CARGO_PROFILE_RELEASE_DEBUG", "0")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("run cargo");
    assert!(status.success(), "building vesper-chroma.wasm failed");
    Some(target_dir.join("wasm32-unknown-unknown/release/vesper_highlight.wasm"))
}

struct Chroma {
    store: Store<()>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    highlight: TypedFunc<(u32, u32), u32>,
    output: TypedFunc<(), u32>,
    error: TypedFunc<(), u32>,
}

impl Chroma {
    fn new(bytes: &[u8]) -> Self {
        let engine = Engine::default();
        let module = Module::new(&engine, bytes).expect("valid module");
        let imports: Vec<_> = module
            .imports()
            .map(|i| format!("{}::{}", i.module(), i.name()))
            .collect();
        assert!(imports.is_empty(), "no WASI or host imports: {imports:?}");
        let mut store = Store::new(&engine, ());
        let instance = Instance::new(&mut store, &module, &[]).expect("instantiate");
        let memory = instance
            .get_memory(&store, "memory")
            .expect("memory export");
        let alloc = instance.get_typed_func(&store, "chroma_alloc").unwrap();
        let highlight = instance.get_typed_func(&store, "highlight").unwrap();
        let output = instance
            .get_typed_func(&store, "chroma_output_ptr")
            .unwrap();
        let error = instance.get_typed_func(&store, "chroma_error").unwrap();
        Self {
            store,
            memory,
            alloc,
            highlight,
            output,
            error,
        }
    }

    /// Records for `src`, or the error code.
    fn run(&mut self, src: &[u8]) -> Result<Vec<u8>, u32> {
        let len = src.len() as u32;
        let ptr = self.alloc.call(&mut self.store, len).unwrap();
        self.memory
            .write(&mut self.store, ptr as usize, src)
            .unwrap();
        let n = self.highlight.call(&mut self.store, (ptr, len)).unwrap();
        if n == u32::MAX {
            return Err(self.error.call(&mut self.store, ()).unwrap());
        }
        let out = self.output.call(&mut self.store, ()).unwrap() as usize;
        let mut records = vec![0u8; n as usize * wire::RECORD_BYTES];
        self.memory.read(&self.store, out, &mut records).unwrap();
        Ok(records)
    }
}

fn four_kib_source() -> String {
    let mut src = String::new();
    while src.len() < EDIT_BUFFER_BYTES {
        src.push_str(WAL_TXN);
    }
    let mut cut = EDIT_BUFFER_BYTES;
    while !src.is_char_boundary(cut) {
        cut -= 1;
    }
    src.truncate(cut);
    src
}

#[test]
fn wasm_module_matches_native_and_is_measured() {
    let Some(path) = build_module() else {
        return;
    };
    let bytes = std::fs::read(&path).expect("read vesper-chroma.wasm");
    println!(
        "vesper-chroma.wasm: {} bytes ({:.1} KiB) stripped, opt-level z, LTO, panic=abort; target {} KiB",
        bytes.len(),
        bytes.len() as f64 / 1024.0,
        TARGET_BYTES / 1024
    );
    assert!(bytes.len() <= CEILING_BYTES, "{} bytes", bytes.len());
    let mut chroma = Chroma::new(&bytes);

    let base = four_kib_source();
    let samples = [
        WAL_TXN,
        ABORT_ACROSS_INOUT,
        "",
        "fn main( -> u64 { let x = \"é🦀",
        &base,
    ];
    for src in samples {
        let native = wire::encode(&highlight_tier0_tokens(src).unwrap()).unwrap();
        assert_eq!(chroma.run(src.as_bytes()).unwrap(), native);
    }
    assert_eq!(
        chroma.run(&[0xff, 0xfe]),
        Err(ERR_UTF8),
        "invalid UTF-8 is error 2"
    );

    // Re-highlight after a one-byte edit of a 4 KiB buffer (the playground's
    // keystroke path: copy the buffer in, highlight, read the records).
    let mut edits = vec![];
    for i in 0..EDIT_COUNT {
        let mut s = base.clone();
        let mut at = (i * EDIT_STRIDE) % s.len();
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        s.insert(at, 'x');
        edits.push(s);
    }
    for e in &edits {
        let native = wire::encode(&highlight_tier0_tokens(e).unwrap()).unwrap();
        assert_eq!(chroma.run(e.as_bytes()).unwrap(), native);
    }
    let start = Instant::now();
    for _ in 0..TIMING_ROUNDS {
        for e in &edits {
            std::hint::black_box(chroma.run(e.as_bytes()).unwrap());
        }
    }
    let per = start.elapsed() / (TIMING_ROUNDS * edits.len() as u32);
    println!(
        "re-highlight of a {} byte buffer after a 1-byte edit under Wasmi: {per:?}",
        base.len()
    );
    println!(
        "Chroma Wasmi matched native output for {} samples and {} edits",
        samples.len(),
        edits.len()
    );
}

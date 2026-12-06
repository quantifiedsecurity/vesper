//! Self-hosting SH4 lane 14 (#1288): the Windows object half of
//! `packages/vesper-codegen-freestanding` (src/windows.ves) against
//! src/native_windows.rs.
//!
//! `inspect` runs on both sides over the Windows x64 COFF objects of the
//! native host examples (the machine encoder's objects and Cranelift's,
//! taken with an observer), on every truncation and on damaged copies, and
//! must give the same summary or the same message. The linker command line
//! of `Linker::explicit(program).command(objects, output)` (the flavor's
//! prefix, then `link_args`) must be the same for every program name.
//!
//! The package is compiled once as optimized native code. Its entries take
//! one buffer and return one result buffer (see
//! packages/vesper-codegen-freestanding/src/windows.ves).
#[path = "common/freestanding_words.rs"]
mod freestanding_words;

use freestanding_words::{Request, Words};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use vesper::native::windows::{self, CoffSummary, Linker, LinkerFlavor, MSVC_TARGET};
use vesper::{check, native, optimize, packages, parser};

const PACKAGE: &str = "packages/vesper-codegen-freestanding";

/// The examples `native_windows`' own tests build for Windows.
const EXAMPLES: [(&str, &str); 8] = [
    ("fibonacci", include_str!("../examples/fibonacci.ves")),
    ("transaction", include_str!("../examples/transaction.ves")),
    ("projections", include_str!("../examples/projections.ves")),
    ("counter", include_str!("../examples/counter.ves")),
    ("fail", include_str!("../examples/fail.ves")),
    ("closures", include_str!("../examples/closures.ves")),
    ("resumptions", include_str!("../examples/resumptions.ves")),
    ("checked_math", include_str!("../examples/checked_math.ves")),
];

/// `IMAGE_FILE_HEADER` and `IMAGE_SECTION_HEADER` layout, for the edits.
const FILE_HEADER_BYTES: usize = 20;
const FILE_SECTION_COUNT: usize = 2;
const FILE_SYMBOL_TABLE: usize = 8;
const FILE_SYMBOL_COUNT: usize = 12;
const FILE_OPTIONAL_SIZE: usize = 16;
const SECTION_HEADER_BYTES: usize = 40;
const SECTION_SIZE: usize = 16;
const SECTION_DATA: usize = 20;
const SECTION_RELOCATIONS: usize = 24;
const SYMBOL_BYTES: usize = 18;
const RELOCATION_TYPE: usize = 8;
const SHORT_NAME_BYTES: usize = 8;

/// Seeded byte mutations per object, as in `native_windows`'
/// `malformed_objects_are_errors_not_panics`.
const MUTATION_ROUNDS: usize = 2000;
const MUTATED_BYTES: usize = 4;
const MUTATION_SEED: u64 = 0x9e37_79b9_7f4a_7c15;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The compiled package. `WordFunction` holds the JIT module.
struct Port {
    inspect: native::WordFunction,
    link_command: native::WordFunction,
}

fn port() -> &'static Port {
    static PORT: OnceLock<Port> = OnceLock::new();
    PORT.get_or_init(|| {
        let assembled = packages::load(&root().join(PACKAGE)).unwrap();
        assert!(
            assembled.ok(),
            "{:?} {:?}",
            assembled.diagnostics,
            assembled.manifest_errors
        );
        let checked = check::check(&assembled.module);
        let shown: Vec<_> = checked
            .diagnostics
            .iter()
            .map(|d| assembled.sources.localize(d))
            .collect();
        assert!(checked.diagnostics.is_empty(), "{shown:?}");
        let compile = |entry| {
            native::WordFunction::compile(&checked.world, entry, true)
                .unwrap_or_else(|e| panic!("{entry}: {e}"))
        };
        Port {
            inspect: compile("freestanding_coff_inspect"),
            link_command: compile("freestanding_windows_link_command"),
        }
    })
}

/// The JIT's sequence runtime, for `HostCall` to free returned sequences.
const JIT_RUNTIME: vesper_port_abi::SeqRuntime = {
    extern "C" fn new(cap: i64, stride: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_new(cap as u64, stride as u64) as i64
    }
    extern "C" fn free(handle: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_free(handle as u64) as i64
    }
    vesper_port_abi::SeqRuntime { new, free }
};

/// Calls an entry taking one `in Slice[u8]` and returning a `ChunkSeq[u8]`.
fn call(f: &native::WordFunction, request: &[u8]) -> Vec<u8> {
    let call = vesper_port_abi::HostCall::new().bytes(request);
    // SAFETY: the entry takes one `in Slice[u8]` (passed as the address of
    // its view) and returns a live sequence of the JIT runtime holding
    // bytes, which `HostCall` copies and frees.
    unsafe { call.seq(JIT_RUNTIME, |w| f.call(w).unwrap()) }
}

/// Names and messages are bytes; `inspect` decodes them lossily.
fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn vesper_inspect(bytes: &[u8]) -> Result<CoffSummary, String> {
    let out = call(&port().inspect, bytes);
    let mut w = Words::new(&out);
    if w.word() != 0 {
        let message = lossy(w.bytes());
        w.done();
        return Err(message);
    }
    let machine = w.word() as u16;
    let sections = (0..w.word()).map(|_| lossy(w.bytes())).collect();
    let runtime_functions = w.word() as usize;
    let pdata_relocations = w.word() as usize;
    let unwind_infos = w.word() as usize;
    let external_functions = (0..w.word()).map(|_| lossy(w.bytes())).collect();
    w.done();
    Ok(CoffSummary {
        machine,
        sections,
        runtime_functions,
        pdata_relocations,
        unwind_infos,
        external_functions,
    })
}

fn assert_same_inspect(bytes: &[u8], what: &str) {
    let rust = windows::inspect(bytes);
    let ours = vesper_inspect(bytes);
    assert_eq!(ours, rust, "{what}");
}

fn world(source: &str) -> check::World {
    let mut p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    optimize::optimize(&mut p.module, &c.expression_types);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c.world
}

/// The Windows objects of every example: the machine encoder's (no
/// observer) and Cranelift's (an observer turns the encoder off).
fn objects() -> &'static [(String, Vec<u8>)] {
    static OBJECTS: OnceLock<Vec<(String, Vec<u8>)>> = OnceLock::new();
    OBJECTS.get_or_init(|| {
        let mut out = Vec::new();
        for (name, source) in EXAMPLES {
            let world = world(source);
            let (encoded, _) = native::object_for_target(&world, "main", Some(MSVC_TARGET))
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            out.push((format!("{name} (encoder)"), encoded));
            let mut observe = |_: native::EmittedFunction| {};
            let (cranelift, _) = native::object_with_observer(
                &world,
                "main",
                Some(MSVC_TARGET),
                true,
                Some(&mut observe),
            )
            .unwrap_or_else(|e| panic!("{name}: {e}"));
            out.push((format!("{name} (cranelift)"), cranelift));
        }
        out
    })
}

fn u16_at(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// The header offset of the section named `name` (short names only).
fn section_header(b: &[u8], name: &str) -> Option<usize> {
    let first = FILE_HEADER_BYTES + u16_at(b, FILE_OPTIONAL_SIZE);
    (0..u16_at(b, FILE_SECTION_COUNT))
        .map(|i| first + i * SECTION_HEADER_BYTES)
        .find(|&h| {
            let raw = &b[h..h + SHORT_NAME_BYTES];
            let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            &raw[..end] == name.as_bytes()
        })
}

/// One edit of a good object.
type Edit = Box<dyn Fn(&mut Vec<u8>)>;

fn edit(f: impl Fn(&mut Vec<u8>) + 'static) -> Edit {
    Box::new(f)
}

/// Where the string table starts.
fn strings_at(b: &[u8]) -> usize {
    u32_at(b, FILE_SYMBOL_TABLE) + u32_at(b, FILE_SYMBOL_COUNT) * SYMBOL_BYTES
}

#[test]
fn objects_give_the_same_summary() {
    for (name, bytes) in objects() {
        let rust = windows::inspect(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(rust.runtime_functions >= 1, "{name}");
        assert_eq!(vesper_inspect(bytes), Ok(rust), "{name}");
    }
}

#[test]
fn truncated_objects_give_the_same_error() {
    for (name, bytes) in objects() {
        for len in 0..bytes.len() {
            assert_same_inspect(&bytes[..len], &format!("{name} cut to {len}"));
        }
    }
}

#[test]
fn mutated_objects_give_the_same_result() {
    let mut rng = MUTATION_SEED;
    for (name, good) in objects() {
        for round in 0..MUTATION_ROUNDS {
            let mut mutated = good.clone();
            for _ in 0..MUTATED_BYTES {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                // Half the edits land in the headers, where most checks are.
                let span = if round % 2 == 0 {
                    strings_at(good).min(mutated.len())
                } else {
                    mutated.len()
                };
                let at = (rng as usize) % span.max(1);
                mutated[at] = (rng >> 32) as u8;
            }
            assert_same_inspect(&mutated, &format!("{name} mutation {round}"));
        }
    }
}

/// Each check of `inspect`, reached by one edit of a good object.
#[test]
fn each_check_gives_the_same_error() {
    let (name, good) = &objects()[0];
    let pdata = section_header(good, ".pdata").expect(".pdata");
    let xdata = section_header(good, ".xdata").expect(".xdata");
    let text = section_header(good, ".text").expect(".text");
    let pdata_relocs = u32_at(good, pdata + SECTION_RELOCATIONS);
    let xdata_data = u32_at(good, xdata + SECTION_DATA);
    let strings = strings_at(good);
    let long_name = |digits: &'static [u8]| -> Edit {
        edit(move |b: &mut Vec<u8>| {
            let raw = &mut b[text..text + SHORT_NAME_BYTES];
            raw.fill(0);
            raw[0] = b'/';
            raw[1..1 + digits.len()].copy_from_slice(digits);
        })
    };
    let edits: Vec<(&str, Edit)> = vec![
        ("i386 machine", edit(|b| put16(b, 0, 0x14c))),
        (
            "pdata size",
            edit(move |b| {
                let size = u32_at(b, pdata + SECTION_SIZE) as u32;
                put32(b, pdata + SECTION_SIZE, size - 1);
            }),
        ),
        (
            "pdata relocation type",
            edit(move |b| put16(b, pdata_relocs + RELOCATION_TYPE, 1)),
        ),
        (
            "misaligned pdata relocation",
            edit(move |b| {
                let offset = u32_at(b, pdata_relocs) as u32;
                put32(b, pdata_relocs, offset + 1);
            }),
        ),
        (
            "pdata relocation past the end",
            edit(move |b| put32(b, pdata_relocs, 0x1000)),
        ),
        ("xdata version", edit(move |b| b[xdata_data] = 2)),
        ("xdata flags", edit(move |b| b[xdata_data] = 0x09)),
        ("xdata overrun", edit(move |b| b[xdata_data + 2] = u8::MAX)),
        (
            "xdata truncated record",
            edit(move |b| {
                let size = u32_at(b, xdata + SECTION_SIZE) as u32;
                put32(b, xdata + SECTION_SIZE, size + 2);
            }),
        ),
        (
            "section data past the end",
            edit(move |b| put32(b, text + SECTION_DATA, u32::MAX)),
        ),
        (
            "relocation count past the end",
            edit(move |b| put32(b, pdata + SECTION_RELOCATIONS, u32::MAX - 20)),
        ),
        (
            "section count past the end",
            edit(|b| put16(b, FILE_SECTION_COUNT, u16::MAX)),
        ),
        (
            "symbol count past the end",
            edit(|b| put32(b, FILE_SYMBOL_COUNT, u32::MAX)),
        ),
        (
            "symbol long name past the end",
            edit(move |b| {
                let symtab = u32_at(b, FILE_SYMBOL_TABLE);
                let count = u32_at(b, FILE_SYMBOL_COUNT);
                for i in 0..count {
                    let at = symtab + i * SYMBOL_BYTES;
                    put32(b, at, 0);
                    put32(b, at + 4, u32::MAX);
                }
            }),
        ),
        ("long section name", long_name(b"4")),
        ("long section name with a plus", long_name(b"+4")),
        ("long section name, only a plus", long_name(b"+")),
        ("long section name, a minus", long_name(b"-4")),
        ("empty long section name", long_name(b"")),
        ("long section name, letters", long_name(b"4a")),
        ("long section name, inner NUL", long_name(b"4\x005")),
        ("long section name past the end", long_name(b"9999999")),
        ("long section name, bad UTF-8", long_name(b"\xff")),
        ("long section name, cut UTF-8", long_name(b"12345\xe2\x82")),
        ("long section name, surrogate", long_name(b"1\xed\xa0\x80")),
        ("long section name, overlong", long_name(b"\xe0\x80\x80")),
        (
            "long section name, past U+10FFFF",
            long_name(b"\xf4\x90\x80\x80"),
        ),
        ("long section name, valid UTF-8", long_name(b"\xc3\xa9")),
        (
            "long section name at the end of the file",
            edit(move |b| {
                let digits = (b.len() - strings).to_string();
                let raw = &mut b[text..text + SHORT_NAME_BYTES];
                raw.fill(0);
                raw[0] = b'/';
                raw[1..1 + digits.len()].copy_from_slice(digits.as_bytes());
            }),
        ),
        (
            "unterminated string table",
            edit(|b| {
                let last = b.len() - 1;
                b[last] = b'x';
            }),
        ),
        (
            "non-UTF-8 short section name",
            edit(move |b| b[text + 1] = 0xff),
        ),
    ];
    for (what, apply) in edits {
        let mut bytes = good.clone();
        apply(&mut bytes);
        let rust = windows::inspect(&bytes);
        assert_eq!(vesper_inspect(&bytes), rust, "{name}: {what}");
    }
}

fn vesper_link_command(program: &Path, objects: &[PathBuf], output: &Path) -> (u64, Vec<Vec<u8>>) {
    let file_name = program
        .file_name()
        .map_or(&b""[..], |n| n.as_encoded_bytes());
    let mut req = Request::default()
        .bytes(file_name)
        .bytes(output.as_os_str().as_encoded_bytes())
        .word(objects.len() as u64);
    for object in objects {
        req = req.bytes(object.as_os_str().as_encoded_bytes());
    }
    let out = call(&port().link_command, &req.0);
    let mut w = Words::new(&out);
    assert_eq!(w.word(), 0, "status");
    let flavor = w.word();
    let args = (0..w.word()).map(|_| w.bytes().to_vec()).collect();
    w.done();
    (flavor, args)
}

fn flavor_code(flavor: LinkerFlavor) -> u64 {
    match flavor {
        LinkerFlavor::Msvc => 0,
        LinkerFlavor::LldLink => 1,
        LinkerFlavor::RustLld => 2,
    }
}

#[test]
fn link_commands_are_identical() {
    let programs = [
        "link.exe",
        "lld-link",
        "lld-link.exe",
        "LLD-Link.EXE",
        "C:/llvm/bin/lld-link.exe",
        "/usr/bin/rust-lld",
        "rust-lld",
        "Rust-LLD.exe",
        "rust-lld.",
        "rust-lld.exe.bak",
        ".rust-lld",
        ".lld-link.exe",
        "lld-link-17",
        "dir/..",
        "..",
        "/",
        "",
    ];
    let object_lists: [&[&str]; 3] = [
        &[],
        &["a.vesper.o"],
        &["x.o", "runtime.obj", "dir with space/y.o"],
    ];
    for program in programs {
        for objects in object_lists {
            for output in ["a.exe", "out/x", ""] {
                let program = Path::new(program);
                let objects: Vec<PathBuf> = objects.iter().map(PathBuf::from).collect();
                let output = Path::new(output);
                let linker = Linker::explicit(program);
                let command = linker.command(&objects, output);
                let rust: Vec<Vec<u8>> = command
                    .get_args()
                    .map(|a| a.as_encoded_bytes().to_vec())
                    .collect();
                let (flavor, args) = vesper_link_command(program, &objects, output);
                let shown = format!("{program:?} {objects:?} {output:?}");
                assert_eq!(flavor, flavor_code(linker.flavor), "{shown}");
                assert_eq!(args, rust, "{shown}");
            }
        }
    }
}

#[test]
fn a_bad_link_request_is_an_error() {
    let out = call(&port().link_command, &Request::default().word(5).0);
    assert_ne!(Words::new(&out).word(), 0);
}

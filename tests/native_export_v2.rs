//! Export ABI v2 (`vesper.native.export-abi/2`, #898): sequences, slices,
//! handles, boxes, generic instances and `.vsys` imports. The pilot's
//! `kit` library (crates/vesper-port-pilot) runs every form end to end;
//! these tests pin the interface, the v1 compatibility and every refusal.
use vesper::native::export::{
    self, AbiType, BindingOptions, ExportError, LibraryOptions, compile_source,
    compile_source_with, directives::parse_instance, rust_binding,
};

const PILOT: &str = include_str!("../crates/vesper-port-pilot/vesper/pilot.ves");
const KIT: &str = include_str!("../crates/vesper-port-pilot/vesper/kit.ves");
const LIVE_COUNTERS: [&str; 2] = ["vesper_seq_live", "vesper_box_live"];

fn options(library: &'static str, target: Option<&'static str>) -> LibraryOptions<'static> {
    LibraryOptions {
        library,
        target,
        optimize: true,
    }
}

fn refusal(source: &str) -> String {
    match compile_source("t.ves", source, &options("t", None)) {
        Ok(_) => panic!("exported:\n{source}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn v1_libraries_keep_the_v1_interface_and_binding() {
    let pilot = compile_source("pilot.ves", PILOT, &options("pilot", None)).unwrap();
    assert_eq!(pilot.interface.abi, export::EXPORT_ABI);
    assert!(!pilot.interface.is_v2());
    let json = export::interface_json(&pilot.interface).unwrap();
    for v2_key in ["runtime", "\"pass\"", "handle", "foreign", "instance_of"] {
        assert!(!json.contains(v2_key), "v1 interface has {v2_key}:\n{json}");
    }
    // The committed v1 binding is still exactly what the compiler writes.
    let binding = rust_binding(
        &pilot.interface,
        &BindingOptions {
            types_path: Some("crate".into()),
        },
    );
    let committed = include_str!("../crates/vesper-port-pilot/port/binding.rs");
    assert_eq!(binding, committed.replace("\r\n", "\n"));
    // A v1 object carries no v2 runtime entry points.
    assert!(!pilot.object.windows(15).any(|w| w == b"vesper_pilot_se"));
}

#[test]
fn kit_interface_lists_every_form() {
    use object::{Object, ObjectSymbol};

    let kit = compile_source("kit.ves", KIT, &options("kit", None)).unwrap();
    let i = &kit.interface;
    assert_eq!(i.abi, export::EXPORT_ABI_V2);
    let runtime = i.runtime.as_ref().unwrap();
    assert_eq!(runtime.seq_new, "vesper_kit_seq_new");
    assert_eq!(runtime.seq_free, "vesper_kit_seq_free");
    assert_eq!(runtime.live_allocations, "vesper_kit_live_allocations");
    let object = object::File::parse(kit.object.as_slice()).unwrap();
    for counter in LIVE_COUNTERS {
        let mach_name = format!("_{counter}");
        assert!(object.symbols().any(|symbol| {
            symbol
                .name()
                .is_ok_and(|name| name == counter || name == mach_name)
        }));
    }
    let f = |name: &str| i.functions.iter().find(|f| f.name == name).unwrap();
    assert!(matches!(&f("squares").result, AbiType::Seq { .. }));
    assert!(matches!(&f("sum").params[0].ty, AbiType::Slice { .. }));
    assert_eq!(f("scale").params[0].pass(), "inout");
    assert_eq!(f("ticket_close").params[0].pass(), "sink");
    // Handles: drop symbols, except for the linear Ticket.
    assert!(i.types["Counter"].handle && i.types["Counter"].owns_sequence);
    assert_eq!(
        i.types["Counter"].drop_symbol.as_deref(),
        Some("vesper_kit_Counter_drop")
    );
    assert!(i.types["Ticket"].linear && i.types["Ticket"].drop_symbol.is_none());
    assert!(i.types["Tree"].handle);
    // Instances keep stable symbols and name their generic.
    let largest = f("largest_u64");
    assert_eq!(largest.symbol, "vesper_kit_largest_u64");
    assert_eq!(largest.instance_of.as_deref(), Some("largest[u64]"));
    assert!(i.functions.iter().all(|f| f.name != "largest"));
    // The .vsys import.
    assert_eq!(f("stamp").foreign, ["Clock"]);
    assert_eq!(i.foreign[0].name, "Clock");
    assert_eq!(i.foreign[0].symbols, ["pilot_clock_ticks"]);
    assert_eq!(i.foreign[0].rust_path.as_deref(), Some("crate::kit::shim"));
    // The interface round-trips.
    let json = export::interface_json(i).unwrap();
    let back: export::LibraryInterface = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, i);
}

#[test]
fn standalone_runtime_has_no_allocation_counters() {
    use object::{Object, ObjectSymbol};
    use vesper::{check, native, parser};

    let parsed = parser::parse(
        "fn main() -> u64 {
            let mut items = ChunkSeq::new[u64]();
            items.push(42);
            let boxed = Box::new(items.len());
            let Box(length) = boxed;
            length
        }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let (bytes, _) = native::object_with_options(
        &checked.world,
        "main",
        Some("x86_64-unknown-linux-gnu"),
        false,
    )
    .unwrap();
    let object = object::File::parse(bytes.as_slice()).unwrap();
    for runtime in ["vesper_seq_new", "vesper_box_alloc", "vesper_box_free"] {
        assert!(
            object
                .symbols()
                .any(|s| s.name().is_ok_and(|name| name == runtime)),
            "{runtime}"
        );
    }
    for counter in LIVE_COUNTERS {
        assert!(
            !object
                .symbols()
                .any(|s| s.name().is_ok_and(|name| name == counter)),
            "{counter}"
        );
    }
}

#[test]
fn kit_objects_build_for_every_hosted_target() {
    // x86_64-apple-darwin has no .vsys target (vesper-ffi), so the kit,
    // which imports one, is refused there by name.
    let refused = compile_source("kit.ves", KIT, &options("kit", Some("x86_64-apple-darwin")));
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains(".vsys libraries have no target for x86_64-apple-darwin")
    );
    for (target, symbol, unwind) in [
        ("x86_64-unknown-linux-gnu", "vesper_kit_Tree_drop", false),
        ("aarch64-unknown-linux-gnu", "vesper_kit_Tree_drop", false),
        ("aarch64-apple-darwin", "_vesper_kit_Tree_drop", false),
        ("x86_64-pc-windows-msvc", "vesper_kit_Tree_drop", true),
    ] {
        let isa = vesper::native::object_isa(Some(target)).unwrap();
        assert_eq!(isa.flags().unwind_info(), unwind, "{target}");
        let a = compile_source("kit.ves", KIT, &options("kit", Some(target)))
            .unwrap_or_else(|e| panic!("{target}: {e}"));
        let b = compile_source("kit.ves", KIT, &options("kit", Some(target))).unwrap();
        assert_eq!(a.object, b.object, "{target}: objects are deterministic");
        assert!(
            a.object
                .windows(symbol.len())
                .any(|w| w == symbol.as_bytes()),
            "{target}: {symbol} missing"
        );
    }
}

#[test]
fn instances_from_flags_get_stable_names() {
    let source = "pub fn first[T: mod copy](in xs: Slice[T], none: T) -> T {\n    match xs.try_get(0) {\n        Option::Some(v) => v,\n        Option::None => none,\n    }\n}\n";
    let instances = [
        parse_instance("first[u64]").unwrap(),
        parse_instance("first_byte = first[u8]").unwrap(),
    ];
    let lib = compile_source_with("t.ves", source, &options("t", None), &instances).unwrap();
    let names: Vec<_> = lib.interface.functions.iter().map(|f| &f.symbol).collect();
    assert_eq!(names, ["vesper_t_first__u64", "vesper_t_first_byte"]);
    // Recompiling gives the same names and the same object.
    let again = compile_source_with("t.ves", source, &options("t", None), &instances).unwrap();
    assert_eq!(lib.object, again.object);
}

/// Every form v2 still refuses, with the function it refuses.
#[test]
fn still_refused_forms_name_the_function() {
    let cases = [
        (
            "pub fn id[T](sink x: T) -> T { x }",
            "cannot export generic function 'id'",
        ),
        (
            "struct S { xs: ChunkSeq[u64] }\npub fn f(sink s: S) -> u64 { 0 }",
            "cannot export 'f': type S is a handle that owns a sequence, taken by value",
        ),
        (
            "pub fn f(in b: Box[i64]) -> i64 { 0 }",
            "cannot export 'f': type Box[i64] owns memory",
        ),
        (
            "pub fn f() -> u64 eff [Fail[String]] { 0 }",
            "cannot export 'f': type String is not a copy type",
        ),
        (
            "struct N { s: String }\npub fn f(sink n: N) -> u64 { 0 }",
            "cannot export 'f': type N is a handle that owns a sequence, taken by value",
        ),
        (
            "pub fn f(in xs: Slice[String]) -> u64 { 0 }",
            "cannot export 'f': type Slice[String] has non-copy elements",
        ),
        (
            "pub fn f() -> ChunkSeq[String] { ChunkSeq::new[String]() }",
            "cannot export 'f': type ChunkSeq[String] has non-copy elements (handles, boxes or strings); such a sequence crosses only inside a handle type",
        ),
        (
            "effect Tick { fn tick() -> i64; }\npub fn f() -> i64 eff [Tick] { Tick::tick() }",
            "cannot export 'f': effect Tick is not exportable",
        ),
        (
            "copy struct Pair[T] { a: T, b: T }\npub fn p(x: Pair[i64]) -> i64 { x.a }",
            "cannot export 'p'",
        ),
        (
            "// @export instance missing[u64]\npub fn one() -> i64 { 1 }",
            "cannot export instance 'missing[u64]'",
        ),
        (
            "// @export instance id[u64, u8]\npub fn id[T](sink x: T) -> T { x }",
            "cannot export instance 'id[u64, u8]'",
        ),
        (
            "// @export everything\npub fn one() -> i64 { 1 }",
            "@export",
        ),
    ];
    for (source, expected) in cases {
        let message = refusal(source);
        assert!(
            message.contains(expected),
            "{source}\nexpected '{expected}', got: {message}"
        );
    }
}

#[test]
fn instance_spellings_are_checked() {
    for bad in [
        "first",
        "first[]",
        "= first[u64]",
        "first[u64",
        "Bad = first[u64]",
    ] {
        assert!(
            matches!(
                parse_instance(bad),
                Err(ExportError::Instance { .. } | ExportError::Directive(_))
            ),
            "{bad} parsed"
        );
    }
}

/// Instance wrappers keep `sink`, so a handle instance consumes its argument.
#[test]
fn sink_instances_of_handle_types_export() {
    let source = "// @export instance id_token = id[Token]\naffine struct Token {\n    id: u64\n}\n\npub fn id[T](sink x: T) -> T {\n    x\n}\n\npub fn token(id: u64) -> Token {\n    Token {\n        id: id\n    }\n}\n";
    let lib = compile_source("t.ves", source, &options("t", None)).unwrap();
    let f = lib
        .interface
        .functions
        .iter()
        .find(|f| f.name == "id_token")
        .unwrap();
    assert_eq!(f.params[0].pass(), "sink");
}

/// Generated locals of the v2 binding never shadow a parameter.
#[test]
fn binding_locals_avoid_parameter_names() {
    let source = "pub fn f(in xs: Slice[u64], view_xs: u64, result: u64, raw: u64) -> (u64, u64) {\n    (view_xs, wrapping_add(result, raw))\n}\n";
    let lib = compile_source("t.ves", source, &options("t", None)).unwrap();
    let text = rust_binding(&lib.interface, &BindingOptions::default());
    assert!(text.contains("|view_xs_| unsafe { vesper_t_f(result_.as_mut_ptr(), view_xs_, view_xs as i64, result as i64, raw as i64) }"), "{text}");
    assert!(text.contains("let raw_ = "), "{text}");
}

const ATOMIC_HANDLE: &str = "pub struct Latch {\n    hits: Atomic[u64],\n    open: Atomic[bool]\n}\n\npub fn latch_new() -> Latch {\n    let hits: Atomic[u64] = Atomic::new(0);\n    let open: Atomic[bool] = Atomic::new(false);\n    Latch { hits: hits, open: open }\n}\n\npub fn latch_hit(in l: Latch) -> u64 {\n    l.hits.fetch_add(1, MemoryOrder::SeqCst)\n}\n";

/// A handle may hold monomorphic `Atomic[T]` cells (#4536): its view hands
/// Rust each cell as the matching `core::sync::atomic` type, and a consuming
/// call is refused because native code does not free the cells.
#[test]
fn atomic_cells_export_inside_handles() {
    let lib = compile_source("t.ves", ATOMIC_HANDLE, &options("t", None)).unwrap();
    let latch = &lib.interface.types["Latch"];
    assert!(latch.handle && latch.owns_sequence && latch.words == 2);
    let cell = |i: usize| &latch.variants[0].fields[i].ty;
    for (i, kind) in [(0, "u64"), (1, "bool")] {
        assert!(matches!(cell(i), AbiType::Named { name, args }
            if name == "Atomic" && args == &[AbiType::Scalar { name: kind.into() }]));
    }
    let binding = rust_binding(&lib.interface, &BindingOptions { types_path: None });
    assert!(
        binding.contains("&'a core::sync::atomic::AtomicU64"),
        "{binding}"
    );
    assert!(
        binding.contains("&'a core::sync::atomic::AtomicBool"),
        "{binding}"
    );
    assert!(
        binding.contains("vesper_port_abi::atomic_cell::<core::sync::atomic::AtomicU64>(w[0])")
    );
    // The interface round-trips.
    let json = export::interface_json(&lib.interface).unwrap();
    let back: export::LibraryInterface = serde_json::from_str(&json).unwrap();
    assert_eq!(back, lib.interface);
}

/// A bare `Atomic[T]` has no home outside a handle, and a handle that holds
/// one is not taken by value.
#[test]
fn atomic_cells_cross_only_inside_handles() {
    for (extra, expected) in [
        (
            "pub fn bare(in a: Atomic[u64]) -> u64 {\n    a.load(MemoryOrder::SeqCst)\n}\n",
            "owns memory; only sequences, slices, strings and handle types cross as parameters",
        ),
        (
            "pub fn make() -> Atomic[u64] {\n    Atomic::new(0)\n}\n",
            "owns memory in a form no result can carry",
        ),
        (
            "pub fn eat(sink l: Latch) -> u64 {\n    0\n}\n",
            "is a handle that owns a sequence, taken by value",
        ),
    ] {
        let message = refusal(&format!("{ATOMIC_HANDLE}\n{extra}"));
        assert!(
            message.contains(expected),
            "{extra}\nexpected '{expected}', got: {message}"
        );
    }
}

const ATOMIC_RING: &str = "pub struct Ring {\n    slots: ChunkSeq[Atomic[u64]],\n    marks: ChunkSeq[Atomic[bool]]\n}\n\npub fn ring_new(cap: u64) -> Ring {\n    let mut slots = ChunkSeq::new[Atomic[u64]]();\n    let mut marks = ChunkSeq::new[Atomic[bool]]();\n    for i in 0..cap {\n        let slot: Atomic[u64] = Atomic::new(0);\n        slots.push(sink slot);\n        let mark: Atomic[bool] = Atomic::new(false);\n        marks.push(sink mark);\n    }\n    Ring { slots: slots, marks: marks }\n}\n\npub fn ring_len(in r: Ring) -> u64 {\n    r.slots.len()\n}\n";

/// A handle may hold a `ChunkSeq` of `Atomic[T]` cells: its view hands Rust
/// the slots as an `AtomicSeq` of the matching `core::sync::atomic` type.
#[test]
fn atomic_sequences_export_inside_handles() {
    let lib = compile_source("t.ves", ATOMIC_RING, &options("t", None)).unwrap();
    let ring = &lib.interface.types["Ring"];
    assert!(ring.handle && ring.owns_sequence && ring.words == 2);
    let binding = rust_binding(&lib.interface, &BindingOptions { types_path: None });
    for atomic in ["AtomicU64", "AtomicBool"] {
        assert!(
            binding.contains(&format!(
                "vesper_port_abi::AtomicSeq<'a, core::sync::atomic::{atomic}>"
            )),
            "{binding}"
        );
        assert!(
            binding.contains(&format!(
                "vesper_port_abi::AtomicSeq::<core::sync::atomic::{atomic}>::from_handle(w["
            )),
            "{binding}"
        );
    }
    let json = export::interface_json(&lib.interface).unwrap();
    let back: export::LibraryInterface = serde_json::from_str(&json).unwrap();
    assert_eq!(back, lib.interface);
}

/// A sequence of atomic cells has no home outside a handle either.
#[test]
fn atomic_sequences_cross_only_inside_handles() {
    let message = refusal("pub fn bare(in a: ChunkSeq[Atomic[u64]]) -> u64 {\n    a.len()\n}\n");
    assert!(
        message.contains("crosses only inside a handle type"),
        "{message}"
    );
}

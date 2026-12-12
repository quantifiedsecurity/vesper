//! End-to-end declaration reader differential, including the lifted ABI.
use vesper_migrate::{ErrorKind, Limits, readers};

#[test]
fn crate_attributes_where_clauses_and_tuple_arrays_keep_following_items() {
    let m = readers::analyze_source(
        "r",
        "#![allow(dead_code)]
         #![cfg_attr(test, allow(unused))]
         fn helper<T>(x: T) where T: Copy {}
         pub fn bounded<T>(x: T) where T: Copy + Fn(u32) {}
         pub fn inspect(values: &[(u32, u32); 2]) {}
         pub fn grouped(values: &[(u8); 4]) {}
         pub fn visible() {}",
        Limits::default(),
    )
    .unwrap();
    assert!(m.function("helper").is_none());
    assert!(m.function("bounded").is_none());
    assert!(
        m.refusals
            .iter()
            .any(|r| r.item == "fn bounded" && r.reason == vesper_migrate::RefusalReason::Generic)
    );
    assert_eq!(
        m.function("inspect").unwrap().params[0].ty,
        "[(u32, u32); 2]"
    );
    assert_eq!(m.function("grouped").unwrap().params[0].ty, "[u8; 4]");
    assert!(m.function("visible").is_some());
}

#[test]
fn initialized_globals_are_refused_without_losing_prototypes() {
    let m = readers::analyze_header(
        "r.h",
        "static const uint32_t VERSION = 1;
         uint32_t table[2] = {1, 2}, more = 0;
         uint32_t another = pair(1, 2);
         const char *text = \"; , }\";
         void visible(void);",
        Limits::default(),
    )
    .unwrap();
    assert!(m.function("visible").is_some());
    for global in ["VERSION", "table", "more", "another", "text"] {
        assert!(
            m.refusals
                .iter()
                .any(|r| r.item == format!("global {global}"))
        );
    }
    for bad in ["int a = ;", "int a = {0, 1;", "int a = f(2;"] {
        assert!(readers::analyze_header("bad.h", bad, Limits::default()).is_err());
    }
}

#[test]
fn nested_arrays_and_attributed_members_preserve_neighboring_items() {
    let m = readers::analyze_source(
        "r",
        "pub fn inspect(#[allow(unused)] x: &[[u8; 4]; 2]) {}
         pub struct S { #[allow(dead_code)] pub x: u32, pub m: [[u8; 4]; 2] }
         #[repr(C)] pub enum Simple { #[allow(dead_code)] A, B }
         pub enum E { A { x: u32 } }
         pub fn visible() {}",
        Limits::default(),
    )
    .unwrap();
    let f = m.function("inspect").unwrap();
    assert_eq!(f.params[0].ty, "[[u8; 4]; 2]");
    assert!(f.sys.is_err());
    let fields = &m.structure("S").unwrap().fields;
    assert_eq!(fields[0].ty, "u32");
    assert_eq!(fields[1].ty, "[[u8; 4]; 2]");
    assert!(m.enumeration("Simple").is_some());
    assert!(m.enumeration("E").is_none());
    assert!(
        m.refusals
            .iter()
            .any(|r| r.item == "enum E" && r.detail == "data-carrying enums are not lifted")
    );
    assert!(m.function("visible").is_some());
}

#[test]
fn aggregate_names_and_aliases_resolve_before_fields_are_lifted() {
    let m = readers::analyze_source(
        "r",
        "pub struct Outer { pub items: Vec<Inner> }
         pub struct Inner { pub x: u32 }
         pub struct Missing { pub h: Hidden }
         struct Hidden;
         pub type Count = u32;
         pub type Index = Count;
         pub fn make() -> Option<Index> { None }",
        Limits::default(),
    )
    .unwrap();
    assert_eq!(m.structure("Outer").unwrap().fields[0].ty, "Vec[Inner]");
    assert_eq!(m.function("make").unwrap().result, "Option[u32]");
    assert!(m.structure("Missing").is_none());
    assert!(m.refusals.iter().any(|r| r.detail
        == "field `h`: unknown type `Hidden` (not a public crate item or supported std type)"));
}

#[test]
fn nested_unavailable_types_refuse_only_their_dependants() {
    let m = readers::analyze_source(
        "r",
        "pub struct Inner { pub b: Option<Bad> }
         pub struct Bad { pub h: Missing }
         struct Private;
         pub type Alias = u32;
         pub type Values = [Alias; 2];
         pub fn foo() -> Vec<Values> { unimplemented!() }
         pub fn opaque(x: Option<Private>) {}
         pub fn opaque_result() -> Option<Private> { None }
         pub fn good() {}",
        Limits::default(),
    )
    .unwrap();
    assert!(m.structs.is_empty());
    assert_eq!(m.function("foo").unwrap().result, "Vec[[u32; 2]]");
    assert!(m.function("good").is_some());
    assert!(m.function("opaque").is_none());
    assert!(m.function("opaque_result").is_none());
    for prefix in [
        "field `b`: uses `Bad`",
        "parameter `x`: unknown type `Private`",
        "return type: unknown type `Private`",
    ] {
        assert!(
            m.refusals.iter().any(|r| r.detail.starts_with(prefix)),
            "{prefix}"
        );
    }
}

#[test]
fn restricted_items_doc_attributes_and_generic_calls_keep_their_semantics() {
    use vesper_migrate::Mode;
    let m = readers::analyze_source(
        "r",
        r##"pub(crate) fn helper() {}
            pub(in crate) mod internal { pub fn hidden() {} }
            #[doc = "vesper-migrate: p in"]
            #[no_mangle]
            pub unsafe extern "C" fn forward(p: *const u32) {}
            #[no_mangle]
            #[doc = r#"vesper-migrate: p in"#]
            pub unsafe extern "C" fn raw(p: *const u32) {}
            pub struct S { pub(crate) items: [u8; 4] }
            pub fn fill(s: &mut S) { s.items.fill_with::<_>(|| 0); }"##,
        Limits::default(),
    )
    .unwrap();
    assert!(m.function("helper").is_none());
    assert!(m.function("hidden").is_none());
    for name in ["forward", "raw"] {
        let f = m.function(name).unwrap();
        assert_eq!(f.params[0].mode, Mode::In);
        assert!(f.sys.is_ok());
    }
    let arg = &m.function("fill").unwrap().params[0];
    assert_eq!(arg.mode, Mode::Inout);
    assert_eq!(arg.footprint.as_ref().unwrap(), &["items"]);
}

#[test]
fn c_pointer_const_does_not_qualify_the_element() {
    use vesper_migrate::Mode;
    let m = readers::analyze_header(
        "a.h",
        "void f(uint32_t * const p); void g(const uint32_t * const p); void visible(void);",
        Limits::default(),
    )
    .unwrap();
    assert_eq!(m.function("f").unwrap().params[0].mode, Mode::Inout);
    assert_eq!(m.function("g").unwrap().params[0].mode, Mode::In);
    assert!(m.function("visible").is_some());
}

#[test]
fn rust_item_context_and_type_spelling_survive_lifting() {
    let m = readers::analyze_source(
        "r",
        r##"pub struct S { pub items: Vec<u8> }
pub struct Unit;
impl Default for Unit { fn default() -> Self { Unit } }
struct Hidden;
impl Hidden { pub fn answer() -> u32 { 0 } }
#[repr(C)] pub struct Buffer { pub bytes: [u8; 1_024] }
#[repr(C)] pub struct Pair { pub data: crate::Buffer }
#[repr(u32)] pub enum E { A = 0b10_10u32, B = 0o17, C = 0x1_au32 }
impl Buffer { pub fn consume(other: Self) -> Self { other } }
const fn helper() -> u32 { 0 }
#[inline] pub const fn visible() -> u32 { 1 }
#[allow(dead_code)] #[doc = "look"] pub fn inspect(s: &crate::Buffer) {}
#[no_mangle] pub extern "C" fn string(text: &str) {}
#[no_mangle] pub extern "C" fn borrow(b: &bool) {}
#[no_mangle] pub extern "C" fn fl(f: &mut f64) {}
#[no_mangle] pub extern "C" fn en(e: &E) {}
"##,
        Limits::default(),
    )
    .unwrap();
    assert!(m.function("visible").is_some());
    assert!(m.function("Hidden::answer").is_none());
    let f = m.function("Buffer::consume").unwrap();
    assert_eq!((&*f.params[0].ty, &*f.result), ("Buffer", "Buffer"));
    assert_eq!(m.function("inspect").unwrap().params[0].ty, "Buffer");
    assert_eq!(m.structure("S").unwrap().fields[0].ty, "Vec[u8]");
    assert_eq!(m.structure("Pair").unwrap().fields[0].ty, "Buffer");
    assert_eq!(m.structure("Buffer").unwrap().fields[0].ty, "[u8; 1024]");
    assert_eq!(
        m.enumeration("E")
            .unwrap()
            .variants
            .iter()
            .map(|v| v.1)
            .collect::<Vec<_>>(),
        [10, 15, 26]
    );
    for (name, ty) in [
        ("string", "Str"),
        ("borrow", "bool"),
        ("fl", "f64"),
        ("en", "E"),
    ] {
        let f = m.function(name).unwrap();
        assert_eq!(f.params[0].ty, ty);
        assert!(f.sys.is_err());
    }
}

#[test]
fn array_parameters_decay_after_typedef_resolution() {
    let m = readers::analyze_header(
        "h",
        "typedef uint32_t Words[4]; typedef Words Block;
         void fill(Words words); void paint(Block block); void direct(uint32_t words[4]);
         void sized(Block block, size_t count); void single(uint32_t *word);",
        Limits::default(),
    )
    .unwrap();
    for name in ["fill", "paint", "direct"] {
        assert!(m.function(name).is_none());
        assert!(m.refusals.iter().any(|r| r.item == format!("fn {name}")
            && r.reason == vesper_migrate::RefusalReason::ArrayWithoutLength));
    }
    let sized = &m.function("sized").unwrap().params;
    assert_eq!(sized.len(), 1);
    assert_eq!(sized[0].ty, "Option[CSlice[u32]]");
    assert!(m.function("single").is_some());
}

#[test]
fn c_typedef_array_keeps_the_bound() {
    let m = readers::analyze_header(
        "h",
        "typedef uint8_t Bytes[4]; struct S { Bytes data; }; void visible(void);",
        Limits::default(),
    )
    .unwrap();
    assert!(m.function("visible").is_some());
    assert_eq!(
        vesper_migrate::synth::wire_sizes(&m),
        [("S".to_owned(), 4, 1)]
    );
}

#[test]
fn invalid_enum_carriers_refuse_the_abi_in_both_directions() {
    let m = readers::analyze_source(
        "r",
        r#"
        pub enum E { A, B }
        #[repr(u8)] pub enum TooLarge { A = 256 }
        #[no_mangle] pub extern "C" fn take(x: E) {}
        #[no_mangle] pub extern "C" fn give() -> E { E::A }
        #[no_mangle] pub extern "C" fn overflow() -> TooLarge { TooLarge::A }
    "#,
        Limits::default(),
    )
    .unwrap();
    for (name, ty) in [("take", "E"), ("give", "E"), ("overflow", "TooLarge")] {
        let why = m.enumeration(ty).unwrap().carrier.as_ref().unwrap_err();
        let err = m.function(name).unwrap().sys.as_ref().unwrap_err();
        assert_eq!(err.reason, why.reason);
        assert!(err.detail.contains(&why.detail));
    }
}

#[test]
fn rust_fields_resolve_chained_aliases_before_wire_layout() {
    let m = readers::analyze_source(
        "r",
        "pub type Count = u32; pub type Index = Count;
        #[repr(C)] pub struct S { pub x: Index }",
        Limits::default(),
    )
    .unwrap();
    let s = m.structure("S").unwrap();
    assert_eq!(s.fields[0].ty, "u32");
    assert!(s.wire.is_ok());
    let private = readers::analyze_source(
        "r",
        "type Count = u32;
        #[repr(C)] pub struct S { pub x: Count }",
        Limits::default(),
    )
    .unwrap();
    assert!(private.structure("S").is_none());
    assert_eq!(
        private.refusals[0].detail,
        "field `x`: unknown type `Count` (not a public crate item or supported std type)"
    );
}

#[test]
fn quoted_initializers_do_not_terminate_the_module() {
    let source = r##"
        const VERSION: &'static str = "v1; \" }";
        static RAW: &str = r#" ; " ] "#;
        pub const DELIM: char = ';';
        pub static QUOTE: char = '\'';
        pub fn visible() {}
    "##;
    let m = readers::analyze_source("r", source, Limits::default()).unwrap();
    assert!(m.function("visible").is_some());
    assert_eq!(
        m.refusals
            .iter()
            .map(|r| r.item.as_str())
            .collect::<Vec<_>>(),
        ["const DELIM", "static QUOTE"]
    );
    assert_eq!(m.refusals[1].detail, "global state is not lifted");
    assert!(
        readers::analyze_source("r", "const X: &str = \"unterminated;", Limits::default()).is_err()
    );
}

#[test]
fn rust_raw_strings_keep_embedded_delimiters_in_the_body() {
    let source = r###"pub fn f() { let _ = r#"a " } b"#; let _ = br##" "# ] "##; }
        pub fn after() {}"###;
    let m = readers::analyze_source("r", source, Limits::default()).unwrap();
    assert!(m.function("after").is_some());
    assert!(
        readers::analyze_source("r", "pub fn f() { let _ = r#\"x\"; }", Limits::default()).is_err()
    );
}

#[test]
fn unsupported_abi_results_keep_their_surface_declarations() {
    let m = readers::analyze_source(
        "r",
        "pub struct S { pub x: u32 }
        pub fn make() -> S { S { x: 0 } }
        pub fn real() -> f64 { 1.0 }",
        Limits::default(),
    )
    .unwrap();
    for (name, ty) in [("make", "S"), ("real", "f64")] {
        let f = m.function(name).unwrap();
        assert_eq!(f.result, ty);
        assert!(f.sys.is_err());
    }
}

#[test]
fn c_bounds_use_enumerators_and_operator_precedence() {
    let m = readers::analyze_header(
        "h",
        "enum Size { N = 4 };
        struct S { uint8_t data[N]; uint8_t more[(N + 1) * 2]; };
        void after(void);",
        Limits::default(),
    )
    .unwrap();
    assert!(m.function("after").is_some());
    assert_eq!(
        vesper_migrate::synth::wire_sizes(&m),
        [("S".to_owned(), 14, 1)]
    );
}

#[test]
fn malformed_items_and_budget_exhaustion_cannot_export_a_prefix() {
    let limits = Limits::default();
    for source in [
        "pub fn a(){} pub fn b(x:u32) {",
        "pub fn a(){} /*",
        "pub mod inner {",
    ] {
        assert_eq!(
            readers::analyze_source("r", source, limits)
                .unwrap_err()
                .kind,
            ErrorKind::Syntax
        );
    }
    for header in [
        "void a(void); uint32_t b(",
        "struct S { int x; ",
        "enum e { A = (1 + 2 };",
    ] {
        assert_eq!(
            readers::analyze_header("c.h", header, limits)
                .unwrap_err()
                .kind,
            ErrorKind::Syntax
        );
    }
    let small = Limits {
        parameters: 1,
        ..limits
    };
    assert_eq!(
        readers::analyze_source("r", "fn a(x:u32,y:u32){}", small)
            .unwrap_err()
            .kind,
        ErrorKind::Limit
    );
    assert_eq!(
        readers::analyze_header("c.h", "int a(int x,int y);", small)
            .unwrap_err()
            .kind,
        ErrorKind::Limit
    );
}

#[test]
fn aliases_preserve_qualifiers_and_aggregate_types_cannot_leak_into_the_abi() {
    use vesper_migrate::{PointerAccess, SysParam};
    let limits = Limits::default();
    let migration = readers::analyze_header(
        "c.h",
        "typedef const uint32_t ReadOnly; typedef ReadOnly Word; void f(Word *p);",
        limits,
    )
    .unwrap();
    let sys = migration.function("f").unwrap().sys.as_ref().unwrap();
    assert!(matches!(
        sys.params[0].1,
        SysParam::Pointer {
            access: PointerAccess::In,
            ..
        }
    ));
    let rust = r#"
        type Bytes = [u8; 4];
        #[no_mangle] pub extern "C" fn array(a: &Bytes) {}
        #[no_mangle] pub extern "C" fn generic(a: Option<[u8; 4]>) {}
        #[no_mangle] pub extern "C" fn by_value(a: Bytes) {}
        #[no_mangle] pub extern "C" fn supported(a: u32) -> u32 { a }"#;
    let migration = readers::analyze_source("r", rust, limits).unwrap();
    for name in ["array", "generic", "by_value"] {
        assert!(migration.function(name).unwrap().sys.is_err());
    }
    assert!(migration.function("supported").unwrap().sys.is_ok());
}

#[test]
fn callbacks_and_zero_sized_arguments_never_become_unit_abi_values() {
    let rust = r#"
        type Callback = fn();
        type Nothing = ();
        #[no_mangle] pub extern "C" fn direct() -> fn() { || {} }
        #[no_mangle] pub extern "C" fn indirect() -> Callback { || {} }
        #[no_mangle] pub extern "C" fn apply(f: Callback) { f(); }
        #[no_mangle] pub extern "C" fn hidden(a: Nothing) {}
        #[no_mangle] pub extern "C" fn explicit(a: ()) {}
        #[no_mangle] pub extern "C" fn noop() -> () {}
        #[no_mangle] pub extern "C" fn grouped(x: (u32)) -> (u32) { x }
        #[no_mangle] pub extern "C" fn tuple(x: (u32,)) -> (u32,) { x }"#;
    let migration = readers::analyze_source("r", rust, Limits::default()).unwrap();
    for name in ["direct", "indirect", "apply"] {
        assert!(migration.function(name).is_none(), "{name}");
    }
    for name in ["hidden", "explicit", "tuple"] {
        assert!(migration.function(name).unwrap().sys.is_err(), "{name}");
    }
    assert_eq!(migration.function("tuple").unwrap().result, "(u32)");
    for name in ["noop", "grouped"] {
        assert!(migration.function(name).unwrap().sys.is_ok(), "{name}");
    }
}

#[test]
fn grouping_preserves_projected_writes_and_reads() {
    use vesper_migrate::Mode;
    let migration = readers::analyze_source(
        "r",
        "pub struct State { pub x: u32 }
         pub fn write(s: &mut State) { (s.x) = 1; }
         pub fn add(s: &mut State) { ((s.x) /* group */) += 1; }
         pub fn read(s: &mut State) -> bool { (s.x) == 1 }",
        Limits::default(),
    )
    .unwrap();
    for (name, mode) in [
        ("write", Mode::Inout),
        ("add", Mode::Inout),
        ("read", Mode::In),
    ] {
        let arg = &migration.function(name).unwrap().params[0];
        assert_eq!(arg.mode, mode, "{name}");
        assert_eq!(arg.footprint.as_ref().unwrap(), &["x"]);
    }
}

#[test]
fn excluded_modules_skip_nested_items_but_check_delimiters() {
    let source = "#[cfg(test)] mod tests { #[test] fn smoke() {} }
        mod private { #[allow(dead_code)] pub fn hidden() {} }
        #[cfg(feature = \"optional\")] pub mod optional { #[inline] pub fn conditional() {} }
        pub fn visible() {}";
    let m = readers::analyze_source("r", source, Limits::default()).unwrap();
    assert!(m.function("visible").is_some());
    assert!(m.function("hidden").is_none());
    assert!(m.function("conditional").is_none());
    assert!(m.refusals.iter().any(|r| r.item == "mod optional"));
    for invalid in [
        "mod hidden { fn f() { ] }",
        "pub mod visible { #[bogus] pub fn f() {} }",
    ] {
        assert!(readers::analyze_source("r", invalid, Limits::default()).is_err());
    }
}

#[test]
fn lifetimes_and_labels_do_not_open_character_literals() {
    let source = r#"pub fn run() {
        let _: &'static str = "";
        let _ = ('x', '}', '\'', '\\');
        'outer: loop { break 'outer; }
    }
    pub fn following() {}"#;
    let m = readers::analyze_source("r", source, Limits::default()).unwrap();
    assert!(m.function("following").is_some());
}

#[test]
fn nested_paths_respect_parent_access_and_mutable_dereferences() {
    use vesper_migrate::Mode;
    let migration = readers::analyze_source(
        "r",
        "
        pub struct Item { pub x: u32 }
        pub struct State { pub item: Item, pub y: u32 }
        pub fn write(s: &mut State) { let r = &mut (*s).item.x; *r = 1; }
        pub fn read(s: &mut State) { let _ = s.item.x + s.y; let _ = &s.item; }
        ",
        Limits::default(),
    )
    .unwrap();
    let write = &migration.function("write").unwrap().params[0];
    assert_eq!(write.mode, Mode::Inout);
    assert_eq!(write.footprint.as_ref().unwrap(), &["item.x"]);
    let read = &migration.function("read").unwrap().params[0];
    assert_eq!(read.mode, Mode::In);
    assert_eq!(read.footprint.as_ref().unwrap(), &["item", "y"]);
}

#[test]
fn unsupported_declarators_never_become_callable_symbols() {
    let limits = Limits::default();
    for bad in [
        "int (*bad)(int);",
        "void bad(int (*cb)(int));",
        "void bad(uint32_t **ptr);",
        "void bad(uint32_t * _Nonnull _Nullable ptr);",
        "void bad(uint8_t p[4][3]);",
        "int ok(void), bad(int a, );",
    ] {
        if let Ok(migration) = readers::analyze_header("c.h", bad, limits) {
            assert!(migration.function("bad").is_none(), "{bad}");
        }
    }
    let tiny = Limits { items: 1, ..limits };
    assert_eq!(
        readers::analyze_header("c.h", "int a(void), b(void);", tiny)
            .unwrap_err()
            .kind,
        ErrorKind::Limit
    );
}

mod differential {
    use super::*;
    use std::{hint::black_box, path::Path, time::Instant};
    use vesper_migrate::Migration;
    const HEADER: &str = "legacy_codec.h";
    const RUST_CRATE: &str = "legacy_codec";
    const ROUNDS: usize = 30;
    const PER_WINDOW: usize = 8;
    const TYPES: &[(&str, &str)] = &[
        ("int8_t", "i8"),
        ("uint8_t", "u8"),
        ("int16_t", "i16"),
        ("uint16_t", "u16"),
        ("int32_t", "i32"),
        ("uint32_t", "u32"),
        ("int64_t", "i64"),
        ("uint64_t", "u64"),
        ("size_t", "usize"),
    ];

    #[test]
    fn declarations_match_the_reference_readers() {
        let limits = Limits::default();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        // Full Migration values captured from the retired reference readers
        // after the live gate. Keep the independent oracle across the flip.
        let mut reference = include_str!("fixtures/declarations.golden").lines();
        let compare = |reference: &mut std::str::Lines<'_>, migration: Migration, source: &str| {
            assert_eq!(
                format!("{migration:?}"),
                reference.next().expect("missing reference"),
                "{source}"
            );
        };
        let source = std::fs::read_to_string(fixtures.join(HEADER)).unwrap();
        compare(
            &mut reference,
            readers::analyze_header(HEADER, &source, limits).unwrap(),
            &source,
        );
        let dir = fixtures.join(RUST_CRATE);
        compare(
            &mut reference,
            readers::analyze_crate_dir(&dir, limits).unwrap(),
            RUST_CRATE,
        );
        let mut cases = 2;
        for header in [
            "int f(int a), g(int b);",
            "typedef uint32_t Word, *WordPtr; Word f(Word x); void g(WordPtr p);",
            "typedef struct { uint8_t a, b; uint16_t c, d; } P; void visit(const P *p);",
            "typedef struct P { uint32_t x, y; } Pair, *PairPtr; void f(PairPtr ptr);",
            "typedef unsigned int U, V; V f(U a), g(V v);",
            "struct S { uint8_t left[2], right[3]; };",
            "typedef enum E { X = 1, Y = 2 } E, Other; E map(Other x);",
            "extern int a, b; void z(void);",
            "void f(void), g(int x), h(int x, int y);",
        ] {
            compare(
                &mut reference,
                readers::analyze_header(HEADER, header, limits).unwrap(),
                header,
            );
            cases += 1;
        }
        for source in [
            "pub fn f(x: Vec<u8>) -> Option<u8> { None }",
            "pub fn f(x: Option<Vec<u32>>) -> Result<Vec<u8>, u32> { todo!() }",
            "pub fn f(x: Box<u64>, y: String) -> (u32, u8) { todo!() }",
            "pub fn f(x: &mut [u32; 4], y: &[u8; 8]) {}",
            "pub fn f(x: [u8; 4]) -> [u8; 4] { x }",
            "pub fn f(x: &[u8], y: &mut [u32]) {}",
            "pub fn f(x: (u32, u32)) -> () {}",
            "pub fn f<T>(x: T) -> T { x }",
            "pub fn f(x: &Vec<u8>) -> usize { x.len() }",
            "pub fn f(x: std::vec::Vec<u32>) -> std::option::Option<u32> { None }",
            r#"#[no_mangle] pub extern "C" fn f(x: &[u32; 4]) {}"#,
            r#"#[no_mangle] pub extern "C" fn f(x: Vec<u8>) -> Option<u32> { None }"#,
            r#"#[no_mangle] pub extern "C" fn f() -> [u32; 2] { [0,0] }"#,
        ] {
            compare(
                &mut reference,
                readers::analyze_source(RUST_CRATE, source, limits).unwrap(),
                source,
            );
            cases += 1;
        }
        for body in [
            "s.x = s.y;",
            "s.x += s.y;",
            "let _ = s.x + s.y;",
            "let _ = (*s).x;",
            "let _ = s.items[s.cursor];",
            "s.items[s.cursor] ^= s.y;",
            "s.items[0] = s.x;",
            "let _ = &mut s.x;",
            "let _ = s.x == s.y;",
            "let _ = s.x.count_ones();",
            "let _ = s;",
        ] {
            let source = format!(
                "#[repr(C)] pub struct S {{ pub x: u8, pub y: u8, pub items: [u8; 4], pub cursor: u8 }} pub fn f(s: &mut S) {{ {body} }}"
            );
            compare(
                &mut reference,
                readers::analyze_source(RUST_CRATE, &source, limits).unwrap(),
                &source,
            );
            cases += 1;
        }
        for body in [
            "s.inner.x += s.inner.y;",
            "let _ = s.inner.x + s.inner.y;",
            "let _ = &mut s.inner.x;",
            "s.inner.x = s.inner.y;",
        ] {
            let source = format!(
                "#[repr(C)] pub struct Inner {{ pub x: u32, pub y: u32 }} #[repr(C)] pub struct State {{ pub inner: Inner }} pub fn f(s: &mut State) {{ {body} }}"
            );
            compare(
                &mut reference,
                readers::analyze_source(RUST_CRATE, &source, limits).unwrap(),
                &source,
            );
            cases += 1;
        }
        for &(ct, rt) in TYPES {
            for header in [
                format!("typedef {ct} T, *TP; T id(T a), next(T b);"),
                format!("struct S {{ {ct} x,y; }}; void f(const struct S *ptr);"),
                format!("void f(const {ct} * _Nonnull p);"),
                format!("void f({ct} *p) __attribute__((nonnull(1)));"),
                format!("void f({ct} **p);"),
                format!("void f({ct} a[4]);"),
                format!("{ct} f(void), g({ct} x, ...);"),
            ] {
                compare(
                    &mut reference,
                    readers::analyze_header(HEADER, &header, limits).unwrap(),
                    &header,
                );
                cases += 1;
            }
            for wrapper in [
                format!("&[{rt}; 8]"),
                format!("&mut [{rt}; 2]"),
                format!("Vec<Option<{rt}>>"),
                format!("Result<{rt}, u8>"),
                format!("&mut [{rt}]"),
                format!("&{rt}"),
                format!("*mut {rt}"),
                format!("({rt}, Option<{rt}>)"),
            ] {
                let source = format!("pub fn transform(value: {wrapper}) {{}}");
                compare(
                    &mut reference,
                    readers::analyze_source(RUST_CRATE, &source, limits).unwrap(),
                    &source,
                );
                cases += 1;
            }
        }
        // Parser-specific prose differs. The stable diagnostic is its
        // category and one-based source line. No partial export is allowed.
        for (rust_input, malformed) in [
            (false, "void ok(void);\nint bad(int x,);"),
            (false, "int a(void);\nint b( ;"),
            (false, "int a(void);\nstruct S { uint32_t ;"),
            (false, "int a(void);\nint b, ;"),
            (false, "int a(void);\ntypedef unsigned int ,;"),
            (true, "pub fn ok() {}\npub fn bad(x: ) {}"),
            (true, "pub fn ok() {}\npub struct S { x: }"),
            (true, "pub fn ok() {}\npub fn bad( {}"),
            (true, "pub fn ok() {}\npub fn bad(x: [u8; ]) {}"),
            (true, "pub fn ok() {}\npub fn bad(x: *u8) {}"),
        ] {
            let diagnostic = if rust_input {
                readers::analyze_source(RUST_CRATE, malformed, limits)
            } else {
                readers::analyze_header(HEADER, malformed, limits)
            }
            .unwrap_err();
            let key = (diagnostic.kind, diagnostic.line);
            assert_eq!(format!("{key:?}"), reference.next().unwrap(), "{malformed}");
            cases += 1;
        }
        for &(ct, rt) in TYPES {
            for &(out_c, out_r) in TYPES {
                let header = format!("{out_c} f({ct} value); void g(const {ct} *data, size_t n);");
                compare(
                    &mut reference,
                    readers::analyze_header(HEADER, &header, limits).unwrap(),
                    &header,
                );
                let source = format!(
                    r#"#[unsafe(no_mangle)] pub extern "C" fn f(value: {rt}) -> {out_r} {{ value as {out_r} }}
/// vesper-migrate: data in len n
#[no_mangle] pub unsafe extern "C" fn g(data: *const {rt}, n: usize) {{}}"#
                );
                compare(
                    &mut reference,
                    readers::analyze_source(RUST_CRATE, &source, limits).unwrap(),
                    &source,
                );
                cases += 2;
            }
        }
        assert!(reference.next().is_none(), "unconsumed reference rows");
        println!("flip-gate differential differences=0 cases={cases}");
    }

    #[test]
    #[ignore = "release throughput benchmark"]
    fn declaration_throughput() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let header = std::fs::read_to_string(fixtures.join(HEADER)).unwrap();
        let dir = fixtures.join(RUST_CRATE);
        let limits = Limits::default();
        let run = || {
            black_box(readers::analyze_header(HEADER, &header, limits).unwrap());
            black_box(readers::analyze_crate_dir(&dir, limits).unwrap());
        };
        run();
        let mut timings = Vec::with_capacity(ROUNDS);
        for _ in 0..ROUNDS {
            let start = Instant::now();
            for _ in 0..PER_WINDOW {
                run();
            }
            timings.push(start.elapsed().as_nanos() / PER_WINDOW as u128);
        }
        timings.sort_unstable();
        println!(
            "median {} ns per header + crate ({ROUNDS} windows)",
            timings[ROUNDS / 2]
        );
    }
}

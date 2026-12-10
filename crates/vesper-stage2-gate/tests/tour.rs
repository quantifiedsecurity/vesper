//! The language tour's Wasm module (`@vesper/tour`, website/), built by
//! Stage 2 as a bare core module that a browser loads with no imports.
mod support;

use support::*;
use wasmtime::{Engine, Instance, Module, Store, TypedFunc};

/// The entry export of a Stage 2 core module (packages/vesper-wit-component).
const ENTRY_EXPORT: &str = "vesper:program/entry@0.1.0#main";
const TOUR_PACKAGE: &str = "packages/vesper-tour";
/// `cabi_realloc`'s alignment for a byte buffer.
const BYTE_ALIGN: i32 = 1;
/// The entry returns the address of a (pointer, length) pair of 32-bit words.
const WORD_BYTES: usize = 4;

/// Requests and the responses the retired Rust tour (src/browser_tour.rs) gave.
const CASES: &[(&str, &str)] = &[
    (
        r#"{"source":"fn main()->i64{42}","mode":"format"}"#,
        r#"{"ok":true,"output":"fn main() -> i64 {\n    42\n}\n"}"#,
    ),
    (
        r#"{"source":"fn main(","mode":"format","test_case":null}"#,
        r#"{"ok":false,"output":"Syntax { offset: 8 }"}"#,
    ),
    (
        r#"{"source":"","mode":"nope"}"#,
        r#"{"ok":false,"output":"Invalid Vesper tour request."}"#,
    ),
    (
        r#"not json"#,
        r#"{"ok":false,"output":"Invalid Vesper tour request."}"#,
    ),
    (
        r#"{"source":"fn main() -> i64 { 42 }","mode":"check"}"#,
        r#"{"ok":true,"output":"Source checks successfully."}"#,
    ),
    // Columns count characters, ranges count UTF-16 units.
    (
        "{\"source\":\"// \u{1F600}\\nfn main() -> i64 { true }\",\"mode\":\"check\"}",
        "{\"ok\":false,\"output\":\"2:20  E0200  expected i64, found bool\\n2:18  E0200  expected i64, found bool\\n\",\"diagnostics\":[{\"code\":\"E0200\",\"message\":\"expected i64, found bool\",\"start\":25,\"end\":29},{\"code\":\"E0200\",\"message\":\"expected i64, found bool\",\"start\":23,\"end\":31}]}",
    ),
    // A `sugar` source is declined until the expansion is ported.
    (
        r#"{"source":"sugar s: infix(`.+`, additive, left) {}","mode":"check"}"#,
        r#"{"ok":false,"output":"The 'check' mode is not available in this build of the tour yet."}"#,
    ),
    // A source with diagnostics highlights at Tier 0, as the Rust tour does.
    (
        r#"{"source":"fn main() -> i64 { true }","mode":"highlight"}"#,
        "{\"ok\":true,\"output\":\"<pre class=\\\"vc\\\" data-vc-tier=\\\"0\\\"><code><span class=\\\"vc-k\\\">fn</span> <span class=\\\"vc-f\\\">main</span><span class=\\\"vc-o\\\">(</span><span class=\\\"vc-o\\\">)</span> <span class=\\\"vc-o\\\">-&gt;</span> <span class=\\\"vc-t\\\">i64</span> <span class=\\\"vc-o\\\">{</span> <span class=\\\"vc-n\\\">true</span> <span class=\\\"vc-o\\\">}</span></code></pre>\\n\"}",
    ),
    // A source that checks highlights at Tier 1.
    (
        r#"{"source":"fn main() -> i64 { 42 }","mode":"highlight"}"#,
        "{\"ok\":true,\"output\":\"<pre class=\\\"vc\\\" data-vc-tier=\\\"1\\\"><code><span class=\\\"vc-k\\\">fn</span> <span class=\\\"vc-f\\\">main</span><span class=\\\"vc-o\\\">(</span><span class=\\\"vc-o\\\">)</span> <span class=\\\"vc-o\\\">-&gt;</span> <span class=\\\"vc-t\\\">i64</span> <span class=\\\"vc-o\\\">{</span> <span class=\\\"vc-n\\\">42</span> <span class=\\\"vc-o\\\">}</span></code></pre>\\n\"}",
    ),
    // A syntax error answers the parser's diagnostics.
    (
        r#"{"source":"fn main(","mode":"check"}"#,
        "{\"ok\":false,\"output\":\"1:9  E0002  expected RParen, found Eof\\n1:9  E0002  expected LBrace, found Eof\\n1:9  E0002  expected RBrace, found Eof\\n\",\"diagnostics\":[{\"code\":\"E0002\",\"message\":\"expected RParen, found Eof\",\"start\":8,\"end\":8},{\"code\":\"E0002\",\"message\":\"expected LBrace, found Eof\",\"start\":8,\"end\":8},{\"code\":\"E0002\",\"message\":\"expected RBrace, found Eof\",\"start\":8,\"end\":8}]}",
    ),
    // Two `inout` arguments of one projected place: both E0301 rows.
    (
        "{\"source\":\"struct Room { seats: u64, used: u64 }\\nfn transfer(inout room.{used}: Room, inout other: u64) { room.used = other; other = 0; }\\nfn main() -> u64 {\\n    let mut room = Room { seats: 8, used: 2 };\\n    transfer(inout room, inout room.used);\\n    room.used\\n}\\n\",\"mode\":\"check\"}",
        "{\"ok\":false,\"output\":\"5:32  E0301  overlapping arguments 'room.used' and 'room.used' violate alias XOR mutability\\n5:32  E0301  access to 'room.used' conflicts with active argument loan 'room.used'\\n\",\"diagnostics\":[{\"code\":\"E0301\",\"message\":\"overlapping arguments 'room.used' and 'room.used' violate alias XOR mutability\",\"start\":224,\"end\":233,\"related\":[{\"message\":\"earlier overlapping argument evaluated here\",\"start\":212,\"end\":216}]},{\"code\":\"E0301\",\"message\":\"access to 'room.used' conflicts with active argument loan 'room.used'\",\"start\":224,\"end\":233,\"related\":[{\"message\":\"conflicting argument access requested here\",\"start\":212,\"end\":216},{\"message\":\"accessed binding introduced here\",\"start\":158,\"end\":162}]}]}",
    ),
    // A source without `main` has no entry.
    (
        r#"{"source":"fn helper() -> i64 { 1 }","mode":"run"}"#,
        r#"{"ok":false,"output":"Missing entry function 'main'."}"#,
    ),
    // A program the Place IR evaluator runs.
    (
        r#"{"source":"fn main() -> i64 { 6 * 7 }","mode":"run"}"#,
        r#"{"ok":true,"output":"42"}"#,
    ),
    // A source with diagnostics answers them, as in check.
    (
        r#"{"source":"fn main() -> i64 { true }","mode":"run"}"#,
        r#"{"ok":false,"output":"1:20  E0200  expected i64, found bool\n1:18  E0200  expected i64, found bool\n","diagnostics":[{"code":"E0200","message":"expected i64, found bool","start":19,"end":23},{"code":"E0200","message":"expected i64, found bool","start":17,"end":25}]}"#,
    ),
    // A `sugar` source: the expansion, and its value.
    (
        "{\"source\":\"sugar plus_wrap: infix(`.+`, additive, left) {\\n    rule ($a:expr .+ $b:expr) => { wrapping_add($a, $b) }\\n}\\n\\nfn main() -> i64 {\\n    41 .+ 1\\n}\\n\",\"mode\":\"expand\"}",
        "{\"ok\":true,\"output\":\" \\n\\nfn main() -> i64 {\\n    ( wrapping_add((41), (1)) \\n)\\n}\\n\"}",
    ),
    // A `sugar` source: the expansion, and its value.
    (
        "{\"source\":\"sugar plus_wrap: infix(`.+`, additive, left) {\\n    rule ($a:expr .+ $b:expr) => { wrapping_add($a, $b) }\\n}\\n\\nfn main() -> i64 {\\n    41 .+ 1\\n}\\n\",\"mode\":\"macro\"}",
        "{\"ok\":true,\"output\":\"42\"}",
    ),
];

/// The tour module, instantiated: `call` runs one request.
struct Tour {
    store: Store<()>,
    instance: Instance,
}

impl Tour {
    fn new(bytes: &[u8]) -> Tour {
        let engine = Engine::default();
        let module = Module::new(&engine, bytes).expect("compile the tour module");
        let imports: Vec<String> = module
            .imports()
            .map(|i| format!("{}::{}", i.module(), i.name()))
            .collect();
        assert!(imports.is_empty(), "the tour module imports {imports:?}");
        let mut store = Store::new(&engine, ());
        let instance = Instance::new(&mut store, &module, &[]).expect("instantiate");
        Tour { store, instance }
    }

    fn call(&mut self, request: &str) -> String {
        let realloc: TypedFunc<(i32, i32, i32, i32), i32> = self
            .instance
            .get_typed_func(&mut self.store, "cabi_realloc")
            .expect("cabi_realloc");
        let entry: TypedFunc<(i32, i32), i32> = self
            .instance
            .get_typed_func(&mut self.store, ENTRY_EXPORT)
            .expect("entry");
        let memory = self
            .instance
            .get_memory(&mut self.store, "memory")
            .expect("memory");
        let len = i32::try_from(request.len()).expect("request length");
        let at = realloc
            .call(&mut self.store, (0, 0, BYTE_ALIGN, len))
            .expect("realloc");
        memory
            .write(&mut self.store, at as usize, request.as_bytes())
            .expect("write request");
        let ret = entry.call(&mut self.store, (at, len)).expect("tour entry") as usize;
        let mut words = [0u8; 2 * WORD_BYTES];
        memory
            .read(&self.store, ret, &mut words)
            .expect("result area");
        let ptr = u32::from_le_bytes(words[..WORD_BYTES].try_into().unwrap()) as usize;
        let n = u32::from_le_bytes(words[WORD_BYTES..].try_into().unwrap()) as usize;
        let mut out = vec![0u8; n];
        memory
            .read(&self.store, ptr, &mut out)
            .expect("result text");
        String::from_utf8(out).expect("UTF-8 response")
    }
}

#[test]
fn tour_core_module_answers_requests() {
    with_large_stack(|| {
        let dir = fresh("tour");
        let a = stage_a(&dir);
        let out = dir.join("vesper-tour.wasm");
        let bytes = a
            .build_core(&dir, &[TOUR_PACKAGE, "/out/vesper-tour.wasm"], &out)
            .unwrap_or_else(|e| panic!("{e}"));
        if let Some(copy) = std::env::var_os("VESPER_TOUR_WASM_OUT") {
            std::fs::write(&copy, &bytes).expect("copy the tour module");
        }
        for (request, want) in CASES {
            // A fresh instance per request: the Stage 2 heap only grows.
            let mut tour = Tour::new(&bytes);
            assert_eq!(tour.call(request), *want, "request {request}");
        }
    });
}

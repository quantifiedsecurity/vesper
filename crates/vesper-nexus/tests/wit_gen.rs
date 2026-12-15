//! The `.wit` generator: golden Vesper and Rust output, the Vesper output
//! parses and is canonically formatted, the generated Rust bindings drive a
//! real component, and unsupported constructs are typed errors.
//!
//! Set `VESPER_BLESS=1` to rewrite the golden files after an intended change.

use std::path::PathBuf;
use vesper_nexus::guests::{BLOB_PLUGIN, scenario};
use vesper_nexus::wit_gen::{MAX_WIT_BYTES, WitGenError, generate};
#[cfg(not(target_arch = "wasm32"))]
use vesper_nexus::wit_gen::{
    WIT_COLLISION, WIT_PARSE, WIT_TOO_LARGE, WIT_UNSUPPORTED, WIT_WORLD, WitBindings, wit_rust,
    wit_vesper,
};
use vesper_nexus::{NexusConfig, NexusEngine, PLUGIN_WIT, PluginError, TenantId, WitHandle};

const KV_WIT: &str = include_str!("wit/kv.wit");
const HANDLES_WIT: &str = include_str!("wit/handles.wit");

#[cfg(not(target_arch = "wasm32"))]
fn compare_port(wit: &str, world: &str, expected: &WitBindings) {
    let actual = wit_vesper(wit.as_bytes(), world).unwrap();
    assert_eq!(std::str::from_utf8(&actual).unwrap(), expected.vesper);
    let actual = wit_rust(wit.as_bytes(), world).unwrap();
    assert_eq!(std::str::from_utf8(&actual).unwrap(), expected.rust);
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

fn check_golden(name: &str, actual: &str) {
    let path = golden(name);
    if std::env::var_os("VESPER_BLESS").is_some() {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    assert!(
        expected == actual,
        "{name} differs from the generator output; rerun with VESPER_BLESS=1 if intended.\n\
         --- generated ---\n{actual}"
    );
}

#[test]
fn plugin_world_matches_golden() {
    let b = generate(PLUGIN_WIT, Some("plugin")).unwrap();
    assert_eq!(b.world, "vesper:nexus/plugin@0.1.0");
    check_golden("plugin.ves", &b.vesper);
    check_golden("plugin_bindings.rs", &b.rust);
    // The package has one world, so `None` selects the same one.
    assert_eq!(generate(PLUGIN_WIT, None).unwrap(), b);
    #[cfg(not(target_arch = "wasm32"))]
    {
        compare_port(PLUGIN_WIT, "plugin", &b);
        compare_port(PLUGIN_WIT, "", &b);
    }
}

#[test]
fn kv_world_matches_golden() {
    let b = generate(KV_WIT, Some("plugin-kv")).unwrap();
    assert_eq!(b.world, "vesper:kv/plugin-kv@0.2.0");
    check_golden("kv.ves", &b.vesper);
    check_golden("kv_bindings.rs", &b.rust);
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(KV_WIT, "plugin-kv", &b);
}

/// Exports that pass imported resources; the bindings are compiled below.
#[test]
fn handles_world_matches_golden() {
    let b = generate(HANDLES_WIT, None).unwrap();
    check_golden("handles.ves", &b.vesper);
    check_golden("handles_bindings.rs", &b.rust);
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(HANDLES_WIT, "", &b);
    assert!(b.vesper.contains("linear struct Pair"));
    assert!(
        b.vesper
            .contains("fn swap(in self, sink b: Blob) -> Blob eff [Host];")
    );
    assert!(
        b.vesper
            .contains("fn inspect(in self, in b: Blob) -> u32 eff [Host];")
    );
}

#[test]
fn generation_is_deterministic() {
    for _ in 0..3 {
        assert_eq!(
            generate(KV_WIT, None).unwrap(),
            generate(KV_WIT, None).unwrap()
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn both_port_outputs_match_for_selected_worlds_and_nested_signatures() {
    let package = r#"
        package acme /* normalized */ : widgets@1.2.3;
        interface inventory {
            /** Count of units in stock. */
            record count { sku-code: string, units: s16 }
            // Start a new cursor.
            resource cursor {
                constructor();
                /// A nested status and one-element tuple.
                next: func() -> result<option<tuple<count>>, u16>;
            }
            notify: func();
        }
        interface number {
            enum size { tiny, huge }
            type detail = option<tuple<size, u64>>;
        }
        /// Import types only.
        world first {
            import number;
            export ping: func() -> result;
        }
        /// Import a resource and pass it through root exports.
        world second {
            import inventory;
            use inventory.{cursor, count};
            export inspect: func(a: borrow<cursor>) -> tuple<count, option<cursor>>;
            export consume: func(value: own<cursor>);
        }
        world empty {}
        world alias {
            use number.{detail as info};
            export explain: func(i: info) -> info;
        }
    "#;
    for name in [
        "first",
        "second",
        "empty",
        "alias",
        "acme:widgets/first",
        "acme:widgets/second@1.2.3",
    ] {
        let expected = generate(package, Some(name)).unwrap();
        compare_port(package, name, &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_includes_preserve_binding_names_and_order() {
    let source = r#"
        package acme:tools@2.0.1;
        interface trace { note: func(message: string); }
        interface state { resource cursor; }
        world combined {
            include layer with { run as execute, poll as check, }
            import trace;
            export version: func() -> u32;
            include extras;
        }
        world layer {
            include base;
            import poll: func(value: u32) -> bool;
        }
        world base {
            import trace;
            import state;
            use state.{cursor};
            /// Run one cursor step.
            export run: func(input: borrow<cursor>) -> option<u64>;
        }
        world extras { export reset: func(); }
    "#;
    for name in ["base", "layer", "combined", "acme:tools/combined@2.0.1"] {
        let expected = generate(source, Some(name)).unwrap();
        compare_port(source, name, &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_include_rejects_cycles_unknown_targets_and_collisions() {
    const WORLD: &str = "w";
    for body in [
        "world w { include w; }",
        "world w { include other; } world other { include w; }",
        "world w { include unknown; }",
        "world w { include source; } interface source {}",
        "world w { include source with { missing as a } } world source { export f: func(); }",
        "world w { include source; export f: func(); } world source { export f: func(); }",
        "world w { include source with { f as g } export g: func(); } world source { export f: func(); }",
    ] {
        let source = format!("package acme:tools; {body}");
        assert!(generate(&source, Some(WORLD)).is_err(), "{body}");
        assert!(wit_vesper(source.as_bytes(), WORLD).is_err(), "{body}");
        assert!(wit_rust(source.as_bytes(), WORLD).is_err(), "{body}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_include_limits_apply_after_expansion() {
    use std::fmt::Write;

    const SCOPES: usize = 256;
    const TARGET: &str = "w0";
    // With a fresh export at each level, 91 worlds expand to 4,186
    // entries despite the source having fewer than 200 declarations.
    const EXPANDING: usize = 91;
    let chain = |count: usize, incremental: bool| {
        let mut source = String::from("package acme:tools;\n");
        for i in 0..count {
            write!(source, "world w{i} {{ ").unwrap();
            if i + 1 < count {
                write!(source, "include w{}; ", i + 1).unwrap();
            }
            if incremental || i + 1 == count {
                write!(source, "export step{i}: func(); ").unwrap();
            }
            source.push_str("}\n");
        }
        source
    };
    let full = chain(SCOPES, false);
    compare_port(&full, TARGET, &generate(&full, Some(TARGET)).unwrap());
    let large = chain(EXPANDING, true);
    generate(&large, Some(TARGET)).unwrap();
    for emit in [wit_vesper, wit_rust] {
        assert_eq!(emit(large.as_bytes(), TARGET), Err(WIT_TOO_LARGE));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_reader_enforces_its_source_and_depth_limits() {
    let nested = format!(
        "package a:b; world w {{ export f: func(x: {}u8{}); }}",
        "option<".repeat(64),
        ">".repeat(64)
    );
    let at_limit = "package a:b; world w {}";
    let source = at_limit.to_owned() + &" ".repeat(MAX_WIT_BYTES - at_limit.len());
    compare_port(&source, "", &generate(&source, None).unwrap());
    for emit in [wit_vesper, wit_rust] {
        assert_eq!(emit(nested.as_bytes(), ""), Err(WIT_TOO_LARGE));
        assert_eq!(emit(b"package a:b; world w {} // \xff", ""), Err(WIT_PARSE));
        assert_eq!(emit(b"package a:b; world w {} /*", ""), Err(WIT_PARSE));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "ABBA complete host and guest binding generation, run with --ignored --nocapture"]
fn abba_wit_bindings() {
    use std::hint::black_box;
    use std::time::Instant;

    const ROUNDS: usize = 7;
    const SAMPLES: usize = 16;
    const SOURCES: [&str; 3] = [PLUGIN_WIT, KV_WIT, HANDLES_WIT];
    let reference = || {
        let start = Instant::now();
        for _ in 0..SAMPLES {
            for source in SOURCES {
                black_box(generate(black_box(source), None).unwrap());
            }
        }
        start.elapsed()
    };
    let port = || {
        let start = Instant::now();
        for _ in 0..SAMPLES {
            for source in SOURCES {
                let input = black_box(source.as_bytes());
                black_box(wit_vesper(input, "").unwrap());
                black_box(wit_rust(input, "").unwrap());
            }
        }
        start.elapsed()
    };
    for source in SOURCES {
        compare_port(source, "", &generate(source, None).unwrap());
    }
    let mut ratios = Vec::with_capacity(ROUNDS);
    for _ in 0..ROUNDS {
        let first = port();
        let rust = reference() + reference();
        let vesper = first + port();
        ratios.push(vesper.as_secs_f64() / rust.as_secs_f64());
    }
    ratios.sort_by(f64::total_cmp);
    println!(
        "abba_wit_bindings median={:.3}x range=[{:.3}, {:.3}]",
        ratios[ROUNDS / 2],
        ratios[0],
        ratios[ROUNDS - 1]
    );
}

/// The generated Vesper is one linear `Host` effect, one linear handle
/// struct and one `Plugin` trait. The goldens above are tracked `.ves` files,
/// so CI's `vesper fmt --check` and checker runs cover that the output parses
/// and is in canonical form without linking a Rust parser (#7776).
#[test]
fn vesper_output_has_the_capability_shape() {
    let b = generate(PLUGIN_WIT, None).unwrap();
    let text = b.vesper.as_str();
    assert_eq!(text.matches("linear effect ").count(), 1);
    assert!(text.contains("linear effect Host {\n"));
    let effect = text.split("linear effect Host {\n").nth(1).unwrap();
    let effect = effect.split("\n}\n").next().unwrap();
    let operations: Vec<&str> = effect
        .lines()
        .filter_map(|line| line.trim().strip_prefix("fn "))
        .filter_map(|rest| rest.split('(').next())
        .collect();
    assert_eq!(
        operations,
        [
            "blob_new",
            "blob_tag",
            "blob_lend",
            "blob_raw",
            "unlend",
            "consume",
            "peek_raw",
            "blob_drop"
        ]
    );
    assert_eq!(text.matches("linear struct ").count(), 1);
    assert!(text.contains("linear struct Blob {"));
    assert_eq!(text.matches("\ntrait ").count(), 1);
    assert!(text.contains("\ntrait Plugin {\n    fn run(in self,"));
}

// ---------------------------------------------------------------------------
// The generated Rust bindings, compiled and run against a real component.
// ---------------------------------------------------------------------------

#[allow(dead_code)]
mod plugin_bindings {
    include!("golden/plugin_bindings.rs");
}

#[allow(dead_code)]
mod kv_bindings {
    include!("golden/kv_bindings.rs");
}

#[allow(dead_code)]
mod handles_bindings {
    include!("golden/handles_bindings.rs");
}

/// The root-level export signatures name the resource type by full path.
#[allow(dead_code)]
fn handles_exports_have_resource_types(e: &handles_bindings::Exports) {
    let _: &wasmtime::component::TypedFunc<
        (Resource<handles_bindings::host::Blob>,),
        (Resource<handles_bindings::host::Blob>,),
    > = &e.swap;
    let _: &wasmtime::component::TypedFunc<
        (handles_bindings::host::Pair,),
        (Option<Resource<handles_bindings::host::Blob>>,),
    > = &e.unpack;
}

use plugin_bindings::host;
use vesper_nexus::table::WitResourceTable;
use wasmtime::component::{Component, Linker, Resource};
use wasmtime::{Engine, Store};

/// A host written only against the generated `Host` trait, backed by the
/// Nexus generational table (raw handle API).
struct TraitHost {
    tenant: TenantId,
    blobs: WitResourceTable<u32>,
    lends: WitResourceTable<WitHandle>,
    drops: u32,
}

#[derive(Debug)]
struct HostRejected(vesper_nexus::WitTableError);
impl std::fmt::Display for HostRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}
impl std::error::Error for HostRejected {}

fn reject(e: vesper_nexus::WitTableError) -> wasmtime::Error {
    wasmtime::Error::new(HostRejected(e))
}

impl TraitHost {
    fn handle(&self, rep: u32) -> wasmtime::Result<WitHandle> {
        let generation = self.blobs.slot_state(rep).map_or(0, |s| s.generation);
        let h = WitHandle {
            idx: rep,
            generation,
        };
        self.blobs.lookup(self.tenant, h).map_err(reject)?;
        Ok(h)
    }
}

impl host::Host for TraitHost {
    fn blob_new(&mut self, tag: u32) -> wasmtime::Result<Resource<host::Blob>> {
        let own = self
            .blobs
            .insert_own(self.tenant, tag)
            .map_err(|(_, e)| reject(e))?;
        Ok(Resource::new_own(self.blobs.lower_to_guest(own).idx))
    }
    fn blob_tag(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<u32> {
        let h = self.handle(blob.rep())?;
        let lend = self.blobs.begin_borrow(self.tenant, h).map_err(reject)?;
        let tag = *self.blobs.get(&lend).map_err(reject)?;
        self.blobs.end_borrow(lend).map_err(|(_, e)| reject(e))?;
        Ok(tag)
    }
    fn blob_lend(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<u64> {
        let h = self.handle(blob.rep())?;
        self.blobs
            .begin_borrow_raw(self.tenant, h)
            .map_err(reject)?;
        let ticket = self
            .lends
            .insert_own(self.tenant, h)
            .map_err(|(_, e)| reject(e))?;
        Ok(self.lends.lower_to_guest(ticket).to_bits())
    }
    fn blob_raw(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<u64> {
        Ok(self.handle(blob.rep())?.to_bits())
    }
    fn unlend(&mut self, ticket: u64) -> wasmtime::Result<bool> {
        let Ok(h) = self
            .lends
            .drop_own_raw(self.tenant, WitHandle::from_bits(ticket))
        else {
            return Ok(false);
        };
        Ok(self.blobs.end_borrow_raw(self.tenant, h).is_ok())
    }
    fn consume(&mut self, b: Resource<host::Blob>) -> wasmtime::Result<u32> {
        let h = self.handle(b.rep())?;
        self.blobs.drop_own_raw(self.tenant, h).map_err(reject)
    }
    fn peek_raw(&mut self, raw: u64) -> wasmtime::Result<i32> {
        Ok(self
            .blobs
            .lookup(self.tenant, WitHandle::from_bits(raw))
            .map_or(-1, |t| *t as i32))
    }
    fn blob_drop(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<()> {
        self.drops += 1;
        let h = self.handle(blob.rep())?;
        self.blobs
            .drop_own_raw(self.tenant, h)
            .map(drop)
            .map_err(reject)
    }
}

fn run_with_generated_bindings(scenario: u32, arg: u64) -> (Result<i64, String>, TraitHost) {
    let engine = Engine::default();
    let mut linker: Linker<TraitHost> = Linker::new(&engine);
    host::add_to_linker(&mut linker, |s| s as &mut dyn host::Host).unwrap();
    let component = Component::new(&engine, BLOB_PLUGIN).unwrap();
    let mut store = Store::new(
        &engine,
        TraitHost {
            tenant: 1,
            blobs: WitResourceTable::with_capacity(16),
            lends: WitResourceTable::with_capacity(16),
            drops: 0,
        },
    );
    let instance = linker.instantiate(&mut store, &component).unwrap();
    let exports = plugin_bindings::Exports::new(&mut store, &instance).unwrap();
    let r = exports
        .run
        .call(&mut store, (scenario, arg))
        .map(|(v,)| v)
        .map_err(|e| format!("{e:?}"));
    (r, store.into_data())
}

fn run_with_nexus_engine(scenario: u32, arg: u64) -> Result<i64, PluginError> {
    let mut e = NexusEngine::new(NexusConfig::default()).unwrap();
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    let mut inst = e.instantiate_with_fuel(&c, 1, 10_000_000).unwrap();
    let r = e.call_run(&mut inst, scenario, arg);
    e.destroy_instance(inst);
    r
}

#[test]
fn generated_bindings_drive_the_blob_component_like_the_hand_written_host() {
    for (s, arg) in [
        (scenario::HAPPY, 0),
        (scenario::LEND_UNLEND_DROP, 0),
        (scenario::PEEK_RAW, 0),
        (scenario::PEEK_RAW, u64::MAX),
        (scenario::UNLEND, 12345),
        (scenario::SPIN, 300),
    ] {
        let (generated, _) = run_with_generated_bindings(s, arg);
        let hand = run_with_nexus_engine(s, arg);
        assert_eq!(generated.as_ref().ok(), hand.as_ref().ok(), "scenario {s}");
        assert!(generated.is_ok(), "scenario {s}: {generated:?}");
    }
    let (r, host) = run_with_generated_bindings(scenario::HAPPY, 0);
    assert_eq!(r, Ok(7007));
    assert_eq!(host.blobs.live_count(), 0);
    // A guest-held own leaks into the table; its raw integer resolves.
    let (r, host) = run_with_generated_bindings(scenario::LEAK_RAW, 42);
    let raw = r.unwrap() as u64;
    assert_eq!(host.blobs.lookup(1, WitHandle::from_bits(raw)), Ok(&42));
    // resource.drop reaches the generated destructor binding.
    let (r, host) = run_with_generated_bindings(scenario::LEND_UNLEND_DROP, 0);
    assert_eq!((r, host.drops), (Ok(1), 1));
}

#[test]
fn generated_bindings_trap_where_the_hand_written_host_traps() {
    for s in [
        scenario::DROP_WHILE_LENT,
        scenario::DOUBLE_DROP,
        scenario::USE_AFTER_MOVE,
        scenario::BORROW_AFTER_DROP,
    ] {
        let (generated, _) = run_with_generated_bindings(s, 0);
        let hand = run_with_nexus_engine(s, 0);
        assert!(generated.is_err(), "scenario {s}: {generated:?}");
        assert!(hand.is_err(), "scenario {s}: {hand:?}");
    }
    // Dropping while lent is the Nexus table's rejection, surfaced through
    // the generated destructor.
    let (r, host) = run_with_generated_bindings(scenario::DROP_WHILE_LENT, 0);
    assert!(r.unwrap_err().contains("ResourceHasActiveBorrows"));
    assert_eq!(host.blobs.live_count(), 1);
}

#[test]
fn generated_exports_reject_a_component_of_another_world() {
    let engine = Engine::default();
    let mut linker: Linker<TraitHost> = Linker::new(&engine);
    host::add_to_linker(&mut linker, |s| s as &mut dyn host::Host).unwrap();
    let component = Component::new(&engine, BLOB_PLUGIN).unwrap();
    let mut store = Store::new(
        &engine,
        TraitHost {
            tenant: 1,
            blobs: WitResourceTable::with_capacity(4),
            lends: WitResourceTable::with_capacity(4),
            drops: 0,
        },
    );
    let instance = linker.instantiate(&mut store, &component).unwrap();
    let err = kv_bindings::Exports::new(&mut store, &instance)
        .err()
        .expect("the blob plugin does not export the kv world");
    assert!(format!("{err:?}").contains("missing export vesper:kv/tuning"));
}

// The kv world's records, enums and variants round-trip through a component
// that uses the generated derives on both sides of the boundary.

/// Implements part of `world plugin-kv`: `tuning#set-level` returns the
/// host's `floor(l)`, and `run(seed)` logs "kv" then returns
/// `ok(seed * 10 + floor(high))`, or `err(fault::denied)` for seed 0.
const KV_GUEST: &str = r#"
(component
  (type $level (enum "low" "high"))
  (type $fault (variant (case "missing" u64) (case "denied") (case "quota" u32)))
  (import "vesper:kv/store@0.2.0" (instance $store
    (export "level" (type $l (eq $level)))
    (export "floor" (func (param "l" $l) (result $l)))
  ))
  (import "log" (func $log (param "msg" string)))
  (core module $mem (memory (export "mem") 1))
  (core instance $mi (instantiate $mem))
  (alias core export $mi "mem" (core memory $memory))
  (core func $floor (canon lower (func $store "floor")))
  (core func $log (canon lower (func $log) (memory $memory)))
  (core module $m
    (import "h" "floor" (func $floor (param i32) (result i32)))
    (import "h" "log" (func $log (param i32 i32)))
    (import "h" "mem" (memory 1))
    (data (i32.const 64) "kv")
    (func (export "set-level") (param $l i32) (result i32)
      (call $floor (local.get $l)))
    (func (export "run") (param $seed i64) (result i32)
      (call $log (i32.const 64) (i32.const 2))
      (if (i64.eqz (local.get $seed)) (then
        ;; result::err at 0, fault::denied at 8
        (i32.store8 (i32.const 0) (i32.const 1))
        (i32.store8 (i32.const 8) (i32.const 1))
        (return (i32.const 0))))
      (i32.store8 (i32.const 0) (i32.const 0))
      (i64.store (i32.const 8)
        (i64.add (i64.mul (local.get $seed) (i64.const 10))
                 (i64.extend_i32_u (call $floor (i32.const 1)))))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "h" (instance
    (export "floor" (func $floor))
    (export "log" (func $log))
    (export "mem" (memory $memory))))))
  (func $set (param "l" $level) (result $level)
    (canon lift (core func $i "set-level")))
  ;; An exported interface's functions must use the instance's own exported
  ;; types, so the instance is built by a nested component, as
  ;; wit-component does.
  (component $tuning_shim
    (type $lv (enum "low" "high"))
    (import "import-type-level" (type $li (eq $lv)))
    (import "import-func-set-level" (func $f (param "l" $li) (result $li)))
    (export $le "level" (type $li))
    (export "set-level" (func $f) (func (param "l" $le) (result $le))))
  (instance $tuning (instantiate $tuning_shim
    (with "import-func-set-level" (func $set))
    (with "import-type-level" (type $level))))
  (export "vesper:kv/tuning@0.2.0" (instance $tuning))
  (export $fault_e "fault" (type $fault))
  (func (export "run") (param "seed" u64) (result (result u64 (error $fault_e)))
    (canon lift (core func $i "run") (memory $memory)))
)
"#;

#[cfg(not(target_arch = "wasm32"))]
fn kv_store_component() -> String {
    let source = KV_GUEST
        .replace(
            r#"(export "floor" (func (param "l" $l) (result $l)))"#,
            r#"(export "floor" (func (param "l" $l) (result $l)))
    (export "fault" (type $err (eq $fault)))
    (type $record (record (field "key" u64) (field "value" u64) (field "level" $l) (field "type" u32)))
    (export "entry" (type $entry (eq $record)))
    (export "get" (func (param "key" u64) (result (result $entry (error $err)))))
    (export "put" (func (param "e" $entry) (result (result (error $err)))))
    (export "span" (func (param "lo" u64) (param "hi" u64) (result (tuple u64 u64))))
    (export "rename" (func (param "old" string) (param "new" string) (result bool)))"#,
        )
        .replace(
            "(core module $m\n",
            r#"(core func $get (canon lower (func $store "get") (memory $memory)))
  (core func $put (canon lower (func $store "put") (memory $memory)))
  (core func $span (canon lower (func $store "span") (memory $memory)))
  (core func $rename (canon lower (func $store "rename") (memory $memory)))
  (core module $m
    (import "h" "get" (func $get (param i64 i32)))
    (import "h" "put" (func $put (param i64 i64 i32 i32 i32)))
    (import "h" "span" (func $span (param i64 i64 i32)))
    (import "h" "rename" (func $rename (param i32 i32 i32 i32) (result i32)))
"#,
        )
        .replace(
            r#"(export "log" (func $log))"#,
            r#"(export "log" (func $log))
    (export "get" (func $get)) (export "put" (func $put))
    (export "span" (func $span)) (export "rename" (func $rename))"#,
        );
    let (prefix, rest) = source
        .split_once("(if (i64.eqz (local.get $seed))")
        .unwrap();
    let (_, suffix) = rest.split_once("(core instance $i").unwrap();
    format!(
        r#"{prefix}(call $get (local.get $seed) (i32.const 0))
      (call $put (local.get $seed) (i64.const 9) (i32.const 1) (i32.const 5) (i32.const 32))
      (call $span (local.get $seed) (i64.const -1) (i32.const 72))
      (if (call $rename (i32.const 64) (i32.const 2) (i32.const 65) (i32.const 1))
        (then unreachable))
      (if (i64.eq (local.get $seed) (i64.const -1))
        (then
          (i32.store8 (i32.const 0) (i32.const 0))
          (i64.store (i32.const 8) (i64.add (i64.load (i32.const 72)) (i64.load (i32.const 80))))
          (return (i32.const 0))))
      ;; Return a put error for key zero or exhausted capacity.
      (if (i32.load8_u (i32.const 32)) (then
        (if (i32.or (i64.eqz (local.get $seed)) (i32.eq (i32.load8_u (i32.const 40)) (i32.const 2)))
          (then (return (i32.const 32))))))
      ;; Return a get error directly. Otherwise verify all fields of the entry.
      (if (i32.load8_u (i32.const 0)) (then (return (i32.const 0))))
      (if (i64.ne (i64.load (i32.const 8)) (local.get $seed)) (then unreachable))
      (if (i32.ne (i32.load8_u (i32.const 24)) (i32.const 1)) (then unreachable))
      (if (i32.ne (i32.load (i32.const 28)) (i32.const 5)) (then unreachable))
      (i64.store (i32.const 8) (i64.load (i32.const 16)))
      (i32.const 0)))
  (core instance $i{suffix}"#
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn kv_cursor_component() -> String {
    let source = kv_store_component()
        .replace(
            r#"(export "entry" (type $entry (eq $record)))"#,
            r#"(export "entry" (type $entry (eq $record)))
    (export "cursor" (type $cursor (sub resource)))
    (export "[constructor]cursor" (func (param "start" u64) (result (own $cursor))))
    (export "[method]cursor.next" (func (param "self" (borrow $cursor)) (result (option $entry))))
    (export "[static]cursor.skip" (func (param "c" (own $cursor)) (param "n" u32) (result (own $cursor))))"#,
        )
        .replace(
            "(core module $m\n",
            r#"(alias export $store "cursor" (type $cursor))
  (core func $new (canon lower (func $store "[constructor]cursor")))
  (core func $next (canon lower (func $store "[method]cursor.next") (memory $memory)))
  (core func $skip (canon lower (func $store "[static]cursor.skip")))
  (core func $drop (canon resource.drop $cursor))
  (core module $m
    (import "h" "new" (func $new (param i64) (result i32)))
    (import "h" "next" (func $next (param i32 i32)))
    (import "h" "skip" (func $skip (param i32 i32) (result i32)))
    (import "h" "drop" (func $drop (param i32)))
"#,
        )
        .replace(
            r#"(export "log" (func $log))"#,
            r#"(export "log" (func $log))
    (export "new" (func $new)) (export "next" (func $next))
    (export "skip" (func $skip)) (export "drop" (func $drop))"#,
        );
    let (prefix, rest) = source.split_once("(call $log").unwrap();
    let (_, suffix) = rest.split_once("(core instance $i").unwrap();
    format!(
        r#"{prefix}(local $c i32)
      (call $put (local.get $seed) (i64.const 9) (i32.const 1) (i32.const 5) (i32.const 32))
      (local.set $c (call $new (i64.const 0)))
      (local.set $c (call $skip (local.get $c) (i32.const 1)))
      (call $next (local.get $c) (i32.const 0))
      (call $drop (local.get $c))
      (if (i32.eqz (i32.load8_u (i32.const 0)))
        (then (i64.store (i32.const 8) (i64.const 0))))
      (i32.store8 (i32.const 0) (i32.const 0))
      (i32.const 0)))
  (core instance $i{suffix}"#
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_cursor_ownership_and_iteration_match_wasmtime() {
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_kv_capacity, wasm_open_kv};
    const CAPACITY: u32 = 8;
    let fixture = kv_cursor_component();
    for (start, skip) in [(0, 1), (0, 0), (7, 2), (u64::MAX, 0), (0, u32::MAX)] {
        let source = fixture
            .replace("$new (i64.const 0)", &format!("$new (i64.const {start})"))
            .replace(
                "$skip (local.get $c) (i32.const 1)",
                &format!("$skip (local.get $c) (i32.const {skip})"),
            );
        let (mut store, exports) = kv_instance(&source);
        store.data_mut().capacity = CAPACITY;
        let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
        wasm_kv_capacity(&mut guest, CAPACITY.into()).unwrap();
        for key in [9, 3, 5, u64::MAX, 7, 8, 1, 3] {
            store.set_fuel(KV_BUDGET).unwrap();
            let (expected,) = exports.run.call(&mut store, (key,)).unwrap();
            let actual = wasm_call_kv(&mut guest, "run", &[key], KV_BUDGET, 0, 0, &mut []);
            assert_eq!(actual.status, OK);
            assert!(!actual.failed.get());
            assert_eq!(
                actual.value,
                expected.unwrap(),
                "start={start} skip={skip} key={key}"
            );
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert!(store.data().positions.is_empty());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_cursor_position_survives_calls_and_interleaved_writes() {
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_kv_capacity, wasm_open_kv};
    const CAPACITY: u32 = 8;
    let source = kv_cursor_component()
        .replace("(local $c i32)", "")
        .replace("(func (export \"set-level\")", "(global $c (mut i32) (i32.const 0)) (func (export \"set-level\")")
        .replace("(local.set $c (call $new (i64.const 0)))", "(if (i32.eqz (global.get $c)) (then (global.set $c (call $new (i64.const 0)))))")
        .replace("(local.set $c (call $skip (local.get $c) (i32.const 1)))", "")
        .replace("(call $drop (local.get $c))", "(if (i64.eqz (local.get $seed)) (then (call $drop (global.get $c)) (global.set $c (i32.const 0))))")
        .replace("(local.get $c)", "(global.get $c)");
    let (mut store, exports) = kv_instance(&source);
    store.data_mut().capacity = CAPACITY;
    let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
    wasm_kv_capacity(&mut guest, CAPACITY.into()).unwrap();
    for key in [3, 5, 7, u64::MAX, 1, 0, 8, 0] {
        store.set_fuel(KV_BUDGET).unwrap();
        let (expected,) = exports.run.call(&mut store, (key,)).unwrap();
        let actual = wasm_call_kv(&mut guest, "run", &[key], KV_BUDGET, 0, 0, &mut []);
        assert_eq!(actual.status, OK);
        assert!(!actual.failed.get());
        assert_eq!(actual.value, expected.unwrap());
        assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
    }
    assert!(store.data().positions.is_empty());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_cursor_use_after_drop_traps_in_both_engines() {
    use vesper_nexus::interpreter::{POISONED, RESOURCE, wasm_call_kv, wasm_open_kv};
    const DROP: &str = "(call $drop (local.get $c))";
    for invalid in [DROP, "(call $next (local.get $c) (i32.const 0))"] {
        let source = kv_cursor_component().replace(DROP, &format!("{DROP} {invalid}"));
        let (mut store, exports) = kv_instance(&source);
        let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
        for expected in [RESOURCE, POISONED] {
            assert!(exports.run.call(&mut store, (1,)).is_err());
            let actual = wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut []);
            assert_eq!(actual.status, expected);
        }
    }
}

#[derive(Default)]
struct KvHost {
    next_cursor: u32,
    positions: std::collections::BTreeMap<u32, Option<u64>>,
    capacity: u32,
    entries: std::collections::BTreeMap<u64, kv_bindings::types::Entry>,
    logged: Vec<String>,
    floors: u32,
}
impl kv_bindings::plugin_kv::Host for KvHost {
    fn log(&mut self, msg: String) -> wasmtime::Result<()> {
        self.logged.push(msg);
        Ok(())
    }
}
impl kv_bindings::store::Host for KvHost {
    fn cursor_new(&mut self, start: u64) -> wasmtime::Result<Resource<kv_bindings::store::Cursor>> {
        self.next_cursor += 1;
        self.positions.insert(self.next_cursor, Some(start));
        Ok(Resource::new_own(self.next_cursor))
    }
    fn cursor_next(
        &mut self,
        cursor: Resource<kv_bindings::store::Cursor>,
    ) -> wasmtime::Result<Option<kv_bindings::types::Entry>> {
        let position = self.positions.get_mut(&cursor.rep()).unwrap();
        let entry =
            position.and_then(|key| self.entries.range(key..).next().map(|(_, &entry)| entry));
        *position = entry.and_then(|e| e.key.checked_add(1));
        Ok(entry)
    }
    fn cursor_skip(
        &mut self,
        cursor: Resource<kv_bindings::store::Cursor>,
        count: u32,
    ) -> wasmtime::Result<Resource<kv_bindings::store::Cursor>> {
        for _ in 0..count {
            if self
                .cursor_next(Resource::new_borrow(cursor.rep()))?
                .is_none()
            {
                break;
            }
        }
        Ok(cursor)
    }
    fn get(
        &mut self,
        key: u64,
    ) -> wasmtime::Result<Result<kv_bindings::types::Entry, kv_bindings::types::Fault>> {
        Ok(self
            .entries
            .get(&key)
            .copied()
            .ok_or(kv_bindings::types::Fault::Missing(key)))
    }
    fn put(
        &mut self,
        entry: kv_bindings::types::Entry,
    ) -> wasmtime::Result<Result<(), kv_bindings::types::Fault>> {
        use kv_bindings::types::Fault;
        if self.capacity == 0 {
            return Ok(Err(Fault::Denied));
        }
        if self.entries.len() == self.capacity as usize && !self.entries.contains_key(&entry.key) {
            return Ok(Err(Fault::Quota(self.capacity)));
        }
        self.entries.insert(entry.key, entry);
        Ok(Ok(()))
    }
    fn span(&mut self, lo: u64, hi: u64) -> wasmtime::Result<(u64, u64)> {
        Ok((lo, hi))
    }
    fn rename(&mut self, _: String, _: String) -> wasmtime::Result<bool> {
        Ok(false)
    }
    fn floor(
        &mut self,
        l: kv_bindings::types::Level,
    ) -> wasmtime::Result<kv_bindings::types::Level> {
        self.floors += 1;
        // The host floors every level to `low`, except it echoes `low`.
        Ok(match l {
            kv_bindings::types::Level::High => kv_bindings::types::Level::Low,
            kv_bindings::types::Level::Low => kv_bindings::types::Level::Low,
        })
    }
    fn cursor_drop(
        &mut self,
        cursor: Resource<kv_bindings::store::Cursor>,
    ) -> wasmtime::Result<()> {
        assert!(self.positions.remove(&cursor.rep()).is_some());
        Ok(())
    }
}

const KV_BUDGET: u64 = 50_000;

fn kv_instance(source: &str) -> (Store<KvHost>, kv_bindings::Exports) {
    let engine = Engine::new(wasmtime::Config::new().consume_fuel(true)).unwrap();
    let mut linker: Linker<KvHost> = Linker::new(&engine);
    kv_bindings::store::add_to_linker(&mut linker, |s| s as &mut dyn kv_bindings::store::Host)
        .unwrap();
    kv_bindings::plugin_kv::add_to_linker(&mut linker, |s| {
        s as &mut dyn kv_bindings::plugin_kv::Host
    })
    .unwrap();
    let component = Component::new(&engine, source).unwrap();
    let mut store = Store::new(&engine, KvHost::default());
    store.set_fuel(KV_BUDGET).unwrap();
    let instance = linker.instantiate(&mut store, &component).unwrap();
    let exports = kv_bindings::Exports::new(&mut store, &instance).unwrap();
    (store, exports)
}

#[test]
fn generated_kv_bindings_round_trip_enums_variants_and_strings() {
    use kv_bindings::types::{Fault, Level};
    let (mut store, exports) = kv_instance(KV_GUEST);
    // Compare only calls. Wasmtime also meters instantiation separately.
    store.set_fuel(KV_BUDGET).unwrap();
    let (r,) = exports.run.call(&mut store, (4,)).unwrap();
    assert_eq!(r, Ok(40));
    let (r,) = exports.run.call(&mut store, (0,)).unwrap();
    assert_eq!(r, Err(Fault::Denied));
    let (l,) = exports
        .tuning_set_level
        .call(&mut store, (Level::High,))
        .unwrap();
    assert_eq!(l, Level::Low);
    assert_eq!(
        store.data().logged,
        vec!["kv".to_string(), "kv".to_string()]
    );
    assert_eq!(store.data().floors, 2);

    #[cfg(not(target_arch = "wasm32"))]
    {
        use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_open_kv, wasm_start_kv};
        const DENIED: u64 = 1;
        let bytes = wat::parse_str(KV_GUEST).unwrap();
        let mut messages = [0; 16];
        let mut guest = wasm_open_kv(&bytes).unwrap();
        let start = wasm_start_kv(&mut guest, KV_BUDGET, 0, 0, &mut messages);
        assert_eq!((start.status, start.consumed, start.logs), (OK, 0, 0));
        let mut logged = Vec::new();
        let mut floors = 0;
        let mut consumed = 0;
        for (name, input, expected, fault) in [
            ("run", 4, 40, None),
            ("run", 0, 0, Some(DENIED)),
            ("set-level", 1, 0, None),
        ] {
            let actual = wasm_call_kv(&mut guest, name, &[input], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(actual.status, OK, "{name} {actual:?}");
            assert_eq!(actual.value, expected);
            assert_eq!(actual.failed.get().then_some(actual.fault), fault);
            consumed += actual.consumed;
            floors += actual.floors;
            if actual.logs > 0 {
                assert_eq!(actual.logs, 1);
                logged.push(
                    std::str::from_utf8(&messages[..actual.written as usize])
                        .unwrap()
                        .to_owned(),
                );
            }
        }
        assert_eq!(logged, store.data().logged);
        assert_eq!(floors, u64::from(store.data().floors));
        assert_eq!(consumed, KV_BUDGET - store.get_fuel().unwrap());
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_store_record_tuple_and_string_imports_match_wasmtime() {
    use kv_bindings::types::Fault;
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_kv_capacity, wasm_open_kv};
    const MISSING: u64 = 0;
    const DENIED: u64 = 1;
    const QUOTA: u64 = 2;
    let source = kv_store_component();
    let bytes = wat::parse_str(&source).unwrap();
    for capacity in [0, 1, 2] {
        let (mut store, exports) = kv_instance(&source);
        store.data_mut().capacity = capacity;
        let mut guest = wasm_open_kv(&bytes).unwrap();
        assert!(wasm_kv_capacity(&mut guest, u64::MAX).is_err());
        wasm_kv_capacity(&mut guest, capacity.into()).unwrap();
        let mut messages = [0; 2];
        for key in [1, 1, 0, 2, 0, u64::MAX, 1] {
            store.set_fuel(KV_BUDGET).unwrap();
            let (expected,) = exports.run.call(&mut store, (key,)).unwrap();
            let actual = wasm_call_kv(&mut guest, "run", &[key], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(actual.status, OK, "{actual:?}");
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert_eq!(&messages, b"kv");
            let result = if actual.failed.get() {
                Err(match actual.fault {
                    MISSING => Fault::Missing(actual.value),
                    DENIED => Fault::Denied,
                    QUOTA => Fault::Quota(actual.value.try_into().unwrap()),
                    other => panic!("unexpected fault {other}"),
                })
            } else {
                Ok(actual.value)
            };
            assert_eq!(result, expected, "key {key}, capacity {capacity}");
            assert!(wasm_kv_capacity(&mut guest, 0).is_err());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_store_imports_check_signatures_and_result_memory() {
    use vesper_nexus::interpreter::{BOUNDS, INVALID, POISONED, wasm_call_kv, wasm_open_kv};
    let source = kv_store_component();
    for (from, to) in [
        ("(field \"value\" u64)", "(field \"value\" u32)"),
        ("(field \"level\" $l)", "(field \"level\" u32)"),
        ("(param i64 i64 i32 i32 i32)", "(param i64 i32 i64 i32 i32)"),
        ("(tuple u64 u64)", "(tuple u64 u32)"),
        (
            "(func $store \"span\") (memory $memory)",
            "(func $store \"span\")",
        ),
        ("(func $store \"get\")", "(func $store \"put\")"),
        ("(param \"new\" string)", "(param \"new\" bool)"),
    ] {
        let bytes = wat::parse_str(source.replace(from, to)).unwrap();
        assert!(wasm_open_kv(&bytes).is_err(), "{from}");
    }
    let bad_utf8 = source.replace(
        "(data (i32.const 64)",
        r#"(data (i32.const 99) "\ff") (data (i32.const 64)"#,
    );
    for (text, code) in [
        (
            source.replace(
                "$get (local.get $seed) (i32.const 0)",
                "$get (local.get $seed) (i32.const 1)",
            ),
            BOUNDS,
        ),
        (
            source.replace(
                "(i32.const 5) (i32.const 32)",
                "(i32.const 5) (i32.const 65520)",
            ),
            BOUNDS,
        ),
        (
            source.replace(
                "(i64.const -1) (i32.const 72)",
                "(i64.const -1) (i32.const 65528)",
            ),
            BOUNDS,
        ),
        (
            source.replace("(i32.const 1) (i32.const 5)", "(i32.const 2) (i32.const 5)"),
            INVALID,
        ),
        (
            source.replace(
                "(i32.const 65) (i32.const 1)",
                "(i32.const 65536) (i32.const 1)",
            ),
            BOUNDS,
        ),
        (
            bad_utf8.replace(
                "(i32.const 65) (i32.const 1)",
                "(i32.const 99) (i32.const 1)",
            ),
            INVALID,
        ),
    ] {
        let (mut store, exports) = kv_instance(&text);
        let mut guest = wasm_open_kv(&wat::parse_str(&text).unwrap()).unwrap();
        for expected in [code, POISONED] {
            assert!(exports.run.call(&mut store, (1,)).is_err());
            let actual = wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut [0; 2]);
            assert_eq!(actual.status, expected);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_variants_payloads_and_utf8_match_generated_component_bindings() {
    use kv_bindings::types::Fault;
    use vesper_nexus::interpreter::{OK, wasm_kv};
    const DENIED: &str = "(i32.store8 (i32.const 8) (i32.const 1))";
    const MISSING_CASE: u64 = 0;
    const QUOTA_CASE: u64 = 2;
    for (replace, fault, index, payload) in [
        (
            "(i32.store8 (i32.const 8) (i32.const 0)) (i64.store (i32.const 16) (i64.const -1))",
            Fault::Missing(u64::MAX),
            MISSING_CASE,
            u64::MAX,
        ),
        (
            "(i32.store8 (i32.const 8) (i32.const 2)) (i32.store (i32.const 16) (i32.const -1))",
            Fault::Quota(u32::MAX),
            QUOTA_CASE,
            u64::from(u32::MAX),
        ),
    ] {
        let text = KV_GUEST.replace(DENIED, replace).replace("\"kv\"", "\"λ\"");
        let bytes = wat::parse_str(&text).unwrap();
        let (mut store, exports) = kv_instance(&text);
        for seed in [0, 1, u64::MAX] {
            store.set_fuel(KV_BUDGET).unwrap();
            let (expected,) = exports.run.call(&mut store, (seed,)).unwrap();
            let mut log = [0; 2];
            let actual = wasm_kv(&bytes, "run", &[seed], KV_BUDGET, 0, 0, &mut log);
            assert_eq!(actual.status, OK);
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert_eq!(actual.failed.get(), expected.is_err());
            match expected {
                Err(case) => {
                    assert_eq!(case, fault);
                    assert_eq!(actual.fault, index);
                    assert_eq!(actual.value, payload);
                }
                Ok(value) => assert_eq!(actual.value, value),
            }
            assert_eq!(actual.logs, 1);
            assert_eq!(&log, store.data().logged.last().unwrap().as_bytes());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_reuses_startup_globals_memory_and_canonical_results() {
    use vesper_nexus::interpreter::{
        FINISHED, INVALID, LINK_ERROR, OK, OUT_OF_FUEL, POISONED, wasm_call_kv, wasm_kv,
        wasm_open_kv, wasm_start_kv,
    };
    const DATA: &str = r#"(data (i32.const 64) "kv")"#;
    const LOG: &str = "(call $log (i32.const 64) (i32.const 2))";
    const SCALE: &str = "(i64.const 10)";
    const START: &str = "(start $init)";
    const RUN: &str = "run";
    let text = KV_GUEST
        .replace(
            LOG,
            &format!(
                r#"
          (global.set $times (i64.add (global.get $times) (i64.const 1)))
          {LOG}
          (i32.store8 (i32.const 64) (i32.add (i32.load8_u (i32.const 64)) (i32.const 1)))"#
            ),
        )
        .replace(
            DATA,
            &format!(
                r#"{DATA}
          (global $times (mut i64) (i64.const 0))
          (func $init
            {LOG}
            (global.set $times (i64.const 4))
            (i32.store8 (i32.const 64) (i32.const 97)))
          {START}"#
            ),
        )
        .replace(SCALE, "(global.get $times)");
    let bytes = wat::parse_str(&text).unwrap();
    let (mut store, exports) = kv_instance(&text);
    let mut guest = wasm_open_kv(&bytes).unwrap();
    let mut log = [0; 8];
    let start = wasm_start_kv(&mut guest, KV_BUDGET, 0, 0, &mut log);
    assert_eq!((start.status, start.logs, start.written), (OK, 1, 2));
    let (baseline, _) = kv_instance(&text.replace(START, ""));
    assert_eq!(
        start.consumed,
        baseline.get_fuel().unwrap() - store.get_fuel().unwrap()
    );
    assert_eq!(
        &log[..start.written as usize],
        store.data().logged[0].as_bytes()
    );
    assert_eq!(
        wasm_start_kv(&mut guest, KV_BUDGET, 0, 0, &mut log).status,
        FINISHED
    );
    for (name, arg, status) in [("missing", 0, LINK_ERROR), ("set-level", 2, INVALID)] {
        let rejected = wasm_call_kv(&mut guest, name, &[arg], KV_BUDGET, 0, 0, &mut log);
        assert_eq!((rejected.status, rejected.consumed), (status, 0));
    }
    for (index, seed) in [2, 0, 4].into_iter().enumerate() {
        store.set_fuel(KV_BUDGET).unwrap();
        let before = store.data().floors;
        let (expected,) = exports.run.call(&mut store, (seed,)).unwrap();
        let result = wasm_call_kv(&mut guest, RUN, &[seed], KV_BUDGET, 0, 0, &mut log);
        assert_eq!(result.status, OK);
        assert_eq!(result.failed.get(), expected.is_err());
        assert_eq!(result.value, expected.unwrap_or(0));
        assert_eq!(result.consumed, KV_BUDGET - store.get_fuel().unwrap());
        assert_eq!(result.floors, u64::from(store.data().floors - before));
        assert_eq!(result.logs, 1);
        assert_eq!(
            &log[..result.written as usize],
            store.data().logged[index + 1].as_bytes()
        );
        if index == 0 {
            let mut messages = [0; 8];
            let fresh = wasm_kv(&bytes, RUN, &[seed], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(
                (fresh.status, fresh.logs, fresh.value),
                (OK, 2, result.value)
            );
            assert_eq!(fresh.consumed, start.consumed + result.consumed);
            assert_eq!(&messages[..fresh.written as usize], b"kvav");
        }
    }
    let mut exhausted = wasm_open_kv(&bytes).unwrap();
    assert_eq!(
        wasm_start_kv(&mut exhausted, 1, 0, 0, &mut log).status,
        OUT_OF_FUEL
    );
    assert_eq!(
        wasm_call_kv(&mut exhausted, RUN, &[1], KV_BUDGET, 0, 0, &mut log).status,
        POISONED
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_linkage_and_canonical_abi_fail_closed() {
    use vesper_nexus::interpreter::{
        BOUNDS, INVALID, OK, OUT_OF_FUEL, POISONED, wasm_call_kv, wasm_kv, wasm_open_kv,
    };
    for text in [
        KV_GUEST.replace("vesper:kv/store@0.2.0", "vesper:kv/store@0.2.1"),
        KV_GUEST.replace("(param \"msg\" string)", "(param \"msg\" u64)"),
        KV_GUEST.replace("(case \"quota\" u32)", "(case \"quota\" u64)"),
        KV_GUEST.replace("import-type-level", "wrong-type"),
        KV_GUEST.replace("(core func $i \"run\")", "(core func $i \"set-level\")"),
        KV_GUEST.replace("(param $l i32)", "(param $l i64)"),
    ] {
        let bytes = wat::parse_str(text).unwrap();
        let mut messages = [0; 4];
        let actual = wasm_kv(&bytes, "run", &[1], KV_BUDGET, 0, 0, &mut messages);
        assert_ne!(actual.status, OK);
        assert_eq!((actual.consumed, actual.floors, actual.logs), (0, 0, 0));
    }
    let bytes = wat::parse_str(KV_GUEST).unwrap();
    assert_eq!(
        wasm_kv(&bytes, "run", &[1], KV_BUDGET, 0, 0, &mut []).status,
        BOUNDS
    );
    assert_eq!(
        wasm_kv(&bytes, "set-level", &[2], KV_BUDGET, 0, 0, &mut []).status,
        INVALID
    );
    assert_eq!(
        wasm_kv(&bytes, "run", &[1], 1, 0, 0, &mut [0; 2]).status,
        OUT_OF_FUEL
    );
    for (text, error) in [
        (
            KV_GUEST.replace(
                "(i32.const 64) (i32.const 2)",
                "(i32.const 65535) (i32.const 2)",
            ),
            BOUNDS,
        ),
        (KV_GUEST.replace("\"kv\"", r#""\ff\fe""#), INVALID),
        (
            KV_GUEST.replace(
                "(i32.store8 (i32.const 8) (i32.const 1))",
                "(i32.store8 (i32.const 8) (i32.const 3))",
            ),
            INVALID,
        ),
        (
            KV_GUEST.replace("(return (i32.const 0))", "(return (i32.const 1))"),
            BOUNDS,
        ),
    ] {
        let bytes = wat::parse_str(&text).unwrap();
        let (mut store, exports) = kv_instance(&text);
        assert!(exports.run.call(&mut store, (0,)).is_err());
        let result = wasm_kv(&bytes, "run", &[0], KV_BUDGET, 0, 0, &mut [0; 2]);
        assert_eq!(result.status, error);
        assert!(result.consumed > 0);
        let mut guest = wasm_open_kv(&bytes).unwrap();
        assert_eq!(
            wasm_call_kv(&mut guest, "run", &[0], KV_BUDGET, 0, 0, &mut [0; 2]).status,
            error
        );
        assert!(exports.run.call(&mut store, (1,)).is_err());
        assert_eq!(
            wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut [0; 2]).status,
            POISONED
        );
    }
}

// ---------------------------------------------------------------------------
// Typed rejections
// ---------------------------------------------------------------------------

fn unsupported(wit: &str) -> &'static str {
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        wit_vesper(wit.as_bytes(), ""),
        Err(WIT_UNSUPPORTED),
        "{wit}"
    );
    match generate(wit, None) {
        Err(WitGenError::Unsupported { construct, .. }) => construct,
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

#[test]
fn unsupported_constructs_are_typed_errors() {
    let world =
        |body: &str| format!("package a:b;\ninterface i {{\n{body}\n}}\nworld w {{ import i; }}\n");
    assert_eq!(unsupported(&world("f: func(x: list<u8>);")), "list");
    assert_eq!(unsupported(&world("f: func(x: map<string, u64>);")), "map");
    assert_eq!(
        unsupported(&world("f: func() -> error-context;")),
        "error-context"
    );
    assert_eq!(
        unsupported(&world("flags perms { read, write }\nf: func(p: perms);")),
        "flags"
    );
    assert_eq!(unsupported(&world("f: func() -> stream<u8>;")), "stream");
    assert_eq!(unsupported(&world("f: func() -> future<u8>;")), "future");
    assert_eq!(unsupported(&world("f: async func();")), "an async function");
    assert_eq!(
        unsupported(&world(
            "resource r;\nrecord h { x: borrow<r> }\nf: func(v: h);"
        )),
        "a borrow handle stored in a record"
    );
    assert_eq!(
        unsupported(&world(
            "resource r;\nrecord h { x: option<borrow<r>> }\nf: func(v: h);"
        )),
        "a borrow handle stored in a record"
    );
    assert_eq!(
        unsupported(&world(
            "resource r;\nvariant v { a(tuple<u32, borrow<r>>), b }\nf: func(v: v);"
        )),
        "a borrow handle stored in a variant"
    );
    assert_eq!(
        unsupported("package a:b;\ninterface e { resource r; }\nworld w { export e; }\n"),
        "a guest-exported resource"
    );
    assert_eq!(
        unsupported("package a:b;\nworld w { import i: interface { f: func(); } }\n"),
        "an inline or renamed interface import"
    );
}

#[test]
fn malformed_input_and_bad_worlds_are_typed_errors() {
    assert!(matches!(
        generate("package a:b;\ninterface i { f: func( }", None),
        Err(WitGenError::Parse(_))
    ));
    assert!(matches!(
        generate(PLUGIN_WIT, Some("nope")),
        Err(WitGenError::World(_))
    ));
    assert!(matches!(
        generate("package a:b;\nworld x {}\nworld y {}\n", None),
        Err(WitGenError::World(_))
    ));
    let huge = " ".repeat(MAX_WIT_BYTES + 1);
    #[cfg(not(target_arch = "wasm32"))]
    {
        assert_eq!(
            wit_vesper(b"package a:b;\ninterface i { f: func( }", ""),
            Err(WIT_PARSE)
        );
        assert_eq!(wit_vesper(PLUGIN_WIT.as_bytes(), "nope"), Err(WIT_WORLD));
        assert_eq!(
            wit_vesper(b"package a:b;\nworld x {}\nworld y {}\n", ""),
            Err(WIT_WORLD)
        );
        assert_eq!(wit_vesper(huge.as_bytes(), ""), Err(WIT_TOO_LARGE));
    }
    assert_eq!(
        generate(&huge, None),
        Err(WitGenError::TooLarge {
            len: MAX_WIT_BYTES + 1,
            max: MAX_WIT_BYTES
        })
    );
}

#[test]
fn colliding_generated_names_are_rejected() {
    // `a-b` and `a-B`... WIT names are case-insensitive kebab; use a
    // record and a resource whose camel names coincide across interfaces.
    let wit = "package a:b;\n\
               interface x { record thing { v: u32 } f: func(t: thing); }\n\
               interface y { resource thing; g: func(t: borrow<thing>); }\n\
               world w { import x; import y; }\n";
    assert!(matches!(
        generate(wit, None),
        Err(WitGenError::NameCollision { name, .. }) if name == "Thing"
    ));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(wit_vesper(wit.as_bytes(), ""), Err(WIT_COLLISION));
    // A constructor and a function that both lower to `blob_new`, and a
    // function shadowing the synthesized destructor.
    for body in [
        "resource blob { constructor(); }\nblob-new: func();",
        "resource blob;\nblob-drop: func();",
    ] {
        let wit = format!("package a:b;\ninterface i {{\n{body}\n}}\nworld w {{ import i; }}\n");
        assert!(
            matches!(&generate(&wit, None), Err(WitGenError::NameCollision { name, .. }) if name.starts_with("blob_")),
            "{body}"
        );
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(wit_vesper(wit.as_bytes(), ""), Err(WIT_COLLISION));
    }
    // Two exports whose flattened Rust fields coincide.
    let wit = "package a:b;\ninterface t { f: func(); }\n\
               world w { export t-f: func(); export t; }\n";
    assert!(matches!(
        generate(wit, None),
        Err(WitGenError::NameCollision { name, .. }) if name == "t_f"
    ));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(wit_vesper(wit.as_bytes(), ""), Err(WIT_COLLISION));
    // An interface named like the world-level import effect.
    let wit = "package a:b;\ninterface w-imports { f: func(); }\n\
               world w { import w-imports; import g: func(); }\n";
    assert!(matches!(
        generate(wit, None),
        Err(WitGenError::NameCollision { name, .. }) if name == "WImports"
    ));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(wit_vesper(wit.as_bytes(), ""), Err(WIT_COLLISION));
}

#[test]
fn keywords_are_escaped_in_both_outputs() {
    let wit = "package a:b;\ninterface i { record r { %type: u32, sink: u32, out: u32 } \
               f: func(%in: r, linear: u64) -> u64; out: func(out: u32); }\nworld w { import i; }\n";
    let b = generate(wit, None).unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(wit, "", &b);
    assert!(b.vesper.contains("type_: u32"));
    assert!(b.vesper.contains("sink_: u32"));
    assert!(b.vesper.contains("out_: u32"));
    assert!(b.vesper.contains("fn out_(out_: u32);"));
    assert!(b.vesper.contains("fn f(in_: R, linear_: u64) -> u64;"));
    assert!(
        b.rust
            .contains("#[component(name = \"type\")]\n        pub type_: u32,")
    );
    // Rust keeps these field names because both are Rust identifiers.
    assert!(b.rust.contains("pub sink: u32,"));
    assert!(b.rust.contains("pub out: u32,"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependencies_resolve_later_declarations_in_stable_order() {
    for body in [
        "record envelope { payload: option<item>, fallback: item }
         record unrelated { x: u64 }
         record item { value: string }
         f: func(e: envelope) -> item;",
        "type m = result<response, fault>;
         variant response { data(tuple<point, point>), missing }
         record point { x: u32, y: u32 }
         enum fault { limit, denied }
         f: func() -> m;",
        "record owned { handle: own<blob>, count: alias }
         type alias = u32;
         resource blob;
         f: func(x: owned);",
        "record a { v: b } record b { v: c } record c { v: d } record d { v: u32 }
         f: func(x: a) -> c;",
    ] {
        let source = format!("package a:b; interface i {{ {body} }} world w {{ import i; }}");
        let expected = generate(&source, None).unwrap();
        compare_port(&source, "", &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependency_order_follows_the_world_and_transitive_uses() {
    let provider = "interface b { record br { x: u8 } pong: func(); }";
    let consumer = "interface a { use b.{br}; record ar { x: br } ping: func(); }";
    for body in [
        format!("interface a {{ record ar {{ x: u8 }} ping: func(); }} {provider} world w {{ import b; import a; }}"),
        format!("{consumer} {provider} world w {{ import a; }}"),
        format!("{provider} {consumer} world w {{ import a; }}"),
        format!("{provider} {consumer} world w {{ import a; import b; }}"),
        format!("{consumer} interface b {{ record br {{ x: u8 }} }} world w {{ import a; }}"),
        format!("{provider} world w {{ use b.{{br}}; export run: func(x: br); }}"),
        format!("{provider} interface a {{ use b.{{br}}; f: func(x: br); }} world w {{ export a; }}"),
        format!("{provider} world w {{ import b; export b; }}"),
        "interface a { resource ar; } interface b { resource br; } world w { import b; import a; }".into(),
        "interface a { record ar { x: u8 } } interface b { record br { x: u8 } } world w { import b; import a; }".into(),
    ] {
        let source = format!("package ex:a; {body}");
        compare_port(&source, "w", &generate(&source, Some("w")).unwrap());
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependencies_reject_interface_cycles_and_ambiguous_exports() {
    for body in [
        "interface a { use b.{br}; type ar = u32; }
         interface b { use a.{ar}; type br = u32; } world w { import a; }",
        "interface a { type t = u32; } interface b { use a.{t}; }
         interface c { use a.{t}; use b.{t as other}; }
         world w { export a; export c; }",
        "interface a { type t = u32; } interface b { use a.{t}; }
         interface c { use b.{t as other}; use a.{t}; }
         world w { export c; export a; }",
    ] {
        let source = format!("package ex:a; {body}");
        assert!(generate(&source, Some("w")).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), "w"), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_world_include_renames_types_without_changing_labels() {
    for body in [
        "record val { x: u64 } export ping: func(x: val);",
        "type val = u64; export ping: func(x: val);",
        "resource val; import ping: func(x: val);",
        "record val { val: u64 } variant choice { val(val), none }
         record wrapper { val: val, choices: option<choice> }
         export ping: func(val: val, x: wrapper) -> val;",
        "resource val { constructor(); value: func() -> u32; }
         export ping: func(x: borrow<val>);",
    ] {
        let source = format!(
            "package ex:a; world parent {{ {body} }}
             world child {{ include parent with {{ val as alt }} }}
             world w {{ include child with {{ alt as final-name }} }}"
        );
        for name in ["parent", "child", "w"] {
            compare_port(&source, name, &generate(&source, Some(name)).unwrap());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependencies_reject_cycles_and_unknown_names() {
    for body in [
        "record item { x: item }",
        "record a { x: b } variant b { leaf, next(a) }",
        "type a = option<b>; type b = a;",
        "record a { x: missing }",
        "type %record = u32; f: func(x: record);",
    ] {
        let source = format!("package a:b; interface i {{ {body} }} world w {{ import i; }}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_keyword_escapes_distinguish_names_from_grammar() {
    let wit = r#"package a:b;
        interface i {
            record %u32 { %type: u32 }
            %resource: func(%func: %u32) -> %u32;
        }
        world w { import i; export %f32: func() -> f32; }"#;
    compare_port(wit, "", &generate(wit, None).unwrap());
    for (from, to) in [
        ("record %u32", "record u32"),
        ("%type", "type"),
        ("%resource", "resource"),
        ("%func", "func"),
        ("%f32", "f32"),
        ("export", "%export"),
        ("world w", "%world w"),
        ("func()", "%func()"),
        ("package", "%package"),
    ] {
        let invalid = wit.replace(from, to);
        assert!(generate(&invalid, None).is_err(), "{invalid}");
        for emit in [wit_vesper, wit_rust] {
            assert!(emit(invalid.as_bytes(), "").is_err(), "{invalid}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_semver_stability_and_qualified_names_match_rust() {
    let versions = [
        "1.2.3-0",
        "1.2.3-1",
        "1.2.3-12",
        "1.2.3-123456789012345678901234567890",
        "1.2.3-Alpha",
        "1.2.3-alpha",
        "1.2.3-alpha.1",
        "1.2.3-alpha.11",
        "1.2.3-alpha.beta",
        "1.2.3-rc.2",
        "1.2.3-rc.2+build.01",
        "1.2.3-rc-1+build.7",
        "1.2.3",
        "1.2.3+build.1",
        "1.2.3+build.01",
        "1.2.3+build.2",
        "1.2.4-alpha",
    ];
    for (i, version) in versions.iter().enumerate() {
        for (j, since) in versions.iter().enumerate() {
            let input = format!(
                "package ex:a@{version}; interface api {{ @since(version = {since}) f: func(); }}
                 world w {{ import api; }}"
            );
            let name = format!("ex:a/w@{version}");
            let reference = generate(&input, Some(&name));
            assert_eq!(reference.is_ok(), j <= i, "{input}");
            if let Ok(expected) = reference {
                compare_port(&input, &name, &expected);
            } else {
                for emit in [wit_vesper, wit_rust] {
                    assert_eq!(emit(input.as_bytes(), &name), Err(WIT_PARSE), "{input}");
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_semver_rejects_invalid_identifier_sequences() {
    for version in [
        "1.2.3-01",
        "1.2.3-01.2",
        "1.2.3-a..b",
        "1.2.3-.a",
        "1.2.3+a..b",
        "1.2.3-a.b.",
        "1.2.3-abc_1",
        "1.2.3- a",
        "1.2.3+ 1",
        "1.2.3+build+more",
    ] {
        let source = format!("package ex:a@{version}; world w {{}}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_package_uses_keep_the_original_scope_and_link_names() {
    for body in [
        "use iface as local; world w { import local; } interface iface { op: func(); }",
        "interface iface { op: func(); } use iface as local; world w { export local; }",
        "interface data { record item { x: u32 } }
         interface api { use types.{item}; send: func(x: item); }
         use data as types; use api as local; world w { import local; }",
        "use base as local; world w { include local with { send as write } }
         world base { import send: func(x: string); }",
    ] {
        let source = format!("package ex:a; {body}");
        compare_port(&source, "w", &generate(&source, Some("w")).unwrap());
    }
    for body in [
        "use i as other; use other as another;",
        "use i as i;",
        "use i as w;",
        "use missing as other;",
        "use i as other; use i as other;",
        "@unstable(feature = internal) use i as other;",
    ] {
        let source = format!("package ex:a; interface i {{}} {body} world w {{}}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_exported_interfaces_follow_reachable_function_types() {
    for body in [
        "record unused { field: u32 } run: func();",
        "record later { value: u32 } enum flag { yes, no }
         record first { item: later } run: func(flag: flag, x: first) -> later;",
        "record value { data: u32 } type reply = option<value>;
         variant choice { value(reply), none } run: func(x: choice) -> reply;",
        "record unused { x: u32 }",
    ] {
        let source = format!("package a:b; interface api {{ {body} }} world w {{ export api; }}");
        compare_port(&source, "", &generate(&source, None).unwrap());
    }
    for body in [
        "record broken { a: missing }",
        "type looped = looped;",
        "record invalid { item: }",
    ] {
        let source = format!("package a:b; interface api {{ {body} }} world w {{ export api; }}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
    let source = "package a:b; interface data { resource handle; }
                  interface api { use data.{handle}; f: func(); }
                  world w { export api; }";
    assert!(generate(source, None).is_err());
    for emit in [wit_vesper, wit_rust] {
        assert_eq!(emit(source.as_bytes(), ""), Err(WIT_UNSUPPORTED));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_stability_annotations_match_the_default_resolver() {
    let wit = r#"package a:b@2.10.5;
        @unstable(feature = experimental)
        interface hidden { run: func(); }
        /// Interface docs.
        @since(version = 2.9.9)
        interface i {
            @unstable(feature = experimental)
            record hidden-item { value: string }
            /// Visible type.
            @since(version = 2.10.4)
            record item { value: u32 }
            resource handle {
                @since(version = 2.10.5)
                value: func() -> u32;
                @unstable(feature = experimental)
                change: func(n: u32);
            }
            /// Stable operation.
            @deprecated(version = 2.11.0)
            @since(version = 1.20.1)
            process: func(x: item);
        }
        @unstable(feature = experimental)
        world hidden-world { export unused: func(); }
        /// World docs.
        @since(version = 2.10.5)
        world w {
            @unstable(feature = experimental)
            import hidden;
            @since(version = 2.10.2)
            import i;
            @unstable(feature = experimental)
            export unused: func();
            @since(version = 2.10.5)
            export run: func();
        }"#;
    let expected = generate(wit, Some("w")).unwrap();
    assert!(!expected.vesper.contains("unused"));
    compare_port(wit, "w", &expected);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_stability_and_version_errors_reject_invalid_packages() {
    for annotation in [
        "@since(version = 2.10.6)",
        "@since(version = 2.11.0)",
        "@since(version = 3.0.0)",
        "@since(version = 2.10.05)",
        "@since(version = 2. 10.5)",
        "@since(version = 2.10)",
        "@since(version = 1.0.0) @since(version = 1.0.0)",
        "@since(version = 1.0.0) @unstable(feature = test)",
        "@unstable(feature = test) @unstable(feature = active)",
        "@deprecated(version = 1.0.0)",
        "@bogus(version = 1.0.0)",
    ] {
        let invalid = format!("package a:b@2.10.5; world w {{ {annotation} export run: func(); }}");
        assert!(generate(&invalid, None).is_err(), "{invalid}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(invalid.as_bytes(), ""), Err(WIT_PARSE), "{invalid}");
        }
    }
}

/// Mode computation is linear in the number of types: a chain of records
/// in which each holds two of the previous one would take 2^n steps if
/// modes were recomputed per use.
#[test]
fn deeply_shared_record_chains_generate_quickly() {
    let mut body = String::from("record r0 { a: u32, b: string }\n");
    for i in 1..64 {
        body.push_str(&format!("record r{i} {{ a: r{p}, b: r{p} }}\n", p = i - 1));
    }
    body.push_str("f: func(x: r63);\n");
    let wit = format!("package a:b;\ninterface i {{\n{body}}}\nworld w {{ import i; }}\n");
    let start = std::time::Instant::now();
    let b = generate(&wit, None).unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(&wit, "", &b);
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
    // `string` makes every record in the chain affine.
    assert!(b.vesper.contains("\nstruct R63 {"));
    assert!(b.vesper.contains("fn f(sink x: R63);"));
}

/// Mutated WIT never panics the generator: every input is `Ok` or a typed
/// error.
#[test]
fn mutated_wit_never_panics() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let alphabet = b"{}()<>;:,.-_@/%abcxyz0123 \n";
    let mut outcomes = [0usize; 2];
    for base in [PLUGIN_WIT, KV_WIT] {
        for _ in 0..300 {
            let mut bytes = base.as_bytes().to_vec();
            for _ in 0..1 + next() % 4 {
                let at = (next() as usize) % bytes.len();
                match next() % 3 {
                    0 => {
                        bytes.remove(at);
                    }
                    1 => bytes.insert(at, alphabet[(next() as usize) % alphabet.len()]),
                    _ => bytes[at] = alphabet[(next() as usize) % alphabet.len()],
                }
            }
            let text = String::from_utf8_lossy(&bytes);
            let result = generate(&text, None);
            #[cfg(not(target_arch = "wasm32"))]
            {
                let port = wit_vesper(text.as_bytes(), "");
                let rust = wit_rust(text.as_bytes(), "");
                assert_eq!(port.as_ref().err(), rust.as_ref().err(), "{text}");
                assert_eq!(
                    port.is_ok(),
                    result.is_ok(),
                    "{text}: {:?} {:?}",
                    port.as_ref().err(),
                    result.as_ref().err()
                );
                if let Ok(expected) = &result {
                    assert_eq!(
                        std::str::from_utf8(&port.unwrap()).unwrap(),
                        expected.vesper,
                        "{text}"
                    );
                    assert_eq!(
                        std::str::from_utf8(&rust.unwrap()).unwrap(),
                        expected.rust,
                        "{text}"
                    );
                }
            }
            outcomes[usize::from(result.is_ok())] += 1;
        }
    }
    assert!(outcomes[0] > 0 && outcomes[1] > 0, "{outcomes:?}");
}

//! Compare the Vesper interpreter against the current component-host backend.
#![cfg(all(not(target_arch = "wasm32"), feature = "component-host"))]
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use vesper_nexus::interpreter::*;
use vesper_nexus::ring::{FILTER_EVEN_DOUBLE_WAT, FILTER_THRESHOLD_WAT};
use wasmtime::{
    AnyRef, Config, Engine, ExternRef, Instance, Memory, MemoryType, Module, Store, Trap, Val,
};

const BUDGET: u64 = 50000;
const PAGE: usize = 65536;
const RUN: &str = "run";
const FILTER: &str = "filter";

fn engine() -> Engine {
    Engine::new(
        Config::new()
            .consume_fuel(true)
            .relaxed_simd_deterministic(true),
    )
    .unwrap()
}

#[test]
fn integer_spec_values_traps_and_fuel_match() {
    let engine = engine();
    for expr in [
        "(i32.const -17)",
        "(i32.clz (i32.const 0))",
        "(i32.ctz (i32.const 0))",
        "(i32.popcnt (i32.const -1))",
        "(i32.extend8_s (i32.const 128))",
        "(i32.extend16_s (i32.const 32768))",
        "(i32.wrap_i64 (i64.clz (i64.const 0)))",
        "(i32.wrap_i64 (i64.ctz (i64.const 0)))",
        "(i32.wrap_i64 (i64.popcnt (i64.const -1)))",
        "(i64.lt_s (i64.extend8_s (i64.const 128)) (i64.const 0))",
        "(i64.lt_s (i64.extend16_s (i64.const 32768)) (i64.const 0))",
        "(i64.lt_s (i64.extend32_s (i64.const 2147483648)) (i64.const 0))",
        "(i32.add (i32.const 2147483647) (i32.const 1))",
        "(i32.div_s (i32.const -9) (i32.const 4))",
        "(i32.rem_s (i32.const -9) (i32.const -4))",
        "(i32.rotl (i32.const 123) (i32.const 255))",
        "(i32.shr_s (i32.const -42) (i32.const 2))",
        "(i32.wrap_i64 (i64.mul (i64.const -33) (i64.const 17)))",
        "(if (result i32) (i32.const 0) (then (i32.const 9)) (else (i32.const 2)))",
        "(block (result i32) (br 0 (i32.const 37)) (i32.const 99))",
        "(unreachable)",
        "(i32.div_s (i32.const -2147483648) (i32.const -1))",
        "(i32.div_u (i32.const 1) (i32.const 0))",
    ] {
        let bytes = wat::parse_str(format!(
            "(module (func (export \"run\") (result i32) {expr}))"
        ))
        .unwrap();
        let module = Module::new(&engine, &bytes).unwrap();
        let mut store = Store::new(&engine, ());
        store.set_fuel(BUDGET).unwrap();
        let reference = Instance::new(&mut store, &module, &[])
            .unwrap()
            .get_typed_func::<(), u32>(&mut store, RUN)
            .unwrap()
            .call(&mut store, ());
        let actual = wasm_core(&bytes, RUN, &[], &mut [], BUDGET);
        let expected = match reference {
            Ok(value) => {
                assert_eq!(actual.value, u64::from(value), "{expr} {actual:?}");
                OK
            }
            Err(err) => match err.downcast_ref::<Trap>().unwrap() {
                Trap::UnreachableCodeReached => UNREACHABLE,
                Trap::IntegerDivisionByZero => DIV_ZERO,
                Trap::IntegerOverflow => OVERFLOW,
                other => panic!("{expr}: {other}"),
            },
        };
        assert_eq!(actual.status, expected, "{expr}");
        assert_eq!(
            actual.consumed,
            BUDGET - store.get_fuel().unwrap(),
            "{expr}"
        );
    }
}

#[test]
fn both_ring_filters_match_bytes_and_fuel() {
    let engine = engine();
    for text in [FILTER_EVEN_DOUBLE_WAT, FILTER_THRESHOLD_WAT] {
        let bytes = wat::parse_str(text).unwrap();
        let mut image = vec![0; PAGE];
        image[..4].copy_from_slice(&32u32.to_le_bytes());
        image[4..8].copy_from_slice(&48u32.to_le_bytes());
        for (i, value) in [2u64, 31, 5, 101, 6, 201].into_iter().enumerate() {
            let start = 32 + i * 8;
            image[start..start + 8].copy_from_slice(&value.to_le_bytes());
        }
        let module = Module::new(&engine, &bytes).unwrap();
        let mut store = Store::new(&engine, ());
        store.set_fuel(BUDGET).unwrap();
        let memory = Memory::new(&mut store, MemoryType::new(1, None).unwrap()).unwrap();
        memory.write(&mut store, 0, &image).unwrap();
        let reference = Instance::new(&mut store, &module, &[memory.into()])
            .unwrap()
            .get_typed_func::<u32, u32>(&mut store, FILTER)
            .unwrap()
            .call(&mut store, 0)
            .unwrap();
        let actual = wasm_core(&bytes, FILTER, &[0], &mut image, BUDGET);
        assert_eq!(actual.status, OK);
        assert_eq!(actual.value, u64::from(reference));
        assert_eq!(actual.consumed, BUDGET - store.get_fuel().unwrap());
        assert!(memory.data(&store) == image);
        let trapped = wasm_core(&bytes, FILTER, &[u64::from(u32::MAX)], &mut image, BUDGET);
        assert_eq!(trapped.status, BOUNDS);
    }
}

#[test]
fn active_data_precedes_start_and_invalid_bodies_precede_both() {
    const MODULE: &str = r#"(module
        (import "nexus" "ring" (memory 1))
        (data (i32.const 0) "abcd")
        (data (i32.const 1) "XY")
        (func $init i32.const 4 i32.const 0 i32.load i32.store)
        (start $init)
        (func (export "run") (param i32) (result i32) local.get 0 i32.load))"#;
    let data = wat::parse_str(MODULE).unwrap();
    let engine = engine();
    let module = Module::new(&engine, &data).unwrap();
    let mut store = Store::new(&engine, ());
    store.set_fuel(BUDGET).unwrap();
    let memory = Memory::new(&mut store, MemoryType::new(1, None).unwrap()).unwrap();
    let value = Instance::new(&mut store, &module, &[memory.into()])
        .unwrap()
        .get_typed_func::<u32, u32>(&mut store, RUN)
        .unwrap()
        .call(&mut store, 4)
        .unwrap();
    let mut image = vec![0; PAGE];
    let actual = wasm_core(&data, RUN, &[4], &mut image, BUDGET);
    assert_eq!(actual.status, OK);
    assert_eq!(actual.value, u64::from(value));
    assert!(memory.data(&store) == image);
    assert_eq!(&image[..8], b"aXYdaXYd");
    for (broken, expected) in [
        (MODULE.replace("local.get 0", "local.get 1"), INVALID),
        (MODULE.replace("(i32.const 0)", "(i32.const 65535)"), BOUNDS),
        (MODULE.replace("(start $init)", "(start 1)"), INVALID),
    ] {
        let data = wat::parse_str(broken).unwrap();
        image.fill(0);
        let actual = wasm_core(&data, RUN, &[4], &mut image, BUDGET);
        assert_eq!(actual.status, expected);
        assert_eq!(actual.consumed, 0);
        assert!(image.iter().all(|byte| *byte == 0));
    }
}

#[test]
fn tail_calls_keep_caller_operands_and_replace_locals() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    const NAME: &str = "tail";
    let provider = wat::parse_str(
        r#"(module
           (func $callee (param i32 i32) (result i32) (local i32)
             local.get 0 local.get 1 i32.add local.get 2 i32.add)
           (func (export "add") (param i32) (result i32) (local i32)
             i32.const 99 local.set 1
             i64.const 123 local.get 0 i32.const 7 return_call $callee))"#,
    )
    .unwrap();
    let mut module = ScriptModule::linked(
        &literals.engine,
        r#"module
          (import "tail" "add" (func $add (param i32) (result i32)))
          (table funcref (elem $add))
          (func $relay (param i32) (result i32)
            i64.const 999 local.get 0 i32.const 0 return_call_indirect (param i32) (result i32))
          (func (export "run") (param i32) (result i32)
            i32.const 10 local.get 0 call $relay i32.add))"#,
        false,
        Some((NAME, &provider)),
    );
    module.action(
        &mut literals,
        RETURN,
        r#"(invoke "run" (i32.const 2)) (i32.const 19))"#,
    );
    let invalid = wat::parse_str(
        r#"(module (type $a (func)) (type $b (func (param i32)))
           (func $target (result (ref null $a)) ref.null $a)
           (func (result (ref null $b)) return_call $target))"#,
    )
    .unwrap();
    assert!(Module::validate(&literals.engine, &invalid).is_err());
    assert_eq!(wasm_validate_core(&invalid), INVALID);
    let spin = wat::parse_str(r#"(module (func $spin (export "run") return_call $spin))"#).unwrap();
    let run = wasm_core(&spin, RUN, &[], &mut [], BUDGET);
    assert_eq!(run.status, OUT_OF_FUEL);
    assert_eq!(run.consumed, BUDGET);
}

#[test]
fn nested_calls_and_branch_tables_match_values_and_fuel() {
    let bytes = wat::parse_str(
        r#"(module
          (func (export "run") (param i32 i32 i32) (result i32)
            local.get 0 local.get 1 local.get 2 call $sum i32.add)
          (func $sum (param i32 i32) (result i32) (local i32)
            local.get 0 local.set 2
            local.get 1 i32.eqz
            if local.get 2 return end
            local.get 2 local.get 1 i32.const 1 i32.sub call $sum
            local.get 1 i32.add)
          (func (export "dispatch") (param i32 i32 i32) (result i32)
            local.get 0 local.get 1 local.get 2 call $choose i32.add)
          (func $choose (param i32 i32) (result i32)
            block (result i32)
              block (result i32)
                i32.const 42 local.get 0 local.get 1 br_table 0 1 2
              end
              i32.const 7 i32.add
            end
            i32.const 4 i32.mul))"#,
    )
    .unwrap();
    let engine = engine();
    let module = Module::new(&engine, &bytes).unwrap();
    for name in [RUN, "dispatch"] {
        for selector in [0, 1, 2, 4, 31] {
            let mut store = Store::new(&engine, ());
            store.set_fuel(BUDGET).unwrap();
            let reference = Instance::new(&mut store, &module, &[])
                .unwrap()
                .get_typed_func::<(u32, u32, u32), u32>(&mut store, name)
                .unwrap()
                .call(&mut store, (123, 99, selector))
                .unwrap();
            let args = [123, 99, u64::from(selector)];
            let actual = wasm_core(&bytes, name, &args, &mut [], BUDGET);
            assert_eq!(actual.status, OK, "{name} {selector}");
            assert_eq!(actual.value, u64::from(reference), "{name} {selector}");
            assert_eq!(
                actual.consumed,
                BUDGET - store.get_fuel().unwrap(),
                "{name} {selector}"
            );
        }
    }
    assert_eq!(
        wasm_core(&bytes, RUN, &[0], &mut [], BUDGET).status,
        LINK_ERROR
    );
    assert_eq!(
        wasm_core(&bytes, FILTER, &[], &mut [], BUDGET).status,
        LINK_ERROR
    );
}

#[test]
fn wasmfx_yield_preserves_guest_frames_across_suspension() {
    use vesper_nexus::wasmfx::YIELD_SUM_WAT;
    const HANDLE: &str = "handle_sum";
    const FIRST_YIELD: &str = "(suspend $yield (i32.const 1))";
    let nested = YIELD_SUM_WAT
        .replace(FIRST_YIELD, "(call $helper)")
        .replace("(elem declare", "(func $helper (local i32) i32.const 40 local.set 0 local.get 0 suspend $yield local.get 0 suspend $yield) (elem declare");
    for (text, expected) in [
        (YIELD_SUM_WAT.to_owned(), 6),
        (YIELD_SUM_WAT.replace(FIRST_YIELD, ""), 5),
        (nested, 85),
    ] {
        let bytes = wat::parse_str(&text).unwrap();
        let encoded = wasm_core_text(text.as_bytes()).unwrap();
        assert!(
            bytes.starts_with(&encoded),
            "{text}\n{bytes:?}\n{encoded:?}"
        );
        let actual = wasm_core(&bytes, HANDLE, &[], &mut [], BUDGET);
        assert_eq!(wasm_core(&encoded, HANDLE, &[], &mut [], BUDGET), actual);
        assert_eq!(actual.status, OK, "{actual:?}");
        assert_eq!(actual.value, expected);
        #[cfg(all(target_arch = "x86_64", any(target_os = "linux", target_os = "macos")))]
        check_wasmfx(&bytes, HANDLE, actual.value, actual.consumed);
    }
}

#[cfg(all(target_arch = "x86_64", any(target_os = "linux", target_os = "macos")))]
fn check_wasmfx(bytes: &[u8], export: &str, expected: u64, consumed: u64) {
    let mut config = Config::new();
    config
        .consume_fuel(true)
        .wasm_function_references(true)
        .wasm_exceptions(true)
        .wasm_stack_switching(true);
    let engine = Engine::new(&config).unwrap();
    let module = Module::new(&engine, bytes).unwrap();
    let mut store = Store::new(&engine, ());
    store.set_fuel(BUDGET).unwrap();
    let value = Instance::new(&mut store, &module, &[])
        .unwrap()
        .get_typed_func::<(), u32>(&mut store, export)
        .unwrap()
        .call(&mut store, ())
        .unwrap();
    assert_eq!(expected, u64::from(value));
    assert_eq!(consumed, BUDGET - store.get_fuel().unwrap());
}

#[test]
fn wasmfx_dispatches_each_suspension_to_its_own_label() {
    const SOURCE: &str = r#"(module
        (type $ft (func (result i32))) (type $ct (cont $ft))
        (tag $left (param i32)) (tag $right (param i32))
        (func $producer (result i32)
            (suspend $left (i32.const 1))
            (suspend $right (i32.const 2))
            (suspend $left (i32.const 3))
            (i32.const 4))
        (elem declare func $producer)
        (func (export "run") (result i32)
            (local $k (ref null $ct)) (local $acc i32)
            (local.set $k (cont.new $ct (ref.func $producer)))
            (loop $again
                (block $b (result i32 (ref $ct))
                    (block $a (result i32 (ref $ct))
                        (resume $ct (on $left $a) (on $right $b) (local.get $k))
                        (return (i32.add (local.get $acc))))
                    (local.set $k)
                    (local.set $acc (i32.add (local.get $acc)))
                    (br $again))
                (local.set $k)
                (local.set $acc (i32.add (local.get $acc)))
                (local.set $acc (i32.add (local.get $acc) (i32.const 100)))
                (br $again))
            (unreachable)))"#;
    const ARMS: &str = "(on $left $a) (on $right $b)";
    for (arms, expected) in [
        (ARMS, 110),
        ("(on $right $b) (on $left $a)", 110),
        ("(on $left $b) (on $right $a)", 210),
        ("(on $left $a) (on $right $a)", 10),
    ] {
        let text = SOURCE.replace(ARMS, arms);
        let bytes = wat::parse_str(&text).unwrap();
        let encoded = wasm_core_text(text.as_bytes()).unwrap();
        assert!(bytes.starts_with(&encoded), "{arms}");
        let actual = wasm_core(&encoded, "run", &[], &mut [], BUDGET);
        assert_eq!(actual.status, OK);
        assert_eq!(actual.value, expected);
        assert_eq!(actual, wasm_core(&bytes, "run", &[], &mut [], BUDGET));
        #[cfg(all(target_arch = "x86_64", any(target_os = "linux", target_os = "macos")))]
        check_wasmfx(&bytes, "run", actual.value, actual.consumed);
    }
    for arms in [
        "(on $left $a) (on $right $again)",
        "(on $left $a) (on $right 42)",
        "(on $left $a) (on 42 $b)",
    ] {
        let text = SOURCE.replace(ARMS, arms);
        let encoded = wasm_core_text(text.as_bytes()).unwrap();
        assert_eq!(wasm_validate_core(&encoded), INVALID);
    }
}

#[test]
fn wasmfx_resumes_inner_handlers_after_an_outer_suspension() {
    const SOURCE: &str = r#"(module
        (type $ft (func (result i32))) (type $ct (cont $ft))
        (tag $outer (param i32)) (tag $inner (param i32))
        (func $leaf (result i32)
            (suspend $outer (i32.const 6))
            (suspend $inner (i32.const 2))
            (i32.const 3))
        (func $middle (result i32)
            (local $k (ref null $ct)) (local $n i32)
            (block $catch_inner (result i32 (ref $ct))
                (resume $ct (on $inner $catch_inner) (cont.new $ct (ref.func $leaf)))
                (return))
            (local.set $k)
            (local.set $n)
            (i32.add (local.get $n) (resume $ct (local.get $k))))
        (func $forward (result i32)
            (i32.add (i32.const 10) (resume $ct (cont.new $ct (ref.func $middle)))))
        (elem declare func $leaf $middle $forward)
        (func (export "run") (result i32)
            (local $k (ref null $ct)) (local $n i32)
            (block $catch_outer (result i32 (ref $ct))
                (resume $ct (on $outer $catch_outer) (cont.new $ct (ref.func $forward)))
                (return))
            (local.set $k)
            (local.set $n)
            (i32.add (local.get $n) (resume $ct (local.get $k)))))"#;
    // Only the skipped forwarding frame points at the saved producer
    // while the outer handler fills the continuation arena.
    let stress = SOURCE
        .replace(
            r#"(func $forward (result i32)
            (i32.add (i32.const 10) (resume $ct (cont.new $ct (ref.func $middle)))))"#,
            r#"(func $saved_producer (result i32) (i32.const 20))
        (func $forward (result i32)
            (local $saved (ref null $ct))
            (local.set $saved (cont.new $ct (ref.func $saved_producer)))
            (i32.add (resume $ct (cont.new $ct (ref.func $middle))) (resume $ct (local.get $saved))))"#,
        )
        .replace("(elem declare func $leaf", "(elem declare func $saved_producer $leaf")
        .replace("(block $catch_outer", "(local $count i32) (block $catch_outer")
        .replace(
            "(i32.add (local.get $n) (resume $ct (local.get $k)))))",
            r#"(local.set $count (i32.const 320))
            (loop $fill
                (drop (cont.new $ct (ref.func $leaf)))
                (local.set $count (i32.sub (local.get $count) (i32.const 1)))
                (br_if $fill (local.get $count)))
            (i32.add (local.get $n) (resume $ct (local.get $k)))))"#,
        );
    for (source, expected) in [(SOURCE, 21), (stress.as_str(), 31)] {
        let bytes = wat::parse_str(source).unwrap();
        let encoded = wasm_core_text(source.as_bytes()).unwrap();
        assert!(bytes.starts_with(&encoded));
        let actual = wasm_core(&encoded, "run", &[], &mut [], BUDGET);
        assert_eq!(actual.status, OK);
        assert_eq!(actual.value, expected);
        assert_eq!(actual, wasm_core(&bytes, "run", &[], &mut [], BUDGET));
        #[cfg(all(target_arch = "x86_64", any(target_os = "linux", target_os = "macos")))]
        check_wasmfx(&bytes, "run", actual.value, actual.consumed);
    }
}

#[test]
fn wasmfx_scalar_tuples_and_empty_payloads_preserve_operands() {
    const SOURCE: &str = r#"(module
        (type $ft (func (result i32))) (type $ct (cont $ft))
        (tag $tuple (param i32 i64)) (tag $empty)
        (func $producer (result i32)
            (i32.const 7)
            (suspend $tuple (i32.const 20) (i64.const 4294967297))
            (suspend $empty)
            (i32.add (i32.const 2)))
        (elem declare func $producer)
        (func (export "run") (result i32)
            (local $k (ref null $ct)) (local $a i32) (local $b i64)
            (block $first (result i32 i64 (ref $ct))
                (resume $ct (on $tuple $first) (cont.new $ct (ref.func $producer)))
                (return))
            (local.set $k) (local.set $b) (local.set $a)
            (block $second (result (ref $ct))
                (resume $ct (on $empty $second) (local.get $k))
                (return))
            (local.set $k)
            (i32.add (i32.add (local.get $a) (i64.eq (local.get $b) (i64.const 4294967297)))
                (resume $ct (local.get $k)))))"#;
    let bytes = wat::parse_str(SOURCE).unwrap();
    let encoded = wasm_core_text(SOURCE.as_bytes()).unwrap();
    assert!(bytes.starts_with(&encoded));
    let actual = wasm_core(&encoded, "run", &[], &mut [], BUDGET);
    assert_eq!(actual.status, OK, "{actual:?}");
    assert_eq!(actual.value, 30);
    assert_eq!(actual, wasm_core(&bytes, "run", &[], &mut [], BUDGET));
    #[cfg(all(target_arch = "x86_64", any(target_os = "linux", target_os = "macos")))]
    check_wasmfx(&bytes, "run", actual.value, actual.consumed);
    for (before, after) in [
        ("on $tuple $first", "on $empty $first"),
        ("on $empty $second", "on $tuple $second"),
        ("(param i32 i64)", "(param i64 i32)"),
    ] {
        let invalid = SOURCE.replace(before, after);
        let encoded = wasm_core_text(invalid.as_bytes()).unwrap();
        assert_eq!(wasm_validate_core(&encoded), INVALID);
    }
}

#[test]
fn wasmfx_text_checks_names_and_retains_binary_validation() {
    use vesper_nexus::wasmfx::YIELD_SUM_WAT;
    for (name, invalid) in [
        ("cont.new $ct", "cont.new $other"),
        ("ref.func $producer", "ref.func $missing"),
        ("suspend $yield", "suspend $missing"),
        ("on $yield $on_yield", "on $yield $absent"),
        ("(cont $ft)", "(cont $unknown)"),
        ("(ref null $ct)", "(ref null $absent)"),
    ] {
        let source = YIELD_SUM_WAT.replacen(name, invalid, 1);
        assert!(wat::parse_str(&source).is_err(), "{source}");
        assert_eq!(wasm_core_text(source.as_bytes()), Err(INVALID));
    }
    for (name, invalid) in [
        ("cont.new $ct", "cont.new $ft"),
        ("resume $ct", "resume $ft"),
        ("suspend $yield", "suspend 5"),
        ("on $yield $on_yield", "on $yield 42"),
        ("(param i32)", "(param i64)"),
    ] {
        let source = YIELD_SUM_WAT.replacen(name, invalid, 1);
        let reference = wat::parse_str(&source).unwrap();
        let encoded = wasm_core_text(source.as_bytes()).unwrap();
        assert!(reference.starts_with(&encoded), "{source}");
        for bytes in [reference, encoded] {
            assert_eq!(wasm_validate_core(&bytes), INVALID, "{source}");
        }
    }
}

#[test]
fn continuation_aliases_trap_and_reachable_stacks_survive_collection() {
    let module = |body: &str| {
        let text = format!(
            r#"(module
              (type $ft (func (result i32))) (type $ct (cont $ft))
              (tag $yield (param i32))
              (func $produce (result i32) i32.const 42)
              (func $yielding (result i32) i32.const 12 suspend $yield i32.const 10)
              (elem declare func $produce $yielding)
              (func (export "run") (result i32)
                (local $saved (ref null $ct)) (local $n i32)
                {body}))"#
        );
        let bytes = wat::parse_str(&text).unwrap();
        let encoded = wasm_core_text(text.as_bytes()).unwrap();
        assert!(
            bytes.starts_with(&encoded),
            "{text}\n{bytes:?}\n{encoded:?}"
        );
        assert_eq!(
            wasm_core(&encoded, RUN, &[], &mut [], BUDGET),
            wasm_core(&bytes, RUN, &[], &mut [], BUDGET)
        );
        bytes
    };
    for (body, status) in [
        ("local.get $saved resume $ct", NULL_REFERENCE),
        ("ref.func $yielding cont.new $ct resume $ct", UNHANDLED_TAG),
        (
            "ref.func $produce cont.new $ct local.tee $saved resume $ct drop local.get $saved resume $ct",
            INVALID_CONTINUATION,
        ),
        ("i32.const 0 resume $ct", INVALID),
        ("ref.func $produce cont.new $ct resume $ft", INVALID),
        (
            "ref.func $produce cont.new $ct resume $ct (on $yield 0)",
            INVALID,
        ),
    ] {
        let actual = wasm_core(&module(body), RUN, &[], &mut [], BUDGET);
        assert_eq!(actual.status, status, "{body}");
        if status == INVALID {
            assert_eq!(actual.consumed, 0);
        }
    }
    let bytes = module(
        r#"block (result i32 (ref $ct))
             ref.func $yielding cont.new $ct resume $ct (on $yield 0)
             return
           end
           local.set $saved
           i32.const 2048 local.set $n
           loop
             ref.func $produce cont.new $ct drop
             local.get $n i32.const 1 i32.sub local.tee $n br_if 0
           end
           local.get $saved resume $ct i32.add"#,
    );
    let actual = wasm_core(&bytes, RUN, &[], &mut [], BUDGET);
    assert_eq!(actual.status, OK);
    assert_eq!(actual.value, 22);
}

#[test]
fn recursion_uses_bounded_guest_frames_and_fuel() {
    let bytes = wat::parse_str(r#"(module (func $f (export "run") call $f))"#).unwrap();
    let short = wasm_core(&bytes, RUN, &[], &mut [], 31);
    assert_eq!(short.status, OUT_OF_FUEL);
    assert_eq!(short.consumed, 31);
    let deep = wasm_core(&bytes, RUN, &[], &mut [], BUDGET);
    assert_eq!(deep.status, STACK_OVERFLOW);
    assert!(deep.consumed > short.consumed && deep.consumed < BUDGET);
}

#[test]
fn validation_precedes_execution_and_loops_are_metered() {
    let valid = wat::parse_str(r#"(module (func (export "run") (loop br 0)))"#).unwrap();
    let exhausted = wasm_core(&valid, RUN, &[], &mut [], BUDGET);
    assert_eq!(exhausted.status, OUT_OF_FUEL);
    assert_eq!(exhausted.consumed, BUDGET);
    for end in 0..valid.len() {
        assert_ne!(
            wasm_core(&valid[..end], RUN, &[], &mut [], BUDGET).status,
            OK
        );
    }
    for text in [
        r#"(module (func (export "run") (result i32) (i64.const 1)))"#,
        r#"(module (func (export "run") (local.get 0)))"#,
        r#"(module (func (export "run") (br 1)))"#,
        r#"(module (func (export "run") (if (i32.const 0) (then (i32.add)))))"#,
        r#"(module (memory 1) (func (export "run") (i32.store (i32.const 0) (i32.const 9)) (drop)))"#,
        r#"(module (memory 1) (func (export "run") i32.const 0 i32.const 9 i32.store) (func drop))"#,
        r#"(module (func (export "run")) (func (export "run")))"#,
        r#"(module (func (export "run") call 1) (func (param i64)))"#,
        r#"(module (func (export "run") call 2) (func))"#,
        r#"(module (func (export "run") block (result i32) i32.const 1 i32.const 0 br_table 0 1 end drop))"#,
        r#"(module (func (export "run") i32.const 0 br_table 0 1))"#,
        r#"(module (func (export "run") local.get 0 drop) (func (param i32)))"#,
    ] {
        let bytes = wat::parse_str(text).unwrap();
        let mut data = vec![0; PAGE];
        let outcome = wasm_core(&bytes, RUN, &[], &mut data, BUDGET);
        assert_eq!(outcome.status, INVALID, "{text}");
        assert_eq!(outcome.consumed, 0);
        assert_eq!(data[0], 0);
    }
}

#[test]
fn component_plugin_world_matches_wasmtime_values_traps_and_fuel() {
    use vesper_nexus::guests::{BLOB_PLUGIN, scenario};
    use vesper_nexus::{NexusConfig, NexusEngine, PluginError};
    let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
    for scenario in scenario::HAPPY..=scenario::BORROW_AFTER_DROP {
        let mut engine = NexusEngine::new(NexusConfig::default()).unwrap();
        let compiled = engine.compile(&bytes).unwrap();
        let mut instance = engine.instantiate_with_fuel(&compiled, 1, BUDGET).unwrap();
        let reference = engine.call_run(&mut instance, scenario, 17);
        let mut slots = [BlobSlot::vacant(); 4];
        let mut tickets = [BlobSlot::vacant(); 4];
        let actual = wasm_plugin(
            &bytes,
            &[u64::from(scenario), 17],
            BUDGET,
            1,
            &mut slots,
            &mut tickets,
        );
        let status = match reference {
            Ok(value) => {
                assert_eq!(actual.value, value as u64, "scenario {scenario} {actual:?}");
                OK
            }
            Err(PluginError::OutOfFuel) => OUT_OF_FUEL,
            Err(PluginError::GuestTrap(_)) => RESOURCE,
            Err(PluginError::Table(_)) => BORROWED,
            other => panic!("scenario {scenario} {other:?}"),
        };
        assert_eq!(actual.status, status, "scenario {scenario}");
        assert_eq!(
            actual.consumed,
            instance.fuel_consumed(),
            "scenario {scenario}"
        );
        engine.destroy_instance(instance);
    }
}

#[test]
fn component_linkage_and_resource_boundaries() {
    use vesper_nexus::guests::{BLOB_PLUGIN, scenario};
    let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
    let mut slots = [BlobSlot::vacant(); 2];
    let mut tickets = [BlobSlot::vacant(); 2];
    for text in [
        BLOB_PLUGIN.replace("vesper:nexus/host@0.1.0", "vesper:other/host@0.1.0"),
        BLOB_PLUGIN.replace("(param \"tag\" u32)", "(param \"tag\" u64)"),
        BLOB_PLUGIN.replace(
            "(export \"tag\" (func $tag))",
            "(export \"tag\" (func $lend))",
        ),
        BLOB_PLUGIN.replace("(param \"arg\" u64)", "(param \"arg\" s64)"),
    ] {
        let wrong = wat::parse_str(text).unwrap();
        let result = wasm_plugin(&wrong, &[0, 0], BUDGET, 1, &mut slots, &mut tickets);
        assert_ne!(result.status, OK);
        assert_eq!(result.consumed, 0);
        assert!(slots.iter().all(|slot| !slot.live.get()));
    }
    let mut run = |tenant, command: u32, arg| {
        let result = wasm_plugin(
            &bytes,
            &[u64::from(command), arg],
            BUDGET,
            tenant,
            &mut slots,
            &mut tickets,
        );
        assert_eq!(result.status, OK);
        result.value
    };
    let raw = run(1, scenario::LEAK_RAW, 77);
    assert_eq!(run(2, scenario::PEEK_RAW, raw), u64::MAX);
    assert_eq!(run(1, scenario::PEEK_RAW, raw), 77);
    let ticket = run(1, scenario::LEAK_LEND, 0);
    assert_eq!(run(2, scenario::UNLEND, ticket), 0);
    assert_eq!(run(1, scenario::UNLEND, ticket), 1);
    assert_eq!(run(1, scenario::UNLEND, ticket), 0);
}

#[test]
fn tuple_results_typed_blocks_and_branch_operands_match() {
    let engine = engine();
    for body in [
        "i32.const 42 i64.const 123",
        "i64.const -100 i32.const 42 i64.const 123 return",
        "block (result i32 i64) i32.const -1 i32.const 42 i64.const 123 br 0 end",
        "block (result i32 i64) i32.const 42 i64.const 123 local.get 0 br_if 0 end",
        "block (result i32 i64) i64.const -1 i32.const 42 i64.const 123 local.get 0 br_table 0 1 end",
        "i32.const 42 i64.const 123 local.get 0 if (param i32 i64) (result i32 i64) i64.const 1 i64.add end",
        "i32.const 42 i64.const 123 local.get 0 if (param i32 i64) (result i32 i64) i64.const 1 i64.add else i64.const 2 i64.sub end",
        "i32.const 42 i64.const 123 loop (param i32 i64) (result i32 i64) i64.const 2 i64.add local.get 0 i32.const 0 local.set 0 br_if 0 end",
        "i32.const 42 i64.const 123 call $pair",
    ] {
        let bytes = wat::parse_str(format!(
            r#"(module (func $pair (param i32 i64) (result i32 i64) local.get 0 local.get 1)
                (func (export "run") (param i32) (result i32 i64) {body}))"#
        ))
        .unwrap();
        let module = Module::new(&engine, &bytes).unwrap();
        let mut store = Store::new(&engine, ());
        store.set_fuel(BUDGET).unwrap();
        let function = Instance::new(&mut store, &module, &[])
            .unwrap()
            .get_typed_func::<u32, (u32, u64)>(&mut store, RUN)
            .unwrap();
        for input in [0, 1, u32::MAX] {
            store.set_fuel(BUDGET).unwrap();
            let expected = function.call(&mut store, input).unwrap();
            let mut results = [0; 2];
            let run = wasm_values(&bytes, RUN, &[input.into()], &mut [], BUDGET, &mut results);
            assert_eq!(run.status, OK, "{body}");
            assert_eq!(run.value, results.len() as u64);
            assert_eq!(results, [expected.0.into(), expected.1], "{body}");
            assert_eq!(run.consumed, BUDGET - store.get_fuel().unwrap(), "{body}");
        }
        assert_eq!(
            wasm_core(&bytes, RUN, &[0], &mut [], BUDGET).status,
            LINK_ERROR
        );
        let mut short = [42];
        let mismatch = wasm_values(&bytes, RUN, &[0], &mut [], BUDGET, &mut short);
        assert_eq!(
            (mismatch.status, mismatch.consumed, short),
            (LINK_ERROR, 0, [42])
        );
        let mut outputs = [42, 43];
        let trapped = wasm_values(&bytes, RUN, &[0], &mut [], 0, &mut outputs);
        assert_eq!((trapped.status, outputs), (OUT_OF_FUEL, [42, 43]));
    }
}

#[test]
fn incorrect_tuples_are_rejected_before_guest_execution() {
    let engine = engine();
    for body in [
        "block (result i32 i64) i32.const 1 end drop drop",
        "block (param i64) drop end",
        "i32.const 1 if (param i32) drop end",
        "i64.const 2 i32.const 1 if (param i64) (result i32) drop i32.const 1 end drop",
        "block (result i32 i64) block (result i64 i32) i64.const 2 i32.const 1 i32.const 0 br_table 0 1 end drop drop unreachable end drop drop",
        "i32.const 1 i64.const 2 loop (param i32 i64) drop drop i64.const 2 i32.const 1 br 0 end",
        "i64.const 1 i32.const 2 call $pair drop drop",
    ] {
        let bytes = wat::parse_str(format!(
            r#"(module (func $pair (param i32 i64) (result i32 i64) local.get 0 local.get 1)
                (func (export "run") {body}))"#
        ))
        .unwrap();
        assert!(Module::validate(&engine, &bytes).is_err(), "{body}");
        let run = wasm_core(&bytes, RUN, &[], &mut [], BUDGET);
        assert_eq!((run.status, run.consumed), (INVALID, 0), "{body}");
    }
}

#[test]
fn bulk_memory_preserves_overlap_bounds_and_segment_lifetime() {
    const MEMORY: &str = "memory";
    let bytes = wat::parse_str(
        r#"(module
        (memory (export "memory") 1)
        (data $active (i32.const 2) "initial")
        (data $passive "abcdefghijkl")
        (func (export "copy") (param i32 i32 i32)
            local.get 0 local.get 1 local.get 2 memory.copy)
        (func (export "fill") (param i32 i32 i32)
            local.get 0 local.get 1 local.get 2 memory.fill)
        (func (export "init") (param i32 i32 i32)
            local.get 0 local.get 1 local.get 2 memory.init $passive)
        (func (export "active") (param i32 i32 i32)
            local.get 0 local.get 1 local.get 2 memory.init $active)
        (func (export "drop") (param i32 i32 i32) data.drop $passive))"#,
    )
    .unwrap();
    let engine = engine();
    let module = Module::new(&engine, &bytes).unwrap();
    let mut store = Store::new(&engine, ());
    store.set_fuel(BUDGET).unwrap();
    let oracle = Instance::new(&mut store, &module, &[]).unwrap();
    let memory = oracle.get_memory(&mut store, MEMORY).unwrap();
    let mut image = vec![0; PAGE];
    let mut instance = wasm_open_core(&bytes, &mut image, BUDGET).unwrap();
    for (name, operands) in [
        ("init", [0, 0, 12]),
        ("copy", [1, 0, 11]),
        ("copy", [0, 1, 11]),
        ("copy", [65533, 0, 5]),
        ("copy", [0, 65532, 5]),
        ("copy", [65536, 65536, 0]),
        ("copy", [65537, 0, 0]),
        ("fill", [20, 0xfefe, 512]),
        ("fill", [65535, 0xaa, 2]),
        ("active", [0, 0, 1]),
        ("init", [0, 11, 2]),
        ("init", [65534, 0, 3]),
        ("drop", [0, 0, 0]),
        ("drop", [0, 0, 0]),
        ("init", [65536, 0, 0]),
        ("init", [0, 1, 0]),
        ("init", [0, 0, 1]),
    ] {
        store.set_fuel(BUDGET).unwrap();
        let function = oracle
            .get_typed_func::<(u32, u32, u32), ()>(&mut store, name)
            .unwrap();
        let reference = function.call(&mut store, operands.into());
        let actual = wasm_invoke(
            &mut instance,
            name,
            &operands.map(u64::from),
            &mut image,
            BUDGET,
            &mut [],
        );
        let expected = if let Err(err) = reference {
            assert_eq!(err.downcast_ref::<Trap>(), Some(&Trap::MemoryOutOfBounds));
            BOUNDS
        } else {
            OK
        };
        assert_eq!(actual.status, expected, "{name} {operands:?}");
        assert_eq!(
            actual.consumed,
            BUDGET - store.get_fuel().unwrap(),
            "{name} {operands:?}"
        );
        assert!(image == memory.data(&store), "{name} {operands:?}");
    }
}

#[test]
fn installed_callbacks_keep_owner_state_and_reject_partial_replacement() {
    const LIBRARY: &str = "dispatch";
    const INITIALIZER: &str = r#"(module
        (type $callback (func (param i32) (result i32)))
        (import "dispatch" "entries" (table 2 funcref))
        (func $f (type $callback)
            (if (result i32) (local.get 0)
                (then (call $helper (local.get 0))) (else (i32.const 17))))
        (func $helper (type $callback)
            (block (result i32)
                (br_table 0 1 (i32.add (local.get 0) (i32.const 2)) (local.get 0))))
        (elem (i32.const 1) func $f))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut owner = ScriptModule::new(
        &literals.engine,
        r#"module
          (type $callback (func (param i32) (result i32)))
          (table (export "entries") 1 2 funcref)
          (func (export "grow") (result i32) ref.null func i32.const 1 table.grow)
          (func (export "run") (param i32) (result i32)
            local.get 0 i32.const 1 call_indirect (type $callback)))"#,
        false,
    );
    owner.action(&mut literals, RETURN, r#"(invoke "grow") (i32.const 1))"#);
    let bytes = wat::parse_str(INITIALIZER).unwrap();
    let guest = Module::new(&literals.engine, &bytes).unwrap();
    owner.install_elements(LIBRARY, &bytes, &guest);
    const RUN_40: &str = r#"(invoke "run" (i32.const 40)) (i32.const 42))"#;
    owner.action(&mut literals, RETURN, RUN_40);
    owner.action(
        &mut literals,
        RETURN,
        r#"(invoke "run" (i32.const 0)) (i32.const 17))"#,
    );
    assert_eq!(
        wasm_share_table(&mut owner.instance.borrow_mut()).err(),
        Some(LINK_ERROR)
    );
    for (extra, status) in [
        ("(elem (i32.const 2) func $f)", BOUNDS),
        ("(func i32.const 1)", INVALID),
        ("(func $init)(start $init)", LINK_ERROR),
        ("(func (export \"unwanted\"))", LINK_ERROR),
    ] {
        let source = format!(
            "{} (elem (i32.const 1) funcref (ref.null func)) {extra})",
            INITIALIZER.strip_suffix(')').unwrap()
        );
        let bytes = wat::parse_str(source).unwrap();
        assert_eq!(
            wasm_install_elements(&mut owner.instance.borrow_mut(), LIBRARY, &bytes).err(),
            Some(status)
        );
        owner.action(&mut literals, RETURN, RUN_40);
    }
    let bytes = wat::parse_str(
        r#"(module
        (import "dispatch" "entries" (table 2 funcref))
        (elem (i32.const 1) funcref (ref.null func)))"#,
    )
    .unwrap();
    let guest = Module::new(&literals.engine, &bytes).unwrap();
    owner.install_elements(LIBRARY, &bytes, &guest);
    owner.action(
        &mut literals,
        TRAP,
        r#"(invoke "run" (i32.const 40)) "uninitialized element")"#,
    );
}

#[test]
fn table_only_library_preserves_private_table_offsets_and_limits() {
    const LIBRARY: &str = "host";
    let provider = wat::parse_str(r#"(module (table (export "dispatch") 2 3 funcref))"#).unwrap();
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut guest = ScriptModule::linked(
        &literals.engine,
        r#"module
          (type $t (func (result i32)))
          (import "host" "dispatch" (table $shared 1 4 funcref))
          (table $local 1 funcref)
          (func $a (type $t) i32.const 23)
          (func $b (type $t) i32.const 67)
          (elem (table $shared) (i32.const 0) func $a)
          (elem (table $local) (i32.const 0) func $b)
          (func (export "grow") (result i32) ref.null func i32.const 1 table.grow $shared)
          (func (export "call") (result i32 i32)
            i32.const 0 call_indirect $shared (type $t)
            i32.const 0 call_indirect $local (type $t)))"#,
        false,
        Some((LIBRARY, &provider)),
    );
    const CALL: &str = r#"(invoke "call") (i32.const 23) (i32.const 67))"#;
    guest.action(&mut literals, RETURN, CALL);
    guest.action(&mut literals, RETURN, r#"(invoke "grow") (i32.const 2))"#);
    guest.action(&mut literals, RETURN, r#"(invoke "grow") (i32.const -1))"#);
    guest.action(&mut literals, RETURN, CALL);
}

#[test]
fn immutable_function_imports_relocate_table_initializers_and_private_calls() {
    const MODULE: &str = "callback";
    const PROVIDER: &str = r#"(module
        (type $op (func (param i32) (result i32)))
        (global $f (export "target") (ref $op) (ref.func $inc))
        (func $inc (type $op) local.get 0 i32.const 9 i32.add)
        (func (export "apply") (type $op) local.get 0 global.get $f call_ref $op))"#;
    const CONSUMER: &str = r#"(module
        (type $unused (func))
        (type $op (func (param i32) (result i32)))
        (import "callback" "target" (global $f (ref $op)))
        (import "callback" "apply" (func $apply (type $op)))
        (table 1 (ref $op) (global.get $f))
        (func (export "run") (type $op)
           local.get 0 call $apply i32.const 0 table.get return_call_ref $op))"#;
    let provider = wat::parse_str(PROVIDER).unwrap();
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let text = CONSUMER.strip_prefix('(').unwrap();
    let mut guest = ScriptModule::linked(&literals.engine, text, false, Some((MODULE, &provider)));
    guest.action(
        &mut literals,
        RETURN,
        r#"(invoke "run" (i32.const 24)) (i32.const 42))"#,
    );
    for source in [
        r#"(module (type $unused (func)) (import "callback" "target" (global (ref $unused))))"#,
        r#"(module (type $op (func (param i32) (result i32))) (import "callback" "target" (global (mut (ref $op)))))"#,
    ] {
        let bytes = wat::parse_str(source).unwrap();
        let module = Module::new(&literals.engine, &bytes).unwrap();
        let library = Module::new(&literals.engine, &provider).unwrap();
        let mut linker = wasmtime::Linker::new(&literals.engine);
        let mut store = Store::new(&literals.engine, ());
        store.set_fuel(BUDGET).unwrap();
        let exports = Instance::new(&mut store, &library, &[]).unwrap();
        linker.instance(&mut store, MODULE, exports).unwrap();
        assert!(linker.instantiate(&mut store, &module).is_err());
        assert_eq!(
            wasm_link_core(&bytes, MODULE, &provider, &mut [], BUDGET).err(),
            Some(LINK_ERROR)
        );
    }
}

#[test]
fn recursive_groups_match_by_member_position_and_external_type_identity() {
    const LIBRARY: &str = "recursive";
    const PROVIDER: &str = r#"(module
      (type $outer (func (result i32)))
      (rec
        (type $apply (func (param (ref null $shape) (ref $outer)) (result i32)))
        (type $shape (struct (field (mut (ref null $apply))))))
      (func (export "apply") (type $apply) local.get 1 call_ref $outer))"#;
    // The consumer shifts both the recursive group and the callback.
    // Its second declaration of the callback resolves to the first.
    const CONSUMER: &str = r#"module
      (type $unused (func))
      (type $outer (func (result i32)))
      (type $alias (func (result i32)))
      (rec
        (type $apply (func (param (ref null $shape) (ref $alias)) (result i32)))
        (type $shape (struct (field (mut (ref null $apply))))))
      (import "recursive" "apply" (func $apply (type $apply)))
      (func $answer (type $outer) i32.const 42)
      (elem declare func $answer)
      (table funcref (elem $apply))
      (func (export "run") (result i32)
        ref.null $shape ref.func $answer i32.const 0 call_indirect (type $apply)))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let provider = wat::parse_str(PROVIDER).unwrap();
    let mut guest = ScriptModule::linked(
        &literals.engine,
        CONSUMER,
        false,
        Some((LIBRARY, &provider)),
    );
    guest.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 42))"#);
    for (original, replacement) in [
        ("(mut (ref null $apply))", "(ref null $apply)"),
        ("(ref null $apply)", "(ref $apply)"),
        ("(ref null $apply)", "(ref null $outer)"),
        ("(result i32)", "(result i64)"),
    ] {
        let source = PROVIDER.replacen(original, replacement, 1);
        let source = source.replace("local.get 1 call_ref $outer", "i32.const 42");
        let other = wat::parse_str(source).unwrap();
        let text = format!("({CONSUMER}");
        let bytes = wat::parse_str(&text).unwrap();
        let (oracle, actual) = instantiate_script(
            &literals.engine,
            &mut Store::new(&literals.engine, ()),
            &text,
            &bytes,
            &mut Vec::new(),
            Some((LIBRARY, &other)),
            None,
        );
        assert!(oracle.unwrap_err().downcast_ref::<Trap>().is_none());
        assert_eq!(actual.err(), Some(LINK_ERROR), "{replacement}");
    }
}

#[test]
fn recursive_group_members_keep_their_declared_form() {
    let engine = engine();
    for text in [
        "(module (rec (type (func (param (ref 2)))) (type (struct))) (type (func)))",
        "(module (type (struct)) (func (type 0)))",
        "(module (type (struct)) (func block (type 0) end))",
        "(module (type (struct)) (func ref.null 0 call_ref 0))",
        "(module (type (struct)) (table 1 funcref) (func i32.const 0 call_indirect (type 0)))",
        "(module (type (struct)) (global (ref null 0) (ref.null func)))",
        "(module (type (array i32)) (func ref.null 0 struct.get 0 0 drop))",
        "(module (type (array i32)) (func (type 0)))",
        "(module (type (array (ref i31))) (func i32.const 0 array.new_default 0 drop))",
        "(module (type (array (mut i8))) (type (array i16)) (func unreachable array.copy 0 1))",
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert!(Module::validate(&engine, &bytes).is_err(), "{text}");
        assert_eq!(wasm_validate_core(&bytes), INVALID, "{text}");
    }
}

#[test]
fn typed_callbacks_preserve_signature_identity_and_reject_host_words() {
    const SOURCE: &str = r#"(module
        (type $f (func (param i32) (result i32)))
        (type $same (func (param i32) (result i32)))
        (type $other (func (param i32) (result i64)))
        (func $inc (type $f) local.get 0 i32.const 1 i32.add)
        (func $wrong (type $other) local.get 0 i64.extend_i32_u)
        (elem declare func $inc $wrong)
        (global $target (ref $same) (ref.func $inc))
        (func $pair (result (ref $f) i32) global.get $target i32.const 41)
        (func $apply (export "apply") (param (ref $same) i32) (result i32)
            local.get 1 local.get 0 return_call_ref $f)
        (func (export "optional") (param (ref null $same)) (result i32)
            i32.const 0 local.get 0 call_ref $f)
        (func (export "run") (result i32) call $pair call $apply))"#;
    let bytes = wat::parse_str(SOURCE).unwrap();
    let engine = engine();
    let module = Module::new(&engine, &bytes).unwrap();
    let mut store = Store::new(&engine, ());
    store.set_fuel(BUDGET).unwrap();
    let function = Instance::new(&mut store, &module, &[])
        .unwrap()
        .get_typed_func::<(), u32>(&mut store, RUN)
        .unwrap();
    store.set_fuel(BUDGET).unwrap();
    let expected = function.call(&mut store, ()).unwrap();
    let actual = wasm_core(&bytes, RUN, &[], &mut [], BUDGET);
    assert_eq!((actual.status, actual.value), (OK, expected.into()));
    assert_eq!(actual.consumed, BUDGET - store.get_fuel().unwrap());
    for raw in [0, 1, 2, u64::MAX] {
        let refused = wasm_core(&bytes, "apply", &[raw, 0], &mut [], BUDGET);
        assert_eq!((refused.status, refused.consumed), (LINK_ERROR, 0));
        let nullable = wasm_core(&bytes, "optional", &[raw], &mut [], BUDGET);
        assert_eq!(
            nullable.status,
            if raw == 0 { NULL_REFERENCE } else { LINK_ERROR }
        );
    }
    for bad in [
        SOURCE.replace("(ref.func $inc)", "(ref.func $wrong)"),
        SOURCE.replace("(ref.func $inc)", "(ref.null $f)"),
        SOURCE.replace("return_call_ref $f", "return_call_ref $other"),
        SOURCE.replace("global.get $target", "ref.null $same"),
    ] {
        let bytes = wat::parse_str(bad).unwrap();
        assert!(Module::validate(&engine, &bytes).is_err());
        assert_eq!(wasm_validate_core(&bytes), INVALID);
    }
}

#[test]
fn indirect_call_traps_and_global_state_match_across_invocations() {
    let bytes = wat::parse_str(
        r#"(module
        (type $first (func (param i32) (result i32)))
        (type $same (func (param i32) (result i32)))
        (global $counter (mut i32) (i32.const 2))
        (func $init i32.const 7 global.set $counter)
        (start $init)
        (func $increment (type $first)
            global.get $counter local.get 0 i32.add global.set $counter global.get $counter)
        (func $wrong (param i32) (result i64) i64.const 42)
        (table $unused funcref (elem $wrong))
        (table $active 3 funcref)
        (elem (table $active) (i32.const 0) func $increment $wrong)
        (func (export "run") (param i32) (result i32)
            i32.const 2 local.get 0 call_indirect $active (type $same)))"#,
    )
    .unwrap();
    let engine = engine();
    let module = Module::new(&engine, &bytes).unwrap();
    let mut store = Store::new(&engine, ());
    store.set_fuel(BUDGET).unwrap();
    let function = Instance::new(&mut store, &module, &[])
        .unwrap()
        .get_typed_func::<u32, u32>(&mut store, RUN)
        .unwrap();
    let mut instance = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
    for index in [0, 1, 0, 2, 0, 3, u32::MAX, 0] {
        store.set_fuel(BUDGET).unwrap();
        let result = function.call(&mut store, index);
        let mut output = [0];
        let actual = wasm_invoke(
            &mut instance,
            RUN,
            &[index.into()],
            &mut [],
            BUDGET,
            &mut output,
        );
        match result {
            Ok(value) => assert_eq!((actual.status, output[0]), (OK, value.into())),
            Err(err) => {
                let expected = match err.downcast_ref::<Trap>().unwrap() {
                    Trap::BadSignature => BAD_SIGNATURE,
                    Trap::IndirectCallToNull => NULL_ELEMENT,
                    Trap::TableOutOfBounds => TABLE_BOUNDS,
                    trap => panic!("{trap}"),
                };
                assert_eq!(actual.status, expected);
            }
        }
        assert_eq!(actual.consumed, BUDGET - store.get_fuel().unwrap());
    }
}

#[test]
fn guest_growth_exposes_zeroed_pages_and_honors_both_limits() {
    let bytes = wat::parse_str(
        r#"(module
        (memory 1 3)
        (func (export "read") (result i32) i32.const 65536 i32.load)
        (func (export "grow") (param i32) (result i32 i32)
            local.get 0 memory.grow memory.size))"#,
    )
    .unwrap();
    for pages in [2, 4] {
        let mut memory = vec![0xff; PAGE * pages];
        let mut instance = wasm_open_core(&bytes, &mut memory, BUDGET).unwrap();
        let mut value = [1];
        let before = wasm_invoke(&mut instance, "read", &[], &mut memory, BUDGET, &mut value);
        assert_eq!(before.status, BOUNDS);
        let mut size = 1;
        for delta in [0, 1, u32::MAX, 1, 1] {
            let mut pair = [0; 2];
            let run = wasm_invoke(
                &mut instance,
                "grow",
                &[delta.into()],
                &mut memory,
                BUDGET,
                &mut pair,
            );
            assert_eq!(run.status, OK);
            if size + u64::from(delta) <= pages.min(3) as u64 {
                assert_eq!(pair[0], size);
                size += u64::from(delta);
            } else {
                assert_eq!(pair[0], u64::from(u32::MAX));
            }
            assert_eq!(pair[1], size);
        }
        assert_eq!(
            wasm_invoke(&mut instance, "read", &[], &mut memory, BUDGET, &mut value).status,
            OK
        );
        assert_eq!(value, [0]);
        let end = PAGE * size as usize;
        assert!(memory[PAGE..end].iter().all(|&v| v == 0));
        assert!(memory[end..].iter().all(|&v| v == 0xff));
    }
    let bad_data = wat::parse_str(r#"(module (memory 1 2) (data (i32.const 65536) "x"))"#).unwrap();
    assert_eq!(
        wasm_open_core(&bad_data, &mut vec![0; PAGE * 2], BUDGET).err(),
        Some(BOUNDS)
    );
}

#[test]
fn scalar_arithmetic_and_conversion_edges_match() {
    let engine = engine();
    for (ty, expr) in [
        ("f32", "f32.const -0.5 f32.nearest"),
        ("f64", "f64.const 2.5 f64.nearest"),
        ("f64", "f64.const -3.5 f64.nearest"),
        ("f64", "f64.const 0x1p-1074 f64.ceil"),
        ("f32", "f32.const -0x1p-149 f32.floor"),
        ("f32", "f32.const 0x1p-149 f32.sqrt"),
        ("f64", "f64.const 0x1p-1074 f64.sqrt"),
        ("f64", "f64.const -0 f64.const 0 f64.min"),
        ("f32", "f32.const -0 f32.const 0 f32.max"),
        ("f32", "f32.const 1 f32.const -0 f32.div"),
        ("f64", "f64.const 3 f64.const 0.5 f64.mul f64.trunc"),
        ("i64", "f64.const 0x1.fffffffffffffp63 i64.trunc_f64_u"),
        ("i64", "f64.const 0x1p64 i64.trunc_f64_u"),
        ("i64", "f32.const nan i64.trunc_f32_s"),
        ("i32", "f64.const -0.999 i32.trunc_f64_u"),
        ("i32", "f64.const -2147483648.5 i32.trunc_f64_s"),
        ("i32", "f32.const nan i32.trunc_sat_f32_s"),
        ("i64", "f64.const inf i64.trunc_sat_f64_u"),
        ("f32", "i64.const 0x8000008000000001 f32.convert_i64_u"),
        ("f64", "i64.const -1 f64.convert_i64_u"),
        ("f64", "i64.const -1 f64.convert_i64_s"),
    ] {
        let bytes =
            wat::parse_str(format!(r#"(func (export "run") (result {ty}) {expr})"#)).unwrap();
        let module = Module::new(&engine, &bytes).unwrap();
        let mut store = Store::new(&engine, ());
        store.set_fuel(BUDGET).unwrap();
        let mut result = [Val::I32(0)];
        let oracle = Instance::new(&mut store, &module, &[])
            .unwrap()
            .get_func(&mut store, RUN)
            .unwrap()
            .call(&mut store, &[], &mut result);
        let actual = wasm_core(&bytes, RUN, &[], &mut [], BUDGET);
        match oracle {
            Ok(()) => assert_eq!(
                (actual.status, actual.value),
                (OK, raw(&result[0])),
                "{expr}"
            ),
            Err(err) => match err.downcast_ref::<Trap>().unwrap() {
                Trap::IntegerOverflow => assert_eq!(actual.status, OVERFLOW, "{expr}"),
                Trap::BadConversionToInteger => assert_eq!(actual.status, BAD_CONVERSION, "{expr}"),
                trap => panic!("{expr} {trap}"),
            },
        }
        assert_eq!(
            actual.consumed,
            BUDGET - store.get_fuel().unwrap(),
            "{expr}"
        );
    }
}

#[test]
fn unaligned_scalar_accesses_match_traps_images_and_fuel() {
    const MEMORY: &str = "mem";
    let engine = engine();
    for (ty, store_op, load_op, word) in [
        ("i32", "store8", "load8_s", "-2"),
        ("i32", "store16", "load16_u", "-3"),
        ("i32", "store", "load", "0x80000000"),
        ("i64", "store8", "load8_s", "-5"),
        ("i64", "store8", "load8_u", "-6"),
        ("i64", "store16", "load16_s", "-7"),
        ("i64", "store16", "load16_u", "-8"),
        ("i64", "store32", "load32_s", "-9"),
        ("i64", "store32", "load32_u", "-10"),
        ("i64", "store", "load", "0xfedcba9876543210"),
        ("f32", "store", "load", "-nan:0x200000"),
        ("f64", "store", "load", "nan:0x4000000000000"),
    ] {
        let bytes = wat::parse_str(format!(
            r#"(module (memory (export "mem") 1 1)
            (func (export "run") (param i32) (result {ty})
              ({ty}.{store_op} offset=1 align=1 (local.get 0) ({ty}.const {word}))
              ({ty}.{load_op} offset=1 align=1 (local.get 0)))
            (func (export "overflow") (param i32) (result {ty})
              ({ty}.{load_op} offset=65536 align=1 (local.get 0))))"#
        ))
        .unwrap();
        let module = Module::new(&engine, &bytes).unwrap();
        let mut store = Store::new(&engine, ());
        let oracle = Instance::new(&mut store, &module, &[]).unwrap();
        let memory = oracle.get_memory(&mut store, MEMORY).unwrap();
        let mut image = vec![0; PAGE];
        let mut instance = wasm_open_core(&bytes, &mut image, BUDGET).unwrap();
        for (name, address) in [(RUN, 0), (RUN, 65532), (RUN, -1), ("overflow", 0)] {
            store.set_fuel(BUDGET).unwrap();
            let mut output = [Val::I32(0)];
            let result = oracle.get_func(&mut store, name).unwrap().call(
                &mut store,
                &[Val::I32(address)],
                &mut output,
            );
            let mut value = [0];
            let actual = wasm_invoke(
                &mut instance,
                name,
                &[address as u64],
                &mut image,
                BUDGET,
                &mut value,
            );
            if let Err(err) = result {
                assert_eq!(err.downcast_ref::<Trap>(), Some(&Trap::MemoryOutOfBounds));
                assert_eq!(actual.status, BOUNDS);
            } else {
                assert_eq!(actual.status, OK);
                assert_eq!(value, [raw(&output[0])]);
            }
            assert_eq!(
                actual.consumed,
                BUDGET - store.get_fuel().unwrap(),
                "{ty}.{store_op} {address}"
            );
            assert!(image == memory.data(&store), "{ty}.{store_op} {address}");
        }
    }
}

#[test]
fn scalar_calls_reset_locals_and_discard_trapped_stacks() {
    let bytes = wat::parse_str(
        r#"(module
            (func $poison (local i64)
              i64.const -1 local.set 0
              i64.const 7 unreachable)
            (func (export "scalar") (param i32) (result i64) (local i64)
              local.get 0 if call $poison end
              local.get 1
              i64.const 42 local.set 1)
            (func (export "void") (local i32 i64)
              i64.const -1 local.set 1)
            (func (export "tuple") (result i32 i64) (local i32 i64)
              local.get 0 local.get 1))"#,
    )
    .unwrap();
    let mut instance = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
    for (name, args, count, status) in [
        ("scalar", &[0][..], 1, OK),
        ("scalar", &[0], 1, OK),
        ("void", &[], 0, OK),
        ("scalar", &[1], 1, UNREACHABLE),
        ("scalar", &[0], 1, OK),
        ("tuple", &[], 2, OK),
        ("scalar", &[0], 1, OK),
    ] {
        let mut output = [u64::MAX; 2];
        let run = wasm_invoke(
            &mut instance,
            name,
            args,
            &mut [],
            BUDGET,
            &mut output[..count],
        );
        assert_eq!(run.status, status, "{name}");
        let written = if status == OK { count } else { 0 };
        assert!(output[..written].iter().all(|&v| v == 0));
        assert!(output[written..].iter().all(|&v| v == u64::MAX));
    }
}

#[test]
fn reusable_core_runs_start_once_and_keeps_memory_after_traps() {
    let bytes = wat::parse_str(
        r#"(module
      (memory 1)
      (data (i32.const 0) "a")
      (func $start (i32.store8 (i32.const 0) (i32.add (i32.load8_u (i32.const 0)) (i32.const 1))))
      (start $start)
      (func (export "set") (param f32 f64)
        (f32.store (i32.const 1) (local.get 0))
        (f64.store (i32.const 5) (local.get 1))
        (i64.store32 (i32.const 65534) (i64.const -1)))
      (func (export "read") (result i64 f32 f64)
        (i64.load8_s (i32.const 0)) (f32.load (i32.const 1)) (f64.load (i32.const 5))))"#,
    )
    .unwrap();
    let mut image = vec![0; PAGE];
    assert_eq!(
        wasm_open_core(&bytes, &mut image, 0).err(),
        Some(OUT_OF_FUEL)
    );
    let mut instance = wasm_open_core(&bytes, &mut image, BUDGET).unwrap();
    assert_eq!(image[0], b'b');
    image[0] = 0xff;
    let params = [0x7fa00000, 0xfff4000000000000];
    let trapped = wasm_invoke(&mut instance, "set", &params, &mut image, BUDGET, &mut []);
    assert_eq!(trapped.status, BOUNDS);
    assert_eq!(image[PAGE - 1], 0);
    let mut output = [0; 3];
    for (name, mem, status) in [
        ("missing", PAGE, LINK_ERROR),
        ("read", 0, LINK_ERROR),
        ("read", PAGE, OK),
        ("read", PAGE, OK),
    ] {
        let run = wasm_invoke(
            &mut instance,
            name,
            &[],
            &mut image[..mem],
            BUDGET,
            &mut output,
        );
        assert_eq!(run.status, status);
        if status == OK {
            assert_eq!(run.value, output.len() as u64);
            assert_eq!(output, [u64::MAX, params[0], params[1]]);
        } else {
            assert_eq!(run.consumed, 0);
            assert_eq!(output, [0; 3]);
        }
    }
}

// The pinned scripts at WebAssembly/spec c92c47aa986f7e88a1bf355a17aaeeaa401f23ca
// use a restricted action grammar. Fail on extra directives, unexpected
// shapes or changed counts.
fn bits(value: &str, narrow: bool) -> u64 {
    const HEX: u32 = 16;
    let digits = value.trim_start_matches(['-', '+']).replace('_', "");
    let magnitude = digits.strip_prefix("0x").map_or_else(
        || digits.parse::<u64>().unwrap(),
        |hex| u64::from_str_radix(hex, HEX).unwrap(),
    );
    let n = if value.starts_with('-') {
        magnitude.wrapping_neg()
    } else {
        magnitude
    };
    if narrow { u64::from(n as u32) } else { n }
}

const I32_CONST: &str = "i32.const";
const I64_CONST: &str = "i64.const";
const F32_CONST: &str = "f32.const";
const F64_CONST: &str = "f64.const";
const V128_CONST: &str = "v128.const";
const VECTOR_WORDS: usize = 2;
const REF_EXTERN: &str = "ref.extern ";
const EXTERNAL_VALUE: &str = "ref.extern";
const REF_HOST: &str = "ref.host ";
const REF_NULL_FUNC: &str = "ref.null func";
const REF_NULL_EXTERN: &str = "ref.null extern";
const REF_NULL_NOEXTERN: &str = "ref.null noextern";
const REF_NULL_NOFUNC: &str = "ref.null nofunc";
const REF_NULL_ANY: &str = "ref.null any";
const REF_NULL_NONE: &str = "ref.null none";
const REF_NULL_EXN: &str = "ref.null exn";
const REF_NULL_NOEXN: &str = "ref.null noexn";
const REF_NULL: &str = "ref.null";
const REF_FUNC: &str = "ref.func";
const REF_I31: &str = "ref.i31";
const REF_STRUCT: &str = "ref.struct";
const REF_ARRAY: &str = "ref.array";
const REF_EQ: &str = "ref.eq";
const MALFORMED: &str = "assert_malformed";
const RETURN: &str = "assert_return";
const TRAP: &str = "assert_trap";
const EXCEPTION: &str = "assert_exception";
const ACCESS: &str = "\"out of bounds memory access\"";
const TABLE_ACCESS: &str = "\"out of bounds table access\"";
const EXHAUSTION: &str = "assert_exhaustion";
const INVOKE: &str = "invoke";
const CALL: &str = "(invoke ";
const GET: &str = "(get ";
const UNREACHABLE_CODE: &str = "\"unreachable\"";

struct Literals {
    engine: Engine,
    floats: HashMap<String, Val>,
}

impl Literals {
    fn parse(&mut self, literal: &str) -> Val {
        let (ty, value) = literal.split_once(' ').unwrap();
        match ty {
            I32_CONST => Val::I32(bits(value.trim(), true) as i32),
            I64_CONST => Val::I64(bits(value.trim(), false) as i64),
            // Use the existing WAT parser for the exact hexadecimal
            // significands, NaN payloads and signed zeros in the scripts.
            F32_CONST | F64_CONST | V128_CONST => {
                *self.floats.entry(literal.into()).or_insert_with(|| {
                    let ty = ty.split_once('.').unwrap().0;
                    let text = format!(r#"(func (export "run") (result {ty}) ({literal}))"#);
                    let module = Module::new(&self.engine, text).unwrap();
                    let mut store = Store::new(&self.engine, ());
                    store.set_fuel(BUDGET).unwrap();
                    let mut result = [Val::I32(0)];
                    Instance::new(&mut store, &module, &[])
                        .unwrap()
                        .get_func(&mut store, RUN)
                        .unwrap()
                        .call(&mut store, &[], &mut result)
                        .unwrap();
                    result[0]
                })
            }
            _ => panic!("{literal}"),
        }
    }
}

fn raw(value: &Val) -> u64 {
    match *value {
        Val::I32(v) => u64::from(v as u32),
        Val::I64(v) => v as u64,
        Val::F32(v) => v.into(),
        Val::F64(v) => v,
        _ => panic!("expected a scalar"),
    }
}

fn image_size(text: &str, module: &Module) -> usize {
    const GROW: &str = "memory.grow";
    // Maximum reached by the first module in memory_grow.wast.
    const GROW_SCRIPT_CAPACITY: usize = 804;
    if text.contains(GROW) {
        return PAGE * GROW_SCRIPT_CAPACITY;
    }
    let initial = module
        .resources_required()
        .max_initial_memory_size
        .unwrap_or(0);
    // An importer may grow an exported memory even when the original
    // module contains no growth instruction of its own.
    let pages = module
        .exports()
        .filter_map(|item| match item.ty() {
            wasmtime::ExternType::Memory(m) => m.maximum(),
            _ => None,
        })
        .filter(|&n| n <= GROW_SCRIPT_CAPACITY as u64)
        .fold(initial, u64::max);
    assert!(pages <= GROW_SCRIPT_CAPACITY as u64);
    PAGE * pages as usize
}

// The same line can contain multiple directives, and a nested binary
// module can start at column zero. Ignore delimiters in strings and comments.
fn directives(source: &str) -> Vec<&str> {
    let mut forms = Vec::new();
    let mut bytes = source.bytes().enumerate().peekable();
    let mut depth = 0usize;
    let mut comment = 0usize;
    let mut start = 0;
    while let Some((i, byte)) = bytes.next() {
        match byte {
            b'(' if bytes.next_if(|(_, b)| *b == b';').is_some() => comment += 1,
            b';' if comment > 0 && bytes.next_if(|(_, b)| *b == b')').is_some() => comment -= 1,
            _ if comment > 0 => {}
            b';' if bytes.next_if(|(_, b)| *b == b';').is_some() => {
                bytes.find(|(_, b)| *b == b'\n');
            }
            b'"' => loop {
                match bytes.next().unwrap().1 {
                    b'"' => break,
                    b'\\' => {
                        bytes.next().unwrap();
                    }
                    _ => {}
                }
            },
            b'(' => {
                if depth == 0 {
                    start = i + 1;
                }
                depth += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    forms.push(&source[start..=i]);
                }
            }
            _ => assert!(depth > 0 || byte.is_ascii_whitespace(), "{}", &source[i..]),
        }
    }
    assert_eq!((depth, comment), (0, 0));
    forms
}

const QUOTE: &str = "(module quote";

fn script_binary(module: &str) -> Result<Vec<u8>, String> {
    // Decode WAST string escapes with the same WAT lexer used by Wasmtime.
    if let Some(strings) = module.strip_prefix(QUOTE) {
        let source =
            wat::parse_str(format!("(module binary {strings}")).map_err(|e| e.to_string())?;
        let text = std::str::from_utf8(&source).map_err(|e| e.to_string())?;
        // The wat lexer accepts consecutive separators in Unicode escapes.
        // In quoted text each separator must be between hexadecimal digits.
        const UNICODE: &str = r"\u{";
        const ESCAPED_BACKSLASH: &str = r"\\";
        for part in text.split(ESCAPED_BACKSLASH) {
            for escape in part.split(UNICODE).skip(1) {
                if let Some((digits, _)) = escape.split_once('}')
                    && digits.split('_').any(str::is_empty)
                {
                    return Err("empty digit group in a Unicode escape".into());
                }
            }
        }
        let bytes = wat::parse_str(text).map_err(|e| e.to_string())?;
        // wat can move a later import ahead of a tag definition while
        // encoding. Check the original field order before using its binary.
        const IMPORT: &str = "(import";
        const IMPORT_KEYWORD: &str = "import";
        const TAG: &str = "(tag";
        const MODULE: &str = "(module";
        const DEFINITION_KINDS: [&str; 5] = ["func", "table", "memory", "global", "tag"];
        if text.contains(IMPORT) && text.contains(TAG) {
            let fields = text
                .trim()
                .strip_prefix(MODULE)
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(text);
            let mut defined = false;
            for field in directives(fields) {
                let keyword = field
                    .trim_start()
                    .split([' ', '\t', '\n', '\r', '(', ')'])
                    .next()
                    .unwrap();
                if keyword == IMPORT_KEYWORD || field.contains(IMPORT) {
                    if defined {
                        return Err("import follows a definition".into());
                    }
                } else if DEFINITION_KINDS.contains(&keyword) {
                    defined = true;
                }
            }
        }
        return Ok(bytes);
    }
    wat::parse_str(module).map_err(|e| e.to_string())
}

fn asserted_module(rest: &str) -> &str {
    // Keep the module's own string literals, including quoted export names.
    let (prefix, _) = rest.rsplit_once('"').unwrap();
    prefix.rsplit_once('"').unwrap().0.trim()
}

fn rejection(engine: &Engine, kind: &str, rest: &str) {
    let module = asserted_module(rest);
    let bytes = match script_binary(module) {
        Ok(bytes) => bytes,
        Err(_) if kind == MALFORMED && module.starts_with(QUOTE) => return,
        Err(err) => panic!("{module}\n{err}"),
    };
    assert!(Module::validate(engine, &bytes).is_err(), "{module}");
    assert_eq!(wasm_validate_core(&bytes), INVALID, "{module}");
    let mut memory = vec![0; PAGE];
    assert!(
        wasm_open_core(&bytes, &mut memory, BUDGET).is_err(),
        "{module}"
    );
}

// The WAT crate rejects raw bidirectional control characters, including
// those deliberately used in quoted export names. Spell the same scalars
// with WAT Unicode escapes so the encoded UTF-8 bytes remain identical.
fn parse_named(text: &str) -> Vec<u8> {
    if text.is_ascii() {
        return wat::parse_str(text).unwrap();
    }
    let mut escaped = String::new();
    for ch in text.chars() {
        if ch.is_ascii() {
            escaped.push(ch);
        } else {
            escaped.extend(ch.escape_unicode());
        }
    }
    wat::parse_str(escaped).unwrap()
}

fn invocation_name(text: &str) -> (std::borrow::Cow<'_, str>, &str) {
    let mut bytes = text.bytes().enumerate();
    assert_eq!(bytes.next().unwrap().1, b'"');
    let mut escaped = false;
    while let Some((index, b)) = bytes.next() {
        if b == b'\\' {
            bytes.next().unwrap();
            escaped = true;
        } else if b == b'"' {
            let name = if escaped {
                let raw = parse_named(&format!("(module binary {})", &text[..=index]));
                String::from_utf8(raw).unwrap().into()
            } else {
                text[1..index].into()
            };
            return (name, &text[index + 1..]);
        }
    }
    panic!("unterminated export name in {text}");
}

const EITHER: &str = "either";
const CANONICAL: &str = "nan:canonical";
const ARITHMETIC: &str = "nan:arithmetic";

fn matches_nan(ty: &str, value: &str, bits: u64) -> bool {
    const NAN32: u64 = 0x7fc00000;
    const NAN64: u64 = 0x7ff8000000000000;
    const SIGN32: u64 = 1 << 31;
    const SIGN64: u64 = 1 << 63;
    let (sign, quiet) = match ty {
        F32_CONST => (SIGN32, NAN32),
        F64_CONST => (SIGN64, NAN64),
        _ => panic!("{ty}"),
    };
    match value {
        CANONICAL => bits & !sign == quiet,
        ARITHMETIC => bits & quiet == quiet,
        _ => false,
    }
}

fn vector_matches(literals: &mut Literals, value: &str, oracle: u128, actual: u128) -> bool {
    const F32X4: &str = "f32x4";
    const F64X2: &str = "f64x2";
    const NAN_CLASS: &str = "nan:";
    if let Some(choices) = value.strip_prefix(EITHER) {
        // Both engines must match the same permitted result.
        return directives(choices).into_iter().any(|choice| {
            vector_matches(literals, choice.strip_suffix(')').unwrap(), oracle, actual)
        });
    }
    if !value.contains(NAN_CLASS) {
        let Val::V128(expected) = literals.parse(value) else {
            panic!("{value}")
        };
        return actual == expected.as_u128() && actual == oracle;
    }
    // NaN requirements are lane-specific. Keep exact checks for the
    // other lanes even when one lane permits multiple representations.
    let mut tokens = value.split_whitespace();
    assert_eq!(tokens.next(), Some(V128_CONST), "{value}");
    let (ty, width) = match tokens.next() {
        Some(F32X4) => (F32_CONST, u32::BITS),
        Some(F64X2) => (F64_CONST, u64::BITS),
        _ => panic!("{value}"),
    };
    let mask = (1_u128 << width) - 1;
    for lane in 0..u128::BITS / width {
        let shift = lane * width;
        let expected = tokens.next().unwrap();
        let a = ((oracle >> shift) & mask) as u64;
        let b = ((actual >> shift) & mask) as u64;
        if matches!(expected, CANONICAL | ARITHMETIC) {
            if !matches_nan(ty, expected, a) || !matches_nan(ty, expected, b) {
                return false;
            }
        } else if a != b || a != raw(&literals.parse(&format!("{ty} {expected}"))) {
            return false;
        }
    }
    tokens.next().is_none()
}

fn check_value(
    literals: &mut Literals,
    store: &mut Store<()>,
    expected: &str,
    output: Val,
    actual: u64,
    line: &str,
) {
    let literal = expected
        .strip_prefix('(')
        .unwrap()
        .strip_suffix(')')
        .unwrap();
    if matches!(literal, REF_STRUCT | REF_ARRAY | REF_EQ) {
        let Val::AnyRef(Some(r)) = output else {
            panic!("{line}")
        };
        let matches = match literal {
            REF_STRUCT => r.is_struct(store),
            REF_ARRAY => r.is_array(store),
            _ => r.is_eqref(store),
        };
        assert!(matches.unwrap(), "{line}");
        assert_ne!(actual, 0, "{line}");
        return;
    }
    if literal == REF_I31 {
        let Val::AnyRef(Some(r)) = output else {
            panic!("{line}")
        };
        let payload = r.unwrap_i31(store).unwrap().get_u32();
        assert_eq!(actual, I31_MARKER | u64::from(payload), "{line}");
        return;
    }
    if literal == EXTERNAL_VALUE {
        assert!(matches!(output, Val::ExternRef(Some(_))), "{line}");
        assert_ne!(actual, 0, "{line}");
        return;
    }
    if let Some(id) = literal
        .strip_prefix(REF_EXTERN)
        .or_else(|| literal.strip_prefix(REF_HOST))
    {
        let r = match output {
            Val::ExternRef(Some(r)) if literal.starts_with(REF_EXTERN) => r,
            Val::AnyRef(Some(r)) if literal.starts_with(REF_HOST) => {
                ExternRef::convert_any(&mut *store, r).unwrap()
            }
            _ => panic!("{line}"),
        };
        let expected = bits(id, true);
        assert_eq!(
            r.data(store).unwrap().unwrap().downcast_ref::<u64>(),
            Some(&expected),
            "{line}"
        );
        assert_eq!(actual, expected + 1, "{line}");
        return;
    }
    if matches!(
        literal,
        REF_NULL_FUNC
            | REF_NULL_NOFUNC
            | REF_NULL_EXTERN
            | REF_NULL_NOEXTERN
            | REF_NULL_ANY
            | REF_NULL_NONE
            | REF_NULL_EXN
            | REF_NULL_NOEXN
            | REF_NULL
            | REF_FUNC
    ) {
        assert!(
            matches!(
                (literal, output),
                (
                    REF_NULL_FUNC | REF_NULL_NOFUNC | REF_NULL,
                    Val::FuncRef(None)
                ) | (
                    REF_NULL_EXTERN | REF_NULL_NOEXTERN | REF_NULL,
                    Val::ExternRef(None)
                ) | (REF_NULL_ANY | REF_NULL_NONE | REF_NULL, Val::AnyRef(None))
                    | (REF_NULL_EXN | REF_NULL_NOEXN | REF_NULL, Val::ExnRef(None))
                    | (REF_FUNC, Val::FuncRef(Some(_)))
            ),
            "{line}"
        );
        assert_eq!(actual != 0, literal == REF_FUNC, "{line}");
        return;
    }
    let (ty, value) = literal.split_once(' ').unwrap();
    if matches!(value.trim(), CANONICAL | ARITHMETIC) {
        assert!(
            matches!(
                (ty, output),
                (F32_CONST, Val::F32(_)) | (F64_CONST, Val::F64(_))
            ),
            "{line}"
        );
        for bits in [actual, raw(&output)] {
            assert!(matches_nan(ty, value.trim(), bits), "{line}");
        }
    } else {
        let value = literals.parse(literal);
        assert_eq!(
            std::mem::discriminant(&value),
            std::mem::discriminant(&output),
            "{line}"
        );
        assert_eq!(raw(&value), raw(&output), "{line}");
        assert_eq!(actual, raw(&output), "{line}");
    }
}

fn instantiate_script(
    engine: &Engine,
    store: &mut Store<()>,
    text: &str,
    bytes: &[u8],
    memory: &mut Vec<u8>,
    provider: Option<(&str, &[u8])>,
    secondary: Option<(&str, &[u8])>,
) -> (wasmtime::Result<Instance>, Result<CoreInstance, u64>) {
    let module = Module::new(engine, bytes).unwrap();
    memory.resize(image_size(text, &module), 0);
    store.set_fuel(BUDGET).unwrap();
    if let Some((name, library)) = provider {
        let exports = Module::new(engine, library).unwrap();
        let source = Instance::new(&mut *store, &exports, &[]).unwrap();
        let mut linker = wasmtime::Linker::new(engine);
        linker.instance(&mut *store, name, source).unwrap();
        let required = image_size("", &exports);
        memory.resize(memory.len().max(required), 0);
        let actual = if let Some((label, functions)) = secondary {
            let aux = Module::new(engine, functions).unwrap();
            let extra = Instance::new(&mut *store, &aux, &[]).unwrap();
            linker.instance(&mut *store, label, extra).unwrap();
            wasm_link_libraries(bytes, name, library, label, functions, memory, BUDGET)
        } else {
            wasm_link_core(bytes, name, library, memory, BUDGET)
        };
        (linker.instantiate(store, &module), actual)
    } else {
        assert!(secondary.is_none());
        (
            Instance::new(store, &module, &[]),
            wasm_open_core(bytes, memory, BUDGET),
        )
    }
}

struct ScriptStore {
    store: Store<()>,
    memory: Vec<u8>,
    shared: Option<CoreStore>,
}

struct ScriptModule<'a> {
    family: Rc<RefCell<ScriptStore>>,
    oracle: Instance,
    instance: Rc<RefCell<CoreInstance>>,
    member: Option<u64>,
    isolated: HashMap<&'a str, Vec<u8>>,
    bytes: Vec<u8>,
}

impl<'a> ScriptModule<'a> {
    fn new(engine: &Engine, text: &'a str, isolate: bool) -> Self {
        Self::linked(engine, text, isolate, None)
    }

    fn linked(
        engine: &Engine,
        text: &'a str,
        isolate: bool,
        provider: Option<(&str, &[u8])>,
    ) -> Self {
        Self::with_libraries(engine, text, isolate, provider, None)
    }

    fn with_libraries(
        engine: &Engine,
        text: &'a str,
        isolate: bool,
        provider: Option<(&str, &[u8])>,
        secondary: Option<(&str, &[u8])>,
    ) -> Self {
        const EXPORT: &str = "(func (export \"";
        let source = format!("({text}");
        let bytes = if source.starts_with(QUOTE) {
            script_binary(&source).unwrap()
        } else {
            parse_named(&source)
        };
        let mut store = Store::new(engine, ());
        let mut memory = Vec::new();
        let (oracle, instance) = instantiate_script(
            engine,
            &mut store,
            text,
            &bytes,
            &mut memory,
            provider,
            secondary,
        );
        let oracle = oracle.unwrap();
        let instance = instance.unwrap_or_else(|status| panic!("open failed {status}: {text}"));
        let mut isolated = HashMap::new();
        if isolate {
            for line in text.lines().map(str::trim) {
                if let Some(rest) = line.strip_prefix(EXPORT) {
                    let (name, _) = rest.split_once('"').unwrap();
                    let bytes = wat::parse_str(format!("(module {line})")).unwrap();
                    assert!(isolated.insert(name, bytes).is_none());
                }
            }
        }
        Self {
            family: Rc::new(RefCell::new(ScriptStore {
                store,
                memory,
                shared: None,
            })),
            oracle,
            instance: Rc::new(RefCell::new(instance)),
            member: None,
            isolated,
            bytes,
        }
    }

    fn attach(&self, name: &str, bytes: Vec<u8>, module: &Module) -> Self {
        self.attach_peer(name, None, bytes, module)
    }

    fn attach_peer(
        &self,
        name: &str,
        peer: Option<(&str, &Self)>,
        bytes: Vec<u8>,
        module: &Module,
    ) -> Self {
        let (oracle, member) = self.try_attach(name, peer, &bytes, module);
        Self {
            family: Rc::clone(&self.family),
            oracle: oracle.unwrap(),
            instance: Rc::clone(&self.instance),
            member: Some(member.unwrap_or_else(|e| panic!("failed to attach {name}: {e}"))),
            isolated: HashMap::new(),
            bytes,
        }
    }

    fn try_attach(
        &self,
        name: &str,
        peer: Option<(&str, &Self)>,
        bytes: &[u8],
        module: &Module,
    ) -> (wasmtime::Result<Instance>, Result<u64, u64>) {
        let ScriptStore { store, memory, .. } = &mut *self.family.borrow_mut();
        let mut linker = wasmtime::Linker::new(store.engine());
        linker.instance(&mut *store, name, self.oracle).unwrap();
        if let Some((label, other)) = peer {
            assert!(Rc::ptr_eq(&self.instance, &other.instance));
            linker.instance(&mut *store, label, other.oracle).unwrap();
        }
        store.set_fuel(BUDGET).unwrap();
        let oracle = linker.instantiate(store, module);
        let member = if let Some((label, other)) = peer {
            wasm_attach_pair(
                &mut self.instance.borrow_mut(),
                self.member.unwrap_or(0),
                name,
                other.member.unwrap(),
                label,
                bytes,
                memory,
                BUDGET,
            )
        } else {
            wasm_attach_member(
                &mut self.instance.borrow_mut(),
                self.member.unwrap_or(0),
                name,
                bytes,
                memory,
                BUDGET,
            )
        };
        (oracle, member)
    }

    fn reject_attachment(
        &self,
        name: &str,
        bytes: &[u8],
        module: &Module,
        expected: u64,
        trap: Option<Trap>,
    ) {
        let (oracle, result) = self.try_attach(name, None, bytes, module);
        assert_eq!(oracle.unwrap_err().downcast_ref::<Trap>(), trap.as_ref());
        assert_eq!(result, Err(expected));
    }

    fn install_elements(&mut self, name: &str, bytes: &[u8], module: &Module) {
        let store = &mut self.family.borrow_mut().store;
        let mut linker = wasmtime::Linker::new(store.engine());
        linker.instance(&mut *store, name, self.oracle).unwrap();
        store.set_fuel(BUDGET).unwrap();
        linker.instantiate(store, module).unwrap();
        wasm_install_elements(&mut self.instance.borrow_mut(), name, bytes).unwrap();
    }

    fn import_storage(&mut self, name: &str, bytes: Vec<u8>, module: &Module) -> Self {
        let ScriptStore {
            store,
            memory,
            shared,
        } = &mut *self.family.borrow_mut();
        let mut linker = wasmtime::Linker::new(store.engine());
        linker.instance(&mut *store, name, self.oracle).unwrap();
        store.set_fuel(BUDGET).unwrap();
        let oracle = linker.instantiate(&mut *store, module).unwrap();
        let shared = shared.get_or_insert_with(|| {
            if module
                .imports()
                .any(|item| matches!(item.ty(), wasmtime::ExternType::Table(_)))
            {
                wasm_share_table(&mut self.instance.borrow_mut()).unwrap()
            } else {
                wasm_share_memory(&mut self.instance.borrow_mut()).unwrap()
            }
        });
        let instance = wasm_import_storage(
            &self.instance.borrow(),
            shared,
            name,
            &bytes,
            memory,
            BUDGET,
        )
        .unwrap();
        Self {
            family: Rc::clone(&self.family),
            oracle,
            instance: Rc::new(RefCell::new(instance)),
            member: None,
            isolated: HashMap::new(),
            bytes,
        }
    }

    fn action(&mut self, literals: &mut Literals, kind: &str, rest: &str) {
        const DIVIDE: &str = "\"integer divide by zero\"";
        const INTEGER_OVERFLOW: &str = "\"integer overflow\"";
        const CALL_STACK: &str = "\"call stack exhausted\"";
        const INVALID_INTEGER: &str = "\"invalid conversion to integer\"";
        const UNDEFINED_ELEMENT: &str = "\"undefined element\"";
        const UNINITIALIZED_ELEMENT: &str = "\"uninitialized element\"";
        const UNINITIALIZED_AT_TWO: &str = "\"uninitialized element 2\"";
        const TYPE_MISMATCH: &str = "\"indirect call type mismatch\"";
        const NULL_CALLEE: &str = "\"null function reference\"";
        const NULL_VALUE: &str = "\"null reference\"";
        const NULL_I31: &str = "\"null i31 reference\"";
        const NULL_STRUCT: &str = "\"null structure reference\"";
        const NULL_ARRAY: &str = "\"null array reference\"";
        const ARRAY_ACCESS: &str = "\"out of bounds array access\"";
        const CAST_FAILURE: &str = "\"cast failure\"";
        // The tail-call scripts exercise over a million guest activations.
        const SCRIPT_BUDGET: u64 = 16_000_000;
        let ScriptStore {
            store,
            memory,
            shared,
        } = &mut *self.family.borrow_mut();
        let line = rest.trim();
        if let Some(query) = line.strip_prefix(GET) {
            assert_eq!(kind, RETURN);
            let (name, tail) = invocation_name(query.trim_start());
            let expected = tail
                .trim_start()
                .strip_prefix(')')
                .unwrap()
                .trim()
                .strip_suffix(')')
                .unwrap();
            let global = self.oracle.get_global(&mut *store, name.as_ref()).unwrap();
            let output = global.get(&mut *store);
            let actual = if let Some(member) = self.member {
                wasm_read_member(&self.instance.borrow(), member, name.as_ref())
            } else {
                wasm_read_global(&self.instance.borrow(), name.as_ref())
            }
            .unwrap();
            check_value(literals, store, expected.trim(), output, actual, line);
            return;
        }
        let text = if kind == INVOKE {
            line
        } else {
            line.strip_prefix(CALL).unwrap().strip_suffix(')').unwrap()
        };
        let (decoded, mut tail) = invocation_name(text);
        let name = decoded.as_ref();
        let mut params = Vec::new();
        let mut input = Vec::new();
        while let Some(arg) = tail.trim_start().strip_prefix('(') {
            let (literal, next) = arg.split_once(')').unwrap();
            if literal.starts_with(V128_CONST) {
                let Val::V128(value) = literals.parse(literal) else {
                    panic!("{literal}")
                };
                params.push(Val::V128(value));
                let bits = value.as_u128();
                input.extend([bits as u64, (bits >> u64::BITS) as u64]);
                tail = next;
                continue;
            }
            let (param, word) = if let Some(id) = literal.strip_prefix(REF_EXTERN) {
                let id = bits(id, true);
                (
                    Val::ExternRef(Some(ExternRef::new(&mut *store, id).unwrap())),
                    id + 1,
                )
            } else if let Some(id) = literal.strip_prefix(REF_HOST) {
                let id = bits(id, true);
                let handle = ExternRef::new(&mut *store, id).unwrap();
                (
                    Val::AnyRef(Some(AnyRef::convert_extern(&mut *store, handle).unwrap())),
                    id + 1,
                )
            } else if literal == REF_NULL_ANY {
                (Val::AnyRef(None), 0)
            } else if literal == REF_NULL_FUNC {
                (Val::FuncRef(None), 0)
            } else if literal == REF_NULL_EXTERN {
                (Val::ExternRef(None), 0)
            } else {
                let value = literals.parse(literal);
                (value, raw(&value))
            };
            params.push(param);
            input.push(word);
            tail = next;
        }
        let expected = tail.trim_start().strip_prefix(')').unwrap().trim();
        let budget = SCRIPT_BUDGET;
        store.set_fuel(budget).unwrap();
        let function = self.oracle.get_func(&mut *store, name).unwrap();
        let ty = function.ty(&*store);
        let arity = ty.results().len();
        let words = ty
            .results()
            .map(|t| {
                if matches!(t, wasmtime::ValType::V128) {
                    VECTOR_WORDS
                } else {
                    1
                }
            })
            .sum::<usize>();
        let mut output = vec![Val::I32(0); arity];
        let oracle = function.call(&mut *store, &params, &mut output);
        let mut results = vec![0; words];
        let actual = if let Some(member) = self.member {
            wasm_invoke_member(
                &mut self.instance.borrow_mut(),
                member,
                name,
                &input,
                memory,
                budget,
                &mut results,
            )
        } else if let Some(shared) = shared {
            wasm_invoke_shared(
                &mut self.instance.borrow_mut(),
                shared,
                name,
                &input,
                memory,
                budget,
                &mut results,
            )
        } else {
            wasm_invoke(
                &mut self.instance.borrow_mut(),
                name,
                &input,
                memory,
                budget,
                &mut results,
            )
        };
        if !self.isolated.is_empty() {
            for bytes in [&self.bytes, &self.isolated[name]] {
                let single = wasm_core(bytes, name, &input, &mut [], budget);
                assert_eq!(actual.status, single.status, "{line}");
                assert_eq!(results[0], single.value, "{line}");
                assert_eq!(actual.consumed, single.consumed, "{line}");
            }
        }
        if kind == EXCEPTION {
            assert_eq!(actual.status, UNHANDLED_TAG, "{line}");
            assert!(
                oracle.unwrap_err().is::<wasmtime::ThrownException>(),
                "{line}"
            );
            assert!(store.take_pending_exception().is_some(), "{line}");
        } else if matches!(kind, TRAP | EXHAUSTION) {
            let (status, trap) = match expected {
                DIVIDE => (DIV_ZERO, Trap::IntegerDivisionByZero),
                INTEGER_OVERFLOW => (OVERFLOW, Trap::IntegerOverflow),
                CALL_STACK => (STACK_OVERFLOW, Trap::StackOverflow),
                ACCESS => (BOUNDS, Trap::MemoryOutOfBounds),
                NULL_ARRAY => (NULL_REFERENCE, Trap::NullReference),
                ARRAY_ACCESS => (ARRAY_BOUNDS, Trap::ArrayOutOfBounds),
                INVALID_INTEGER => (BAD_CONVERSION, Trap::BadConversionToInteger),
                UNREACHABLE_CODE => (UNREACHABLE, Trap::UnreachableCodeReached),
                UNDEFINED_ELEMENT | TABLE_ACCESS => (TABLE_BOUNDS, Trap::TableOutOfBounds),
                UNINITIALIZED_ELEMENT | UNINITIALIZED_AT_TWO => {
                    (NULL_ELEMENT, Trap::IndirectCallToNull)
                }
                TYPE_MISMATCH => (BAD_SIGNATURE, Trap::BadSignature),
                NULL_CALLEE | NULL_VALUE | NULL_I31 | NULL_STRUCT => {
                    (NULL_REFERENCE, Trap::NullReference)
                }
                CAST_FAILURE => (BAD_CAST, Trap::CastFailure),
                _ => panic!("{line}"),
            };
            assert_eq!(actual.status, status, "{line}");
            assert_eq!(
                oracle.unwrap_err().downcast_ref::<Trap>(),
                Some(&trap),
                "{line}"
            );
            if kind == EXHAUSTION {
                // The native and Vesper stacks overflow at different depths.
                // Retry with half the smaller observed cost to check exact fuel
                // exhaustion before either engine reaches its stack limit.
                const HEADROOM: u64 = 2;
                let oracle_cost = budget - store.get_fuel().unwrap();
                assert!((1..budget).contains(&actual.consumed), "{line}");
                assert!((1..budget).contains(&oracle_cost), "{line}");
                assert!(self.member.is_none() && shared.is_none());
                let limited = actual.consumed.min(oracle_cost) / HEADROOM;
                assert!(limited > 0, "{line}");
                store.set_fuel(limited).unwrap();
                let trap = function
                    .call(&mut *store, &params, &mut output)
                    .unwrap_err();
                assert_eq!(
                    trap.downcast_ref::<Trap>(),
                    Some(&Trap::OutOfFuel),
                    "{line}"
                );
                let retried = wasm_invoke(
                    &mut self.instance.borrow_mut(),
                    name,
                    &input,
                    memory,
                    limited,
                    &mut results,
                );
                assert_eq!(retried.status, OUT_OF_FUEL, "{line}");
                assert_eq!(retried.consumed, limited, "{line}");
                assert_eq!(store.get_fuel().unwrap(), 0, "{line}");
                return;
            }
        } else {
            oracle.unwrap();
            assert_eq!(actual.status, OK, "{line}");
            assert_eq!(actual.value, words as u64, "{line}");
            let values = directives(expected);
            assert_eq!(values.len(), arity, "{line}");
            let mut result = results.into_iter();
            for (literal, output) in values.into_iter().zip(output) {
                let value = literal.strip_suffix(')').unwrap();
                let actual = result.next().unwrap();
                if let Val::V128(vector) = output {
                    let high = result.next().unwrap();
                    let actual = u128::from(actual) | (u128::from(high) << u64::BITS);
                    assert!(
                        vector_matches(literals, value, vector.as_u128(), actual),
                        "{line} Wasmtime={:032x} Vesper={actual:032x}",
                        vector.as_u128()
                    );
                    continue;
                }
                if let Some(choices) = value.strip_prefix(EITHER) {
                    // Huge grows may fail. Both engines must agree on the
                    // result, which must be one of the permitted integers.
                    assert_eq!(raw(&output), actual, "{line}");
                    assert!(
                        directives(choices).into_iter().any(|choice| {
                            raw(&literals.parse(choice.strip_suffix(')').unwrap())) == actual
                        }),
                        "{line}"
                    );
                    continue;
                }
                check_value(
                    literals,
                    store,
                    &format!("({literal}"),
                    output,
                    actual,
                    line,
                );
            }
        }
        assert_eq!(
            actual.consumed,
            budget - store.get_fuel().unwrap(),
            "{line}"
        );
    }
}

#[test]
fn mutable_tables_preserve_overlapping_copies_and_indirect_dispatch() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(
        &literals.engine,
        r#"module
          (type $t (func (result i32)))
          (table $a 3 6 funcref)
          (table $b 2 funcref)
          (func $x (result i32) i32.const 5)
          (func $y (result i32) i32.const 8)
          (elem (table $a) (i32.const 0) func $x $y)
          (func (export "read") (param i32) (result i32)
            (call_indirect $a (type $t) (local.get 0)))
          (func (export "copy") (param i32 i32 i32)
            (table.copy $a $a (local.get 0) (local.get 1) (local.get 2)))
          (func (export "grow") (param i32) (result i32)
            (table.grow $a (ref.func $y) (local.get 0)))
          (func (export "snapshot") (param i32)
            (table.copy $b $a (i32.const 0) (i32.const 1) (local.get 0)))
          (func (export "restore") (param i32)
            (table.copy $a $b (i32.const 0) (i32.const 0) (local.get 0)))
          (func (export "set") (param funcref)
            (table.set $a (i32.const 0) (local.get 0))))"#,
        false,
    );
    for (kind, line) in [
        (
            RETURN,
            r#"(invoke "copy" (i32.const 1) (i32.const 0) (i32.const 2)))"#,
        ),
        (RETURN, r#"(invoke "read" (i32.const 2)) (i32.const 8))"#),
        (RETURN, r#"(invoke "snapshot" (i32.const 2)))"#),
        (
            RETURN,
            r#"(invoke "copy" (i32.const 0) (i32.const 1) (i32.const 2)))"#,
        ),
        (RETURN, r#"(invoke "read" (i32.const 1)) (i32.const 8))"#),
        (RETURN, r#"(invoke "grow" (i32.const 2)) (i32.const 3))"#),
        (RETURN, r#"(invoke "read" (i32.const 4)) (i32.const 8))"#),
        (RETURN, r#"(invoke "grow" (i32.const 2)) (i32.const -1))"#),
        (
            TRAP,
            r#"(invoke "copy" (i32.const 0) (i32.const 4) (i32.const 2)) "out of bounds table access")"#,
        ),
        (RETURN, r#"(invoke "read" (i32.const 0)) (i32.const 5))"#),
        (RETURN, r#"(invoke "set" (ref.null func)))"#),
        (
            TRAP,
            r#"(invoke "read" (i32.const 0)) "uninitialized element")"#,
        ),
        (RETURN, r#"(invoke "restore" (i32.const 2)))"#),
        (RETURN, r#"(invoke "read" (i32.const 0)) (i32.const 5))"#),
        (RETURN, r#"(invoke "read" (i32.const 1)) (i32.const 8))"#),
    ] {
        module.action(&mut literals, kind, line);
    }
    let forged = wasm_invoke(
        &mut module.instance.borrow_mut(),
        "set",
        &[1],
        &mut [],
        BUDGET,
        &mut [],
    );
    assert_eq!((forged.status, forged.consumed), (LINK_ERROR, 0));
}

#[test]
fn passive_elements_drop_per_instance_and_validate_before_writes() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let text = r#"module
      (type $t (func (result i32)))
      (table $t 2 funcref)
      (func $x (result i32) i32.const 23)
      (elem $p funcref (ref.func $x) (ref.null func))
      (elem $d declare func $x)
      (func (export "init") (param i32 i32)
        (table.init $t $p (i32.const 0) (local.get 0) (local.get 1)))
      (func (export "declared") (param i32)
        (table.init $t $d (i32.const 0) (i32.const 0) (local.get 0)))
      (func (export "drop") (elem.drop $p))
      (func (export "read") (result i32)
        (call_indirect $t (type $t) (i32.const 0))))"#;
    let mut first = ScriptModule::new(&literals.engine, text, false);
    let mut second = ScriptModule::new(&literals.engine, text, false);
    for (kind, line) in [
        (RETURN, r#"(invoke "init" (i32.const 0) (i32.const 2)))"#),
        (
            TRAP,
            r#"(invoke "init" (i32.const 1) (i32.const 2)) "out of bounds table access")"#,
        ),
        (RETURN, r#"(invoke "read") (i32.const 23))"#),
        (RETURN, r#"(invoke "declared" (i32.const 0)))"#),
        (
            TRAP,
            r#"(invoke "declared" (i32.const 1)) "out of bounds table access")"#,
        ),
        (RETURN, r#"(invoke "drop"))"#),
        (RETURN, r#"(invoke "drop"))"#),
        (RETURN, r#"(invoke "init" (i32.const 0) (i32.const 0)))"#),
        (
            TRAP,
            r#"(invoke "init" (i32.const 1) (i32.const 0)) "out of bounds table access")"#,
        ),
        (
            TRAP,
            r#"(invoke "init" (i32.const 0) (i32.const 1)) "out of bounds table access")"#,
        ),
        (RETURN, r#"(invoke "read") (i32.const 23))"#),
    ] {
        first.action(&mut literals, kind, line);
    }
    second.action(
        &mut literals,
        TRAP,
        r#"(invoke "read") "uninitialized element")"#,
    );
    second.action(
        &mut literals,
        RETURN,
        r#"(invoke "init" (i32.const 0) (i32.const 1)))"#,
    );
    second.action(&mut literals, RETURN, r#"(invoke "read") (i32.const 23))"#);
    for text in [
        "(module (table 1 funcref) (elem externref) (func unreachable table.init 0))",
        "(module (table 1 funcref) (elem funcref) (func unreachable table.init 1))",
        "(module (func elem.drop 0))",
        "(module (table 1 funcref) (elem (i32.const 0) externref (ref.null extern)))",
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert!(Module::validate(&literals.engine, &bytes).is_err());
        assert_eq!(wasm_open_core(&bytes, &mut [], BUDGET).err(), Some(INVALID));
    }
}

#[test]
fn exported_globals_preserve_completed_writes_when_calls_trap() {
    let bytes = wat::parse_str(
        r#"(module
        (global $g (export "count") (mut i64) (i64.const -7))
        (export "alias" (global $g))
        (func (export "run") i64.const 99 global.set $g unreachable))"#,
    )
    .unwrap();
    let mut first = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
    let second = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
    assert_eq!(wasm_read_global(&first, "count"), Ok((-7i64) as u64));
    assert_eq!(wasm_read_global(&first, RUN), Err(LINK_ERROR));
    let result = wasm_invoke(&mut first, RUN, &[], &mut [], BUDGET, &mut []);
    assert_eq!(result.status, UNREACHABLE);
    assert_eq!(wasm_read_global(&first, "alias"), Ok(99));
    assert_eq!(wasm_read_global(&second, "alias"), Ok((-7i64) as u64));
}

#[test]
fn validation_needs_no_provider_memory_image_or_startup() {
    let engine = engine();
    for (text, status) in [
        (
            r#"(module (import "other" "twice" (func $twice (param i32) (result i32)))
                    (func (result i32) i32.const 6 call $twice))"#,
            LINK_ERROR,
        ),
        (
            r#"(module (import "other" "buffer" (memory 2)) (func memory.size drop))"#,
            LINK_ERROR,
        ),
        ("(module (memory 65536))", LINK_ERROR),
        ("(module (func $s unreachable) (start $s))", UNREACHABLE),
        (
            "(module (table 0 funcref) (func $f) (elem (i32.const 0) func $f))",
            BOUNDS,
        ),
        (r#"(module (memory 0) (data (i32.const 0) "x"))"#, BOUNDS),
    ] {
        let bytes = wat::parse_str(text).unwrap();
        Module::validate(&engine, &bytes).unwrap();
        assert_eq!(wasm_validate_core(&bytes), OK, "{text}");
        assert_eq!(
            wasm_open_core(&bytes, &mut [], BUDGET).err(),
            Some(status),
            "{text}"
        );
    }
    for text in [
        r#"(module (import "other" "twice" (func $twice (param i32))) (func call $twice))"#,
        r#"(module (import "other" "twice" (func (param i32))) (start 0))"#,
        r#"(module (import "other" "buffer" (memory 2 1)))"#,
        "(module (memory 0) (func i32.const 1 i64.add drop))",
        "(module (table 0 funcref) (elem (i32.const 0) func 0))",
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert!(Module::validate(&engine, &bytes).is_err(), "{text}");
        assert_eq!(wasm_validate_core(&bytes), INVALID, "{text}");
    }
}

#[test]
fn linked_guest_functions_have_private_indices_and_structural_import_types() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    const NAME: &str = "math";
    let provider = wat::parse_str(
        r#"(module
           (func $helper (param i32) (result i32) (local i32)
             (local.set 1 (i32.add (local.get 0) (i32.const 3)))
             (if (result i32) (local.get 0) (then (local.get 1)) (else (i32.const 17))))
           (func (export "shift") (param i32) (result i32) local.get 0 call $helper)
           (func (export "both") (param i32 i64) (result i64 i32)
             local.get 1 local.get 0 call $helper))"#,
    )
    .unwrap();
    let mut module = ScriptModule::linked(
        &literals.engine,
        r#"module
          (import "math" "both" (func $both (param i32 i64) (result i64 i32)))
          (import "math" "shift" (func $shift (param i32) (result i32)))
          (export "reexport" (func $both))
          (table funcref (elem $shift))
          (func (export "run") (param i32) (result i32)
            local.get 0 call $shift i32.const 0 call_indirect (param i32) (result i32)))"#,
        false,
        Some((NAME, &provider)),
    );
    for line in [
        r#"(invoke "run" (i32.const 5)) (i32.const 11))"#,
        r#"(invoke "run" (i32.const 0)) (i32.const 20))"#,
        r#"(invoke "reexport" (i32.const 7) (i64.const 8)) (i64.const 8) (i32.const 10))"#,
    ] {
        module.action(&mut literals, RETURN, line);
    }
    for (text, status) in [
        (
            r#"(module (import "other" "shift" (func (param i32) (result i32))))"#,
            LINK_ERROR,
        ),
        (
            r#"(module (import "math" "helper" (func (param i32) (result i32))))"#,
            LINK_ERROR,
        ),
        (
            r#"(module (import "math" "shift" (func (param f32) (result i32))))"#,
            LINK_ERROR,
        ),
        (
            r#"(module (import "math" "both" (func (param i32 i64) (result i32 i64))))"#,
            LINK_ERROR,
        ),
        ("(module (func call 1))", INVALID),
        ("(module (table funcref (elem 0)))", INVALID),
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert_eq!(
            wasm_link_core(&bytes, NAME, &provider, &mut [], BUDGET).err(),
            Some(status),
            "{text}"
        );
    }
    let addresses = wat::parse_str(
        r#"(module
           (func $value (export "value") (result i32) i32.const 39)
           (func (export "address") (result funcref) ref.func $value))"#,
    )
    .unwrap();
    let mut module = ScriptModule::linked(
        &literals.engine,
        r#"module
          (import "math" "address" (func $address (result funcref)))
          (table 1 funcref)
          (func (export "run") (result i32)
            i32.const 0 call $address table.set
            i32.const 0 call_indirect (result i32))
          (func (export "wrong") (result funcref)
            i32.const 0 call_indirect (result funcref)))"#,
        false,
        Some((NAME, &addresses)),
    );
    module.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 39))"#);
    module.action(
        &mut literals,
        TRAP,
        r#"(invoke "wrong") "indirect call type mismatch")"#,
    );
    let stateful = wat::parse_str("(module (memory 1))").unwrap();
    let empty = wat::parse_str("(module)").unwrap();
    assert_eq!(
        wasm_link_core(&empty, NAME, &stateful, &mut [], BUDGET).err(),
        Some(LINK_ERROR)
    );
}

#[test]
fn live_table_preserves_externrefs_and_growth_on_trap() {
    const LIBRARY: &str = "objects";
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut owner = ScriptModule::new(
        &literals.engine,
        r#"module
          (table (export "items") 1 3 externref)
          (func (export "seed") (param externref) i32.const 0 local.get 0 table.set)
          (func (export "read") (param i32) (result externref) local.get 0 table.get)
          (func (export "size") (result i32) table.size))"#,
        false,
    );
    owner.action(&mut literals, RETURN, r#"(invoke "seed" (ref.extern 5)))"#);
    let bytes = wat::parse_str(
        r#"(module (import "objects" "items" (table 0 4 externref))
          (func (export "first") (result externref) i32.const 0 table.get)
          (func (export "append") (param externref)
            local.get 0 i32.const 2 table.grow drop unreachable))"#,
    )
    .unwrap();
    let module = Module::new(&literals.engine, &bytes).unwrap();
    let mut client = owner.import_storage(LIBRARY, bytes, &module);
    client.action(&mut literals, RETURN, r#"(invoke "first") (ref.extern 5))"#);
    client.action(
        &mut literals,
        TRAP,
        r#"(invoke "append" (ref.extern 8)) "unreachable")"#,
    );
    owner.action(&mut literals, RETURN, r#"(invoke "size") (i32.const 3))"#);
    owner.action(
        &mut literals,
        RETURN,
        r#"(invoke "read" (i32.const 2)) (ref.extern 8))"#,
    );
    let mut family = owner.family.borrow_mut();
    let shared = family.shared.as_mut().unwrap();
    for text in [
        r#"(module (import "objects" "items" (table 4 externref)))"#,
        r#"(module (import "objects" "items" (table 1 2 externref)))"#,
        r#"(module (import "objects" "items" (table 3 funcref)))"#,
        r#"(module (import "objects" "other" (table 3 externref)))"#,
        r#"(module (table 3 externref))"#,
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert_eq!(
            wasm_import_storage(
                &owner.instance.borrow(),
                shared,
                LIBRARY,
                &bytes,
                &mut [],
                BUDGET
            )
            .err(),
            Some(LINK_ERROR),
            "{text}"
        );
    }
    for source in [
        r#"(module
          (func $f (export "call"))
          (table (export "t") 1 funcref (ref.func $f)))"#,
        r#"(module
          (type $t (func))
          (table (export "t") 1 funcref)
          (global $callback (ref $t) (ref.func $f))
          (func $f (export "call") i32.const 0 global.get $callback table.set))"#,
    ] {
        let bytes = wat::parse_str(source).unwrap();
        Module::validate(&literals.engine, &bytes).unwrap();
        let mut local = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
        assert_eq!(wasm_share_table(&mut local).err(), Some(LINK_ERROR));
        assert_eq!(
            wasm_invoke(&mut local, "call", &[], &mut [], BUDGET, &mut []).status,
            OK
        );
    }
}

#[test]
fn reexported_memory_preserves_growth_and_writes_across_traps() {
    const FIRST: &str = "first";
    const SECOND: &str = "second";
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut owner = ScriptModule::new(
        &literals.engine,
        r#"module
          (memory (export "buffer") 1 4)
          (func (export "grow") (result i32) i32.const 1 memory.grow)
          (func (export "size") (result i32) memory.size)
          (func (export "read") (result i32) i32.const 131072 i32.load8_u))"#,
        false,
    );
    owner.action(&mut literals, RETURN, r#"(invoke "grow") (i32.const 1))"#);
    let second = wat::parse_str(
        r#"(module (import "first" "buffer" (memory 2))
          (export "alias" (memory 0))
          (func (export "write")
            i32.const 1 memory.grow drop
            i32.const 131072 i32.const 53 i32.store8 unreachable))"#,
    )
    .unwrap();
    let module = Module::new(&literals.engine, &second).unwrap();
    let mut second = owner.import_storage(FIRST, second, &module);
    assert_eq!(
        wasm_share_memory(&mut owner.instance.borrow_mut()).err(),
        Some(LINK_ERROR)
    );
    second.action(&mut literals, TRAP, r#"(invoke "write") "unreachable")"#);
    owner.action(&mut literals, RETURN, r#"(invoke "read") (i32.const 53))"#);
    let third = wat::parse_str(
        r#"(module (import "second" "alias" (memory 3 4))
          (func (export "size") (result i32) memory.size))"#,
    )
    .unwrap();
    let module = Module::new(&literals.engine, &third).unwrap();
    let mut third = second.import_storage(SECOND, third, &module);
    third.action(&mut literals, RETURN, r#"(invoke "size") (i32.const 3))"#);
    {
        let ScriptStore {
            store,
            memory,
            shared,
        } = &mut *owner.family.borrow_mut();
        let shared = shared.as_mut().unwrap();
        let bad = wat::parse_str(
            r#"(module (import "first" "buffer" (memory 3 4))
               (start $start)
               (func $start i32.const 1 memory.grow drop unreachable))"#,
        )
        .unwrap();
        let mut linker = wasmtime::Linker::new(&literals.engine);
        linker.instance(&mut *store, FIRST, owner.oracle).unwrap();
        let module = Module::new(&literals.engine, &bad).unwrap();
        let err = linker.instantiate(&mut *store, &module).unwrap_err();
        assert_eq!(
            err.downcast_ref::<Trap>(),
            Some(&Trap::UnreachableCodeReached)
        );
        assert_eq!(
            wasm_import_storage(
                &owner.instance.borrow(),
                shared,
                FIRST,
                &bad,
                memory,
                BUDGET
            )
            .err(),
            Some(UNREACHABLE)
        );
        let mut output = [0];
        assert_eq!(
            wasm_invoke(
                &mut owner.instance.borrow_mut(),
                "size",
                &[],
                memory,
                BUDGET,
                &mut output
            )
            .status,
            LINK_ERROR
        );
        assert_eq!(
            wasm_invoke_shared(
                &mut owner.instance.borrow_mut(),
                shared,
                "size",
                &[],
                &mut memory[..PAGE],
                BUDGET,
                &mut output
            )
            .status,
            LINK_ERROR
        );
    }
    owner.action(&mut literals, RETURN, r#"(invoke "size") (i32.const 4))"#);
    third.action(&mut literals, RETURN, r#"(invoke "size") (i32.const 4))"#);
}

#[test]
fn guest_memory_exports_share_growth_limits_and_visible_bytes() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    const NAME: &str = "shared";
    let provider = wat::parse_str(
        r#"(module
           (memory (export "image") 1 2)
           (func (export "grow") (result i32) i32.const 1 memory.grow)
           (func (export "load") (result i32) i32.const 0 i32.load8_u))"#,
    )
    .unwrap();
    let mut module = ScriptModule::linked(
        &literals.engine,
        r#"module
          (import "shared" "image" (memory 0 3))
          (import "shared" "grow" (func $grow (result i32)))
          (import "shared" "load" (func $load (result i32)))
          (data (i32.const 0) "A")
          (table 0 0 funcref)
          (func (export "load") (result i32) call $load)
          (func (export "grow") (result i32) call $grow)
          (func (export "try") (result i32) i32.const 1 memory.grow)
          (func (export "small") (result i32) i32.const 128 memory.grow)
          (func (export "large") (result i32) i32.const 129 memory.grow)
          (func (export "dynamic") (param i32) (result i32) local.get 0 memory.grow)
          (func (export "small-table") (result i32) ref.null func i32.const 128 table.grow)
          (func (export "large-table") (result i32) ref.null func i32.const 129 table.grow)
          (func (export "size") (result i32) memory.size))"#,
        false,
        Some((NAME, &provider)),
    );
    for action in [
        r#"(invoke "load") (i32.const 65))"#,
        r#"(invoke "size") (i32.const 1))"#,
        r#"(invoke "grow") (i32.const 1))"#,
        r#"(invoke "size") (i32.const 2))"#,
        r#"(invoke "try") (i32.const -1))"#,
        r#"(invoke "small") (i32.const -1))"#,
        r#"(invoke "large") (i32.const -1))"#,
        r#"(invoke "dynamic" (i32.const 1)) (i32.const -1))"#,
        r#"(invoke "small-table") (i32.const -1))"#,
        r#"(invoke "large-table") (i32.const -1))"#,
    ] {
        module.action(&mut literals, RETURN, action);
    }
    let unbounded = wat::parse_str(r#"(module (memory (export "image") 1))"#).unwrap();
    for (library, text) in [
        (
            &provider,
            r#"(module (import "shared" "image" (memory 2)))"#,
        ),
        (
            &provider,
            r#"(module (import "shared" "image" (memory 0 1)))"#,
        ),
        (&provider, r#"(module (import "other" "image" (memory 1)))"#),
        (&provider, r#"(module (import "shared" "load" (memory 1)))"#),
        (
            &unbounded,
            r#"(module (import "shared" "image" (memory 1 65536)))"#,
        ),
    ] {
        let bytes = wat::parse_str(text).unwrap();
        let mut store = Store::new(&literals.engine, ());
        let (oracle, actual) = instantiate_script(
            &literals.engine,
            &mut store,
            text,
            &bytes,
            &mut Vec::new(),
            Some((NAME, library)),
            None,
        );
        assert!(oracle.is_err(), "{text}");
        assert_eq!(actual.err(), Some(LINK_ERROR), "{text}");
    }
}

#[test]
fn member_reexports_keep_callback_types_and_mutable_storage() {
    const LIBRARY: &str = "library";
    const ALIAS: &str = "alias";
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut root = ScriptModule::new(
        &literals.engine,
        r#"module
          (type $op (func (result i32)))
          (func $original (type $op) i32.const 7)
          (global $target (export "initial") (mut (ref $op)) (ref.func $original))
          (func (export "call") (type $op) global.get $target call_ref $op))"#,
        false,
    );
    let bridge = wat::parse_str(
        r#"(module
        (type $unused (func))
        (type $op (func (result i32)))
        (import "library" "initial" (global $f (mut (ref $op))))
        (export "target" (global $f))
        (export "copy" (global $f))
        (func (export "run") (type $op) global.get $f call_ref $op))"#,
    )
    .unwrap();
    let module = Module::new(&literals.engine, &bridge).unwrap();
    let mut alias = root.attach(LIBRARY, bridge, &module);
    let guest = wat::parse_str(
        r#"(module
        (type $op (func (result i32)))
        (global $target (import "alias" "target") (mut (ref $op)))
        (global $copy (import "alias" "copy") (mut (ref $op)))
        (func $replacement (type $op) i32.const 42)
        (elem declare func $replacement)
        (func (export "update") (type $op)
          ref.func $replacement global.set $target
          global.get $copy call_ref $op))"#,
    )
    .unwrap();
    let module = Module::new(&literals.engine, &guest).unwrap();
    let mut writer = alias.attach(ALIAS, guest, &module);
    alias.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 7))"#);
    writer.action(
        &mut literals,
        RETURN,
        r#"(invoke "update") (i32.const 42))"#,
    );
    root.action(&mut literals, RETURN, r#"(invoke "call") (i32.const 42))"#);
    alias.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 42))"#);
}

#[test]
fn table_aliases_keep_order_and_callback_memories_are_private() {
    const LIBRARY: &str = "shared";
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut root = ScriptModule::new(
        &literals.engine,
        r#"module
       (type $read (func (result i32)))
       (table $slot (export "first") 2 funcref)
       (export "second" (table $slot))
       (func (export "call") (param i32) (result i32)
         local.get 0 call_indirect (type $read)))"#,
        false,
    );
    let image = wat::parse_str(
        r#"(module
        (import "shared" "first" (table $a 2 funcref))
        (import "shared" "second" (table $b 2 funcref))
        (memory 1)
        (data (i32.const 0) "\07")
        (func $a (result i32) i32.const 0 i32.load8_u)
        (func $b (result i32) i32.const 55)
        (elem (table $a) (i32.const 0) func $b)
        (elem (table $b) (i32.const 0) func $a $b)
        (elem (table $a) (i32.const 1) func $a)
        (func (export "store") (param i32 i32) local.get 0 local.get 1 i32.store8))"#,
    )
    .unwrap();
    let module = Module::new(&literals.engine, &image).unwrap();
    let mut earlier = root.attach(LIBRARY, image.clone(), &module);
    earlier.action(
        &mut literals,
        RETURN,
        r#"(invoke "store" (i32.const 0) (i32.const 9)))"#,
    );
    root.action(
        &mut literals,
        RETURN,
        r#"(invoke "call" (i32.const 1)) (i32.const 9))"#,
    );
    let _later = root.attach(LIBRARY, image, &module);
    earlier.action(
        &mut literals,
        TRAP,
        r#"(invoke "store" (i32.const 65536) (i32.const 99)) "out of bounds memory access")"#,
    );
    root.action(
        &mut literals,
        RETURN,
        r#"(invoke "call" (i32.const 0)) (i32.const 7))"#,
    );
    root.action(
        &mut literals,
        RETURN,
        r#"(invoke "call" (i32.const 1)) (i32.const 7))"#,
    );
}

#[test]
fn empty_tag_dispatch_obeys_nesting_order_and_label_types() {
    const SOURCE: &str = r#"module
        (tag $event) (tag $other)
        (func (export "order") (result i32)
            (block $outer
                (block $inner
                    (try_table (catch $event $inner) (catch_all $outer)
                        (try_table (catch $other $outer) (throw $event)))
                    unreachable)
                i32.const 17 return)
            i32.const 23)
        (func (export "near") (result i32)
            (block $outer
                (block $inner
                    (try_table (catch $event $outer)
                        (try_table (catch_all $inner) (throw $event)))
                    unreachable)
                i32.const 31 return)
            i32.const 47)
        (func (export "normal") (result i32)
            (try_table (result i32) (i32.const 12))))"#;
    let mut literals = Literals {
        engine: Engine::new(Config::new().consume_fuel(true).wasm_exceptions(true)).unwrap(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, SOURCE, false);
    for action in [
        r#"(invoke "order") (i32.const 17))"#,
        r#"(invoke "near") (i32.const 31))"#,
        r#"(invoke "normal") (i32.const 12))"#,
    ] {
        module.action(&mut literals, RETURN, action);
    }
    for invalid in [
        "(module (func (try_table (catch 0 0))))",
        "(module (tag) (func (try_table (catch 0 1))))",
        "(module (tag) (func (result i32) (try_table (catch 0 0)) i32.const 1))",
        "(module (func (try_table (catch_all 0) (throw 0))))",
    ] {
        let bytes = parse_named(invalid);
        assert!(
            Module::validate(&literals.engine, &bytes).is_err(),
            "{invalid}"
        );
        assert_eq!(wasm_validate_core(&bytes), INVALID, "{invalid}");
    }
}

#[test]
fn memory_reexports_preserve_private_images_and_live_aliases() {
    const OWNER: &str = r#"module
        (memory (export "bytes") 1 2)
        (func (export "read") (result i32) i32.const 0 i32.load))"#;
    const ALIAS: &str = r#"(module
        (import "second" "bytes" (memory $buffer 1 2))
        (export "alias" (memory $buffer))
        (data (i32.const 0) "\0b"))"#;
    const READER: &str = r#"(module
        (import "first" "bytes" (memory $external 1 2))
        (import "view" "alias" (memory $private 1 2))
        (func (export "update") (result i32)
            i32.const 0 i32.const 7 i32.store $external
            i32.const 0 i32.const 37 i32.store $private
            memory.size $private))"#;
    const FIRST: &str = "first";
    const SECOND: &str = "second";
    const VIEW: &str = "view";
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut first = ScriptModule::new(&literals.engine, OWNER, false);
    let module = Module::new(&literals.engine, &first.bytes).unwrap();
    let mut second = first.attach(FIRST, first.bytes.clone(), &module);
    let bytes = parse_named(ALIAS);
    let alias = Module::new(&literals.engine, &bytes).unwrap();
    let view = second.attach(SECOND, bytes, &alias);
    second.action(&mut literals, RETURN, r#"(invoke "read") (i32.const 11))"#);
    first.action(&mut literals, RETURN, r#"(invoke "read") (i32.const 0))"#);
    let bytes = parse_named(READER);
    let reader = Module::new(&literals.engine, &bytes).unwrap();
    let mut guest = first.attach_peer(FIRST, Some((VIEW, &view)), bytes.clone(), &reader);
    guest.action(&mut literals, RETURN, r#"(invoke "update") (i32.const 1))"#);
    first.action(&mut literals, RETURN, r#"(invoke "read") (i32.const 7))"#);
    second.action(&mut literals, RETURN, r#"(invoke "read") (i32.const 37))"#);
    let peer = view.member.unwrap();
    let family = &mut *first.family.borrow_mut();
    for (handle, label) in [(peer, FIRST), (peer, ""), (0, VIEW), (u64::MAX, VIEW)] {
        assert_eq!(
            wasm_attach_pair(
                &mut first.instance.borrow_mut(),
                0,
                FIRST,
                handle,
                label,
                &bytes,
                &mut family.memory,
                BUDGET
            ),
            Err(LINK_ERROR)
        );
    }
}

#[test]
fn running_modules_exchange_typed_callbacks_and_keep_private_state() {
    const LIBRARY: &str = "dispatch";
    const OWNER: &str = r#"module
        (type $t (func (result i32)))
        (global $f (export "callback") (mut (ref $t)) (ref.func $one))
        (func $one (type $t) i32.const 1)
        (func (export "run") (type $t) global.get $f call_ref $t))"#;
    const GUEST: &str = r#"(module
        (type $unused (func))
        (type $t (func (result i32)))
        (import "dispatch" "callback" (global $f (mut (ref $t))))
        (import "dispatch" "run" (func $invoke (type $t)))
        (global $count (export "count") (mut i32) (i32.const 10))
        (func $inc (type $t)
          global.get $count i32.const 1 i32.add global.set $count global.get $count)
        (elem declare func $inc)
        (func (export "install") ref.func $inc global.set $f)
        (func (export "run") (type $t) call $invoke))"#;
    const INSTALL: &str = r#"(invoke "install"))"#;
    const RUN_11: &str = r#"(invoke "run") (i32.const 11))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut owner = ScriptModule::new(&literals.engine, OWNER, false);
    owner.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 1))"#);
    let bytes = wat::parse_str(GUEST).unwrap();
    let module = Module::new(&literals.engine, &bytes).unwrap();
    let mut first = owner.attach(LIBRARY, bytes.clone(), &module);
    first.action(&mut literals, RETURN, INSTALL);
    owner.action(&mut literals, RETURN, RUN_11);
    let mut second = owner.attach(LIBRARY, bytes, &module);
    second.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 12))"#);
    second.action(&mut literals, RETURN, INSTALL);
    first.action(&mut literals, RETURN, RUN_11);
    first.action(&mut literals, RETURN, r#"(get "count") (i32.const 12))"#);
    second.action(&mut literals, RETURN, r#"(get "count") (i32.const 11))"#);
    assert_ne!(first.member, second.member);
    assert_eq!(
        wasm_read_global(&owner.instance.borrow(), "count"),
        Err(LINK_ERROR)
    );
    assert_eq!(
        wasm_read_member(&owner.instance.borrow(), u64::MAX, "count"),
        Err(LINK_ERROR)
    );
    for rejected in [
        r#"(module (func (export "run") (result i32)))"#,
        r#"(module (import "dispatch" "callback" (global (mut funcref))))"#,
        r#"(module (func $start unreachable) (start $start))"#,
    ] {
        let bytes = wat::parse_str(rejected).unwrap();
        assert!(wasm_attach_core(&mut owner.instance.borrow_mut(), LIBRARY, &bytes).is_err());
    }
    owner.action(&mut literals, RETURN, r#"(invoke "run") (i32.const 12))"#);
}

#[test]
fn mutable_global_aliases_keep_provider_state_across_calls_and_traps() {
    const LIBRARY: &str = "counter";
    let provider = wat::parse_str(
        r#"(module
        (global $hidden (mut i32) (i32.const 7))
        (global $value (export "value") (mut i32) (i32.const 5))
        (export "also" (global $value))
        (func (export "update") (param i32)
          local.get 0 global.get $hidden i32.add global.set $value)
        (func (export "read") (result i32) global.get $value))"#,
    )
    .unwrap();
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut guest = ScriptModule::linked(
        &literals.engine,
        r#"module
          (import "counter" "value" (global $a (mut i32)))
          (import "counter" "also" (global $b (mut i32)))
          (import "counter" "value" (global $c (mut i32)))
          (import "counter" "update" (func $update (param i32)))
          (import "counter" "read" (func $read (result i32)))
          (export "current" (global $c))
          (global $private (mut i32) (i32.const 11))
          (func (export "bump") global.get $b call $update)
          (func (export "fail") i32.const 42 global.set $a unreachable)
          (func (export "read") (result i32 i32 i32 i32 i32)
             global.get $a global.get $b global.get $c call $read global.get $private))"#,
        false,
        Some((LIBRARY, &provider)),
    );
    for (kind, action) in [
        (RETURN, r#"(get "current") (i32.const 5))"#),
        (RETURN, r#"(invoke "bump"))"#),
        (
            RETURN,
            r#"(invoke "read") (i32.const 12) (i32.const 12) (i32.const 12) (i32.const 12) (i32.const 11))"#,
        ),
        (TRAP, r#"(invoke "fail") "unreachable")"#),
        (RETURN, r#"(get "current") (i32.const 42))"#),
        (
            RETURN,
            r#"(invoke "read") (i32.const 42) (i32.const 42) (i32.const 42) (i32.const 42) (i32.const 11))"#,
        ),
    ] {
        guest.action(&mut literals, kind, action);
    }
}

#[test]
fn independent_library_names_keep_aliases_and_private_calls_separate() {
    const PRIMARY: &str = "first";
    const EXTRA: &str = "second";
    const CONSUMER: &str = r#"module
        (type $t (func (param i32) (result i32)))
        (import "second" "apply" (func $second (type $t)))
        (import "first" "apply" (func $first (type $t)))
        (import "second" "apply" (func $again (type $t)))
        (table funcref (elem $first $again))
        (func (export "run") (type $t)
          local.get 0 call $second
          i32.const 0 call_indirect (type $t)
          i32.const 1 return_call_indirect (type $t)))"#;
    let first = wat::parse_str(
        r#"(module
        (func (export "apply") (param i32) (result i32) (local i32)
          local.get 0 i32.const 3 i32.mul local.tee 1))"#,
    )
    .unwrap();
    let second = wat::parse_str(
        r#"(module
        (func $helper (param i32) (result i32) local.get 0 i32.const 2 i32.add)
        (func (export "apply") (param i32) (result i32) (local i32)
          local.get 0 local.tee 1 if (result i32)
            local.get 1 call $helper
          else
            i32.const 11
          end))"#,
    )
    .unwrap();
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut guest = ScriptModule::with_libraries(
        &literals.engine,
        CONSUMER,
        false,
        Some((PRIMARY, &first)),
        Some((EXTRA, &second)),
    );
    for action in [
        r#"(invoke "run" (i32.const 0)) (i32.const 35))"#,
        r#"(invoke "run" (i32.const 4)) (i32.const 20))"#,
    ] {
        guest.action(&mut literals, RETURN, action);
    }
    let bytes = wat::parse_str(format!("({CONSUMER}")).unwrap();
    let stateful = wat::parse_str(
        r#"(module (global (mut i32) (i32.const 8))
        (func (export "apply") (param i32) (result i32) global.get 0))"#,
    )
    .unwrap();
    let mismatch = wat::parse_str(r#"(module (func (export "apply")))"#).unwrap();
    for (label, functions) in [(PRIMARY, &second), (EXTRA, &stateful), (EXTRA, &mismatch)] {
        assert_eq!(
            wasm_link_libraries(&bytes, PRIMARY, &first, label, functions, &mut [], BUDGET).err(),
            Some(LINK_ERROR)
        );
    }
}

#[test]
fn linked_global_imports_have_checked_types_and_provider_local_indices() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    const NAME: &str = "values";
    let provider = wat::parse_str(
        r#"(module
          (global $g (export "offset") i32 (i32.const 4))
          (global $h i64 (i64.const 9))
          (global $f f32 (f32.const -3.5))
          (global $d f64 (f64.const 5.75))
          (func (export "all") (result i32 i64 f32 f64)
            global.get $g global.get $h global.get $f global.get $d))"#,
    )
    .unwrap();
    let mut module = ScriptModule::linked(
        &literals.engine,
        r#"module
          (import "values" "offset" (global $offset i32))
          (import "values" "all" (func $all (result i32 i64 f32 f64)))
          (global (mut i64) (i64.const 42))
          (memory 1)
          (data (i32.mul (global.get $offset) (i32.const 2)) "Z")
          (table 2 funcref (ref.func $all))
          (func (export "load") (result i32) i32.const 8 i32.load8_u)
          (func (export "run") (result i32 i64 f32 f64)
            i32.const 1 call_indirect (result i32 i64 f32 f64)))"#,
        false,
        Some((NAME, &provider)),
    );
    module.action(&mut literals, RETURN, r#"(invoke "load") (i32.const 90))"#);
    module.action(
        &mut literals,
        RETURN,
        r#"(invoke "run") (i32.const 4) (i64.const 9) (f32.const -3.5) (f64.const 5.75))"#,
    );
    for text in [
        r#"(module (import "values" "offset" (global i64)))"#,
        r#"(module (import "other" "offset" (global i32)))"#,
        r#"(module (import "values" "offset" (global (mut i32))))"#,
        r#"(module (import "values" "all" (global i32)))"#,
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert_eq!(wasm_validate_core(&bytes), OK, "{text}");
        assert_eq!(
            wasm_link_core(&bytes, NAME, &provider, &mut [], BUDGET).err(),
            Some(LINK_ERROR),
            "{text}"
        );
    }
}

#[test]
fn default_array_initializers_retain_identity_and_length() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(
        &literals.engine,
        r#"module
          (type $a (array i32))
          (table 3 arrayref)
          (elem (i32.const 0) arrayref (item (array.new_default $a (i32.const 5)))
                                    (item (array.new_default $a (i32.const 5))))
          (func (export "same") (param i32) (result i32)
             (ref.eq (table.get (i32.const 0)) (table.get (local.get 0))))
          (func (export "size") (param i32) (result i32)
             (array.len (table.get (local.get 0)))))"#,
        false,
    );
    for line in [
        r#"(invoke "same" (i32.const 0)) (i32.const 1))"#,
        r#"(invoke "same" (i32.const 1)) (i32.const 0))"#,
        r#"(invoke "same" (i32.const 2)) (i32.const 0))"#,
        r#"(invoke "size" (i32.const 0)) (i32.const 5))"#,
    ] {
        module.action(&mut literals, RETURN, line);
    }
    let run = wasm_invoke(
        &mut module.instance.borrow_mut(),
        "size",
        &[2],
        &mut [],
        BUDGET,
        &mut [0],
    );
    assert_eq!(run.status, NULL_REFERENCE);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_scalar_actions() {
    // Script, modules, actions (including traps), invalid, malformed.
    const FILES: [(&str, usize, usize, usize, usize); 103] = [
        ("imports.wast", 68, 127, 1, 19),
        ("elem.wast", 77, 48, 28, 5),
        ("table.wast", 18, 5, 19, 3),
        ("bulk-memory/table-sub.wast", 1, 0, 2, 0),
        ("ref_null.wast", 2, 32, 0, 0),
        ("local_init.wast", 2, 4, 4, 0),
        ("br_table.wast", 1, 161, 24, 2),
        ("unreached-valid.wast", 3, 11, 0, 0),
        ("ref.wast", 1, 0, 12, 0),
        ("skip-stack-guard-page.wast", 1, 10, 0, 0),
        ("ref_as_non_null.wast", 2, 4, 1, 0),
        ("ref_is_null.wast", 2, 18, 2, 0),
        ("br_on_null.wast", 3, 6, 1, 0),
        ("br_on_non_null.wast", 3, 8, 1, 0),
        ("call_ref.wast", 4, 27, 4, 0),
        ("return_call_ref.wast", 5, 35, 13, 0),
        ("return_call.wast", 3, 36, 14, 0),
        ("return_call_indirect.wast", 3, 50, 20, 11),
        ("table_grow.wast", 9, 43, 7, 0),
        ("memory_grow.wast", 9, 89, 9, 0),
        ("data.wast", 32, 16, 20, 1),
        ("global.wast", 9, 67, 40, 7),
        ("ref_func.wast", 3, 10, 4, 0),
        ("type.wast", 1, 0, 0, 2),
        ("type-canon.wast", 2, 0, 0, 0),
        ("type-equivalence.wast", 21, 4, 1, 0),
        ("type-rec.wast", 11, 5, 10, 0),
        ("start.wast", 5, 11, 3, 1),
        ("exports.wast", 56, 9, 32, 1),
        ("names.wast", 5, 485, 0, 0),
        ("func_ptrs.wast", 3, 26, 7, 0),
        ("inline-module.wast", 1, 0, 0, 0),
        ("token.wast", 35, 0, 0, 27),
        ("annotations.wast", 10, 0, 0, 65),
        ("comments.wast", 7, 5, 0, 5),
        ("custom.wast", 3, 0, 0, 8),
        ("binary-leb128.wast", 33, 0, 0, 58),
        ("binary.wast", 20, 0, 1, 108),
        ("id.wast", 1, 0, 0, 6),
        ("utf8-invalid-encoding.wast", 3, 0, 0, 183),
        ("obsolete-keywords.wast", 0, 0, 0, 11),
        ("memory_redundancy.wast", 1, 7, 0, 0),
        ("memory.wast", 12, 53, 22, 3),
        ("bulk-memory/table_init.wast", 41, 683, 67, 0),
        ("bulk-memory/table_copy.wast", 52, 1675, 0, 0),
        ("bulk-memory/bulk.wast", 13, 104, 0, 0),
        ("table_size.wast", 1, 36, 2, 0),
        ("table_get.wast", 1, 10, 5, 0),
        ("table_set.wast", 1, 18, 7, 0),
        ("bulk-memory/table_fill.wast", 1, 35, 9, 0),
        ("select.wast", 3, 124, 30, 0),
        ("utf8-custom-section-id.wast", 0, 0, 0, 176),
        ("utf8-import-field.wast", 0, 0, 0, 176),
        ("utf8-import-module.wast", 0, 0, 0, 176),
        ("bulk-memory/memory_fill.wast", 11, 25, 64, 0),
        ("bulk-memory/memory_init.wast", 29, 154, 67, 0),
        ("bulk-memory/memory_copy.wast", 33, 4353, 64, 0),
        ("stack.wast", 2, 5, 0, 0),
        ("local_get.wast", 1, 19, 16, 0),
        ("local_set.wast", 1, 19, 33, 0),
        ("unwind.wast", 1, 49, 0, 0),
        ("traps.wast", 4, 32, 0, 0),
        ("unreached-invalid.wast", 0, 0, 126, 0),
        ("memory_trap.wast", 2, 180, 0, 0),
        ("memory_size.wast", 4, 36, 2, 0),
        ("load.wast", 1, 37, 46, 13),
        ("left-to-right.wast", 1, 95, 0, 0),
        ("local_tee.wast", 1, 55, 42, 0),
        ("unreachable.wast", 1, 63, 0, 0),
        ("nop.wast", 1, 83, 4, 0),
        ("br.wast", 1, 76, 20, 1),
        ("br_if.wast", 1, 88, 30, 0),
        ("return.wast", 1, 63, 20, 0),
        ("block.wast", 1, 52, 155, 15),
        ("loop.wast", 1, 78, 27, 15),
        ("if.wast", 1, 124, 92, 28),
        ("func.wast", 4, 96, 52, 35),
        ("call.wast", 1, 72, 19, 2),
        ("call_indirect.wast", 3, 134, 25, 11),
        ("i32.wast", 1, 374, 83, 2),
        ("i64.wast", 1, 384, 29, 2),
        ("int_literals.wast", 1, 30, 0, 20),
        ("int_exprs.wast", 19, 89, 0, 0),
        ("forward.wast", 1, 4, 0, 0),
        ("switch.wast", 1, 26, 1, 0),
        ("labels.wast", 1, 25, 3, 0),
        ("fac.wast", 1, 7, 0, 0),
        ("f32_bitwise.wast", 1, 360, 3, 0),
        ("f64_bitwise.wast", 1, 360, 3, 0),
        ("f32_cmp.wast", 1, 2400, 6, 0),
        ("f64_cmp.wast", 1, 2400, 6, 0),
        ("address.wast", 4, 255, 1, 0),
        ("endianness.wast", 1, 68, 0, 0),
        ("float_memory.wast", 6, 84, 0, 0),
        ("store.wast", 1, 9, 51, 7),
        ("align.wast", 25, 48, 44, 48),
        ("f32.wast", 1, 2500, 11, 2),
        ("f64.wast", 1, 2500, 11, 2),
        ("float_misc.wast", 1, 470, 0, 0),
        ("conversions.wast", 1, 593, 25, 0),
        ("float_literals.wast", 2, 99, 0, 78),
        ("float_exprs.wast", 98, 829, 0, 0),
        ("const.wast", 402, 300, 0, 76),
    ];
    run_scripts(&FILES);
}

const LINKING: &str = "linking.wast";

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_gc() {
    run_scripts(&[
        ("gc/binary-gc.wast", 0, 0, 0, 1),
        ("gc/i31.wast", 7, 65, 0, 0),
        ("gc/ref_eq.wast", 1, 82, 6, 0),
        ("gc/struct.wast", 6, 19, 4, 2),
    ]);
}

#[test]
fn moving_an_earlier_memory_preserves_live_aliases_and_trapping_copy_is_atomic() {
    const ROOT: &str = "root";
    const OWNER: &str = r#"module
        (memory $first 1)
        (memory $middle (export "middle") 1 3)
        (memory $last (export "last") 1 1)
        (data (memory $last) (i32.const 0) "abc")
        (func (export "read") (result i32)
            (i32.load $last (i32.const 0))))"#;
    const GUEST: &str = r#"(module
        (memory $a (import "root" "last") 1)
        (memory $b (import "root" "middle") 1)
        (memory $c (import "root" "last") 1)
        (func (export "grow") (result i32)
            (memory.copy $a $c (i32.const 1) (i32.const 0) (i32.const 2))
            (memory.grow $b (i32.const 1)))
        (func (export "fail")
            (memory.copy $a $b (i32.const 0) (i32.const 131071) (i32.const 2))))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut owner = ScriptModule::new(&literals.engine, OWNER, false);
    let bytes = parse_named(GUEST);
    let guest = Module::new(&literals.engine, &bytes).unwrap();
    let mut guest = owner.attach(ROOT, bytes, &guest);
    guest.action(&mut literals, RETURN, r#"(invoke "grow") (i32.const 1))"#);
    guest.action(
        &mut literals,
        TRAP,
        r#"(invoke "fail") "out of bounds memory access")"#,
    );
    owner.action(
        &mut literals,
        RETURN,
        r#"(invoke "read") (i32.const 0x626161))"#,
    );
}

#[test]
fn imported_vector_globals_preserve_both_words_on_reads_and_writes() {
    const PROVIDER: &str = r#"(module
        (global (export "seed") v128 (v128.const i64x2 60 90))
        (global $g (export "value") (mut v128) (v128.const i64x2 7 9))
        (func (export "read") (result v128) global.get $g))"#;
    const CONSUMER: &str = r#"module
        (import "provider" "seed" (global $seed v128))
        (import "provider" "value" (global $value (mut v128)))
        (import "provider" "read" (func $read (result v128)))
        (global $copy v128 (global.get $seed))
        (func (export "run") (result v128 v128)
            global.get $value
            global.get $copy global.set $value
            call $read))"#;
    let bytes = wat::parse_str(PROVIDER).unwrap();
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut guest = ScriptModule::linked(
        &literals.engine,
        CONSUMER,
        false,
        Some(("provider", &bytes)),
    );
    guest.action(
        &mut literals,
        RETURN,
        r#"(invoke "run") (v128.const i64x2 7 9) (v128.const i64x2 60 90))"#,
    );
    guest.action(
        &mut literals,
        RETURN,
        r#"(invoke "run") (v128.const i64x2 60 90) (v128.const i64x2 60 90))"#,
    );
}

#[test]
fn vectors_keep_both_words_through_calls_tees_select_and_branches() {
    const MODULE: &str = r#"module
        (func $pick (param v128 i32 v128) (result v128 i32)
            (local v128)
            block (result v128)
                local.get 0 local.get 2 local.get 1 select (result v128)
                local.tee 3 br 0
            end
            drop local.get 3 local.get 1)
        (func (export "test") (result i32 v128 i32)
            i32.const 5
            v128.const i64x2 10 20 i32.const 0 v128.const i64x2 30 40 call $pick))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, MODULE, false);
    module.action(
        &mut literals,
        RETURN,
        r#"(invoke "test") (i32.const 5) (v128.const i64x2 30 40) (i32.const 0))"#,
    );
    for body in ["local.get 1", "local.get 0 i64.add", "local.get 0 drop"] {
        let text = format!("(module (func (param v128) (result v128) {body}))");
        let bytes = wat::parse_str(text).unwrap();
        assert!(Module::validate(&literals.engine, &bytes).is_err());
        assert_eq!(wasm_validate_core(&bytes), INVALID);
    }
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_relaxed_simd() {
    run_scripts(&[
        ("relaxed-simd/i16x8_relaxed_q15mulr_s.wast", 1, 2, 0, 0),
        ("relaxed-simd/i32x4_relaxed_trunc.wast", 1, 0, 0, 0),
        ("relaxed-simd/i8x16_relaxed_swizzle.wast", 1, 5, 0, 0),
        ("relaxed-simd/relaxed_dot_product.wast", 1, 11, 0, 0),
        ("relaxed-simd/relaxed_laneselect.wast", 1, 11, 0, 0),
        ("relaxed-simd/relaxed_madd_nmadd.wast", 2, 18, 0, 0),
        ("relaxed-simd/relaxed_min_max.wast", 1, 24, 0, 0),
    ]);
}

#[test]
fn fused_vector_lanes_match_single_rounding_at_exponent_boundaries() {
    let bytes = wat::parse_str(
        r#"(module
        (func (export "run") (param v128 v128 v128) (result v128 v128)
            local.get 0 local.get 1 local.get 2 f32x4.relaxed_madd
            local.get 0 local.get 1 local.get 2 f64x2.relaxed_madd))"#,
    )
    .unwrap();
    let mut guest = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
    let values = [
        (0.0_f32, 0.0_f64),
        (-0.0, -0.0),
        (1.0, 1.0),
        (-1.0, -1.0),
        (0.5, 0.5),
        (-1.5, -1.5),
        (1.0 + f32::EPSILON, 1.0 + f64::EPSILON),
        (1.0 - f32::EPSILON, 1.0 - f64::EPSILON),
        (f32::from_bits(1), f64::from_bits(1)),
        (f32::MIN_POSITIVE, f64::MIN_POSITIVE),
        (f32::MAX, f64::MAX),
        (f32::MIN, f64::MIN),
        (f32::INFINITY, f64::INFINITY),
        (f32::NEG_INFINITY, f64::NEG_INFINITY),
        (f32::NAN, f64::NAN),
    ];
    for (a, x) in values {
        for (b, y) in values {
            for (c, z) in values {
                let args = [
                    a.to_bits().into(),
                    x.to_bits(),
                    b.to_bits().into(),
                    y.to_bits(),
                    c.to_bits().into(),
                    z.to_bits(),
                ];
                let mut results = [0; 4];
                let run = wasm_invoke(&mut guest, RUN, &args, &mut [], BUDGET, &mut results);
                assert_eq!(run.status, OK);
                let [narrow, _, _, wide] = results;
                let single = a.mul_add(b, c);
                let double = x.mul_add(y, z);
                let single_bits = if single.is_nan() { f32::NAN } else { single }.to_bits();
                let double_bits = if double.is_nan() { f64::NAN } else { double }.to_bits();
                assert_eq!(narrow as u32, single_bits, "{a} * {b} + {c}");
                assert_eq!(wide, double_bits, "{x} * {y} + {z}");
            }
        }
    }
}

// The upstream relaxed truncation script declares functions without
// invoking them. Exercise signed and unsigned saturation and zero fill.
#[test]
fn relaxed_truncation() {
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    for (op, input, expected) in [
        (
            "i32x4.relaxed_trunc_f32x4_s",
            "f32x4 nan inf -inf -3.5",
            "0 2147483647 -2147483648 -3",
        ),
        (
            "i32x4.relaxed_trunc_f32x4_u",
            "f32x4 nan inf -inf 4.5",
            "0 4294967295 0 4",
        ),
        (
            "i32x4.relaxed_trunc_f64x2_s_zero",
            "f64x2 3e10 -8.75",
            "2147483647 -8 0 0",
        ),
        (
            "i32x4.relaxed_trunc_f64x2_u_zero",
            "f64x2 3e10 -8.75",
            "4294967295 0 0 0",
        ),
    ] {
        let text =
            format!(r#"module (func (export "run") (param v128) (result v128) local.get 0 {op}))"#);
        let mut module = ScriptModule::new(&literals.engine, &text, false);
        let action =
            format!(r#"(invoke "run" (v128.const {input})) (v128.const i32x4 {expected}))"#);
        module.action(&mut literals, RETURN, &action);
    }
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_simd_floats_and_lanes() {
    run_scripts(&[
        ("simd/simd_conversions.wast", 2, 232, 18, 30),
        ("simd/simd_f32x4.wast", 2, 772, 8, 8),
        ("simd/simd_f32x4_arith.wast", 3, 1803, 16, 0),
        ("simd/simd_f32x4_cmp.wast", 2, 2581, 18, 6),
        ("simd/simd_f32x4_pmin_pmax.wast", 1, 3872, 6, 8),
        ("simd/simd_f32x4_rounding.wast", 1, 176, 8, 16),
        ("simd/simd_f64x2.wast", 2, 793, 8, 0),
        ("simd/simd_f64x2_arith.wast", 3, 1806, 16, 0),
        ("simd/simd_f64x2_cmp.wast", 2, 2659, 18, 6),
        ("simd/simd_f64x2_pmin_pmax.wast", 1, 3872, 6, 8),
        ("simd/simd_f64x2_rounding.wast", 1, 176, 8, 16),
        ("simd/simd_i32x4_trunc_sat_f32x4.wast", 1, 102, 4, 0),
        ("simd/simd_i32x4_trunc_sat_f64x2.wast", 1, 102, 4, 0),
        ("simd/simd_lane.wast", 12, 274, 83, 106),
        ("simd/simd_load.wast", 14, 17, 5, 3),
        ("simd/simd_splat.wast", 4, 158, 22, 1),
    ]);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_simd_integers() {
    run_scripts(&[
        ("simd/simd_bit_shift.wast", 2, 211, 24, 15),
        ("simd/simd_bitwise.wast", 2, 139, 28, 0),
        ("simd/simd_boolean.wast", 2, 259, 12, 4),
        ("simd/simd_const.wast", 312, 265, 0, 181),
        ("simd/simd_i16x8_arith.wast", 2, 181, 11, 0),
        ("simd/simd_i16x8_arith2.wast", 2, 151, 17, 2),
        ("simd/simd_i16x8_cmp.wast", 2, 433, 30, 0),
        ("simd/simd_i16x8_sat_arith.wast", 2, 204, 12, 4),
        ("simd/simd_i32x4_arith.wast", 2, 181, 11, 0),
        ("simd/simd_i32x4_arith2.wast", 2, 121, 14, 12),
        ("simd/simd_i32x4_cmp.wast", 2, 433, 30, 10),
        ("simd/simd_i64x2_arith.wast", 2, 187, 11, 0),
        ("simd/simd_i64x2_arith2.wast", 2, 21, 2, 0),
        ("simd/simd_i64x2_cmp.wast", 1, 102, 10, 0),
        ("simd/simd_i8x16_arith.wast", 2, 121, 8, 0),
        ("simd/simd_i8x16_arith2.wast", 2, 184, 19, 6),
        ("simd/simd_i8x16_cmp.wast", 2, 413, 30, 0),
        ("simd/simd_i8x16_sat_arith.wast", 2, 188, 12, 12),
        ("simd/simd_linking.wast", 2, 0, 0, 0),
        ("simd/simd_memory-multi.wast", 1, 0, 0, 0),
        ("simd/simd_i16x8_extadd_pairwise_i8x16.wast", 1, 16, 4, 0),
        ("simd/simd_i16x8_extmul_i8x16.wast", 1, 104, 12, 0),
        ("simd/simd_i16x8_q15mulr_sat_s.wast", 1, 26, 3, 0),
        ("simd/simd_i32x4_dot_i16x8.wast", 1, 28, 3, 0),
        ("simd/simd_i32x4_extadd_pairwise_i16x8.wast", 1, 16, 4, 0),
        ("simd/simd_i32x4_extmul_i16x8.wast", 1, 104, 12, 0),
        ("simd/simd_i64x2_extmul_i32x4.wast", 1, 104, 12, 0),
        ("simd/simd_int_to_int_extend.wast", 1, 228, 24, 0),
    ]);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_simd_memory() {
    run_scripts(&[
        ("simd/simd_address.wast", 3, 42, 2, 2),
        ("simd/simd_align.wast", 46, 8, 12, 34),
        ("simd/simd_load16_lane.wast", 1, 32, 3, 0),
        ("simd/simd_load32_lane.wast", 1, 20, 3, 0),
        ("simd/simd_load64_lane.wast", 1, 12, 3, 0),
        ("simd/simd_load8_lane.wast", 1, 48, 3, 0),
        ("simd/simd_load_extend.wast", 2, 84, 12, 6),
        ("simd/simd_load_splat.wast", 2, 112, 8, 4),
        ("simd/simd_load_zero.wast", 2, 27, 4, 6),
        ("simd/simd_select.wast", 1, 6, 0, 0),
        ("simd/simd_store.wast", 2, 17, 6, 3),
        ("simd/simd_store16_lane.wast", 1, 32, 3, 2),
        ("simd/simd_store32_lane.wast", 1, 20, 3, 2),
        ("simd/simd_store64_lane.wast", 1, 12, 3, 2),
        ("simd/simd_store8_lane.wast", 1, 48, 3, 2),
    ]);
}

#[test]
fn memory64_address_and_table_ranges_cannot_wrap_into_live_storage() {
    const MODULE: &str = r#"module
        (memory 1)
        (memory $first i64 1)
        (memory $last i64 1)
        (table i64 2 funcref)
        (data (memory $first) (i64.const 0) "a")
        (data (memory $last) (i64.const 0) "b")
        (func (export "read") (result i32 i32)
            i64.const 0 i32.load $first
            i64.const 0 i32.load $last)
        (func (export "store")
            i64.const -1 i32.const 42 i32.store $last offset=1)
        (func (export "offset")
            i64.const 0 i32.const 42 i32.store $last offset=0xffff_ffff_ffff_0000)
        (func (export "fill")
            i64.const -1 i32.const 42 i64.const 2 memory.fill $last)
        (func (export "table")
            i64.const -1 ref.null func i64.const 2 table.fill))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, MODULE, false);
    for operation in ["store", "offset", "fill"] {
        module.action(
            &mut literals,
            TRAP,
            &format!(r#"(invoke "{operation}") {ACCESS})"#),
        );
    }
    module.action(
        &mut literals,
        TRAP,
        &format!(r#"(invoke "table") {TABLE_ACCESS})"#),
    );
    module.action(
        &mut literals,
        RETURN,
        r#"(invoke "read") (i32.const 97) (i32.const 98))"#,
    );
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_memory64() {
    run_scripts(&[
        ("memory64/address64.wast", 4, 238, 0, 0),
        ("memory64/align64.wast", 26, 48, 37, 46),
        ("memory64/binary_leb128_64.wast", 1, 0, 0, 1),
        ("memory64/bulk64.wast", 5, 65, 0, 0),
        ("memory64/call_indirect64.wast", 1, 1, 0, 0),
        ("memory64/endianness64.wast", 1, 68, 0, 0),
        ("memory64/float_memory64.wast", 6, 84, 0, 0),
        ("memory64/load64.wast", 1, 37, 47, 13),
        ("memory64/memory64-imports.wast", 40, 30, 0, 0),
        ("memory64/memory64.wast", 10, 45, 14, 0),
        ("memory64/memory_copy64.wast", 33, 4353, 64, 0),
        ("memory64/memory_copy_mixed.wast", 1, 36, 6, 0),
        ("memory64/memory_fill64.wast", 11, 25, 64, 0),
        ("memory64/memory_grow64.wast", 5, 49, 0, 0),
        ("memory64/memory_init64.wast", 29, 154, 67, 0),
        ("memory64/memory_redundancy64.wast", 1, 7, 0, 0),
        ("memory64/memory_trap64.wast", 2, 170, 0, 0),
        ("memory64/table64.wast", 12, 0, 2, 0),
        ("memory64/table_copy64.wast", 52, 1675, 0, 0),
        ("memory64/table_copy_mixed.wast", 1, 0, 3, 0),
        ("memory64/table_fill64.wast", 1, 70, 9, 0),
        ("memory64/table_get64.wast", 1, 10, 0, 0),
        ("memory64/table_grow64.wast", 2, 25, 0, 0),
        ("memory64/table_init64.wast", 44, 776, 67, 0),
        ("memory64/table_set64.wast", 1, 18, 0, 0),
        ("memory64/table_size64.wast", 1, 36, 0, 0),
    ]);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_multi_memory() {
    run_scripts(&[
        ("multi-memory/address0.wast", 1, 91, 0, 0),
        ("multi-memory/address1.wast", 1, 126, 0, 0),
        ("multi-memory/align0.wast", 1, 4, 0, 0),
        ("multi-memory/binary0.wast", 5, 0, 0, 2),
        ("multi-memory/data0.wast", 7, 0, 0, 0),
        ("multi-memory/data1.wast", 0, 14, 0, 0),
        ("multi-memory/data_drop0.wast", 1, 10, 0, 0),
        ("multi-memory/exports0.wast", 8, 0, 0, 0),
        ("multi-memory/float_exprs0.wast", 1, 13, 0, 0),
        ("multi-memory/float_exprs1.wast", 1, 2, 0, 0),
        ("multi-memory/float_memory0.wast", 2, 28, 0, 0),
        ("multi-memory/imports0.wast", 1, 6, 0, 0),
        ("multi-memory/imports1.wast", 1, 4, 0, 0),
        ("multi-memory/imports2.wast", 5, 14, 0, 0),
        ("multi-memory/imports3.wast", 1, 8, 0, 0),
        ("multi-memory/imports4.wast", 5, 8, 0, 0),
        ("multi-memory/linking0.wast", 1, 4, 0, 0),
        ("multi-memory/linking1.wast", 4, 9, 0, 0),
        ("multi-memory/linking2.wast", 2, 8, 0, 0),
        ("multi-memory/linking3.wast", 2, 10, 0, 0),
        ("multi-memory/load0.wast", 1, 2, 0, 0),
        ("multi-memory/load1.wast", 2, 15, 0, 0),
        ("multi-memory/load2.wast", 1, 37, 0, 0),
        ("multi-memory/memory-multi.wast", 2, 4, 0, 0),
        ("multi-memory/memory_copy0.wast", 1, 28, 0, 0),
        ("multi-memory/memory_copy1.wast", 1, 13, 0, 0),
        ("multi-memory/memory_fill0.wast", 1, 15, 0, 0),
        ("multi-memory/memory_grow.wast", 3, 47, 0, 0),
        ("multi-memory/memory_init0.wast", 1, 12, 0, 0),
        ("multi-memory/memory_size0.wast", 1, 7, 0, 0),
        ("multi-memory/memory_size1.wast", 1, 14, 0, 0),
        ("multi-memory/memory_size2.wast", 1, 20, 0, 0),
        ("multi-memory/memory_size3.wast", 0, 0, 2, 0),
        ("multi-memory/memory_size_import.wast", 2, 4, 0, 0),
        ("multi-memory/memory_trap0.wast", 1, 13, 0, 0),
        ("multi-memory/memory_trap1.wast", 1, 167, 0, 0),
        ("multi-memory/start0.wast", 1, 8, 0, 0),
        ("multi-memory/store0.wast", 1, 4, 0, 0),
        ("multi-memory/store1.wast", 3, 8, 0, 0),
        ("multi-memory/store2.wast", 2, 22, 0, 0),
        ("multi-memory/traps0.wast", 1, 14, 0, 0),
    ]);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_gc_casts() {
    run_scripts(&[
        ("gc/extern.wast", 2, 17, 4, 0),
        ("gc/ref_test.wast", 4, 70, 3, 0),
        ("gc/ref_cast.wast", 4, 48, 4, 0),
        ("gc/br_on_cast.wast", 4, 32, 6, 0),
        ("gc/br_on_cast_fail.wast", 4, 32, 6, 0),
        ("gc/type-subtyping.wast", 46, 37, 42, 0),
    ]);
}

#[test]
fn declared_subtypes_flow_through_arrays_structs_and_calls() {
    const SOURCE: &str = r#"module
        (type $base (sub (struct (field i32))))
        (type $child (sub $base (struct (field i32 i32))))
        (type $boxes (array (mut (ref null $base))))
        (type $read (sub (func (param (ref $base)) (result i32))))
        (type $read_child (sub $read (func (param anyref) (result i32))))
        (func $get (type $read_child)
            (struct.get $base 0 (ref.cast (ref $base) (local.get 0))))
        (elem declare func $get)
        (func (export "run") (result i32 i32)
            (local $row (ref $boxes))
            (local.set $row (array.new_default $boxes (i32.const 1)))
            (array.set $boxes (local.get $row) (i32.const 0)
                (struct.new $child (i32.const 41) (i32.const 43)))
            (call_ref $read
                (ref.as_non_null (array.get $boxes (local.get $row) (i32.const 0)))
                (ref.func $get))
            (struct.get $child 1 (ref.cast (ref $child)
                (array.get $boxes (local.get $row) (i32.const 0))))))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, SOURCE, false);
    module.action(
        &mut literals,
        RETURN,
        r#"(invoke "run") (i32.const 41) (i32.const 43))"#,
    );
}

#[test]
fn host_words_that_look_like_objects_or_i31_remain_external() {
    let bytes = parse_named(
        r#"(module
            (type $s (struct))
            (global $existing (ref $s) (struct.new_default $s))
            (func (export "run") (param externref) (result i32 anyref externref)
                (ref.test eqref (any.convert_extern (local.get 0)))
                (any.convert_extern (local.get 0))
                (extern.convert_any (any.convert_extern (local.get 0)))))"#,
    );
    let mut instance = wasm_open_core(&bytes, &mut [], BUDGET).unwrap();
    const OWNER: &str = "owner";
    const READ: &str = "read";
    let guest = parse_named(
        r#"(module
        (func (export "read") (param externref) (result anyref i64)
            (any.convert_extern (local.get 0)) (i64.const -1)))"#,
    );
    let member = wasm_attach_member(&mut instance, 0, OWNER, &guest, &mut [], BUDGET).unwrap();
    for id in [1, I31_MARKER, 1 << 63, u64::MAX] {
        let mut results = [0; 3];
        let status = wasm_invoke(&mut instance, RUN, &[id], &mut [], BUDGET, &mut results);
        assert_eq!(status.status, OK, "{id}");
        assert_eq!(results, [0, id, id]);
        let mut pair = [0; 2];
        let call = wasm_invoke_member(
            &mut instance,
            member,
            READ,
            &[id],
            &mut [],
            BUDGET,
            &mut pair,
        );
        assert_eq!(call.status, OK);
        assert_eq!(pair, [id, u64::MAX]);
    }
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_gc_arrays() {
    run_scripts(&[
        ("gc/array.wast", 7, 41, 6, 1),
        ("gc/array_copy.wast", 2, 38, 4, 0),
        ("gc/array_fill.wast", 1, 26, 3, 0),
        ("gc/array_init_data.wast", 3, 43, 2, 0),
        ("gc/array_init_elem.wast", 3, 30, 3, 0),
        ("gc/array_new_data.wast", 6, 24, 0, 0),
        ("gc/array_new_elem.wast", 5, 19, 0, 0),
    ]);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_exceptions() {
    run_scripts(&[
        ("exceptions/tag.wast", 6, 4, 2, 0),
        ("exceptions/cast.wast", 1, 4, 0, 0),
        ("exceptions/throw.wast", 1, 9, 3, 0),
        ("exceptions/throw_ref.wast", 2, 18, 2, 0),
        ("exceptions/try_table.wast", 6, 55, 9, 2),
    ]);
}

#[test]
fn member_exception_handlers_relocate_and_keep_saved_payloads() {
    const OWNER: &str = r#"module
        (tag $event (export "event") (param i32))
        (func (export "raise") (param i32) (throw $event (local.get 0))))"#;
    const MEMBER: &str = r#"(module
        (import "owner" "event" (tag $event (param i32)))
        (import "owner" "raise" (func $raise (param i32)))
        (global $saved (mut exnref) (ref.null exn))
        (func (export "save") (param i32)
            (block $h (result exnref)
                (try_table (catch_all_ref $h) (call $raise (local.get 0))) unreachable)
            (global.set $saved))
        (func (export "recover") (result i32)
            (block $h (result i32)
                (try_table (catch $event $h) (throw_ref (global.get $saved))) unreachable))
        (func (export "propagate") (throw_ref (global.get $saved))))"#;
    const LIBRARY: &str = "owner";
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let owner = ScriptModule::new(&literals.engine, OWNER, false);
    let bytes = parse_named(MEMBER);
    let module = Module::new(&literals.engine, &bytes).unwrap();
    let mut first = owner.attach(LIBRARY, bytes.clone(), &module);
    let mut second = owner.attach(LIBRARY, bytes, &module);
    first.action(&mut literals, RETURN, r#"(invoke "save" (i32.const 11)))"#);
    second.action(&mut literals, RETURN, r#"(invoke "save" (i32.const 17)))"#);
    second.action(
        &mut literals,
        RETURN,
        r#"(invoke "recover") (i32.const 17))"#,
    );
    first.action(&mut literals, EXCEPTION, r#"(invoke "propagate"))"#);
    first.action(
        &mut literals,
        RETURN,
        r#"(invoke "recover") (i32.const 11))"#,
    );
}

#[test]
fn allocations_keep_table_global_and_local_roots_across_collections() {
    const SOURCE: &str = r#"module
        (type $t (struct (field i32) (field (mut (ref null $t)))))
        (table 1 (ref null $t))
        (global $saved (mut (ref null $t)) (ref.null $t))
        (func (export "run") (param $count i32) (result i32 i32 i32 i32)
            (local $local (ref null $t))
            (local $temporary (ref null $t))
            (global.set $saved (struct.new $t (i32.const 11) (ref.null $t)))
            (table.set (i32.const 0) (struct.new $t (i32.const 17) (ref.null $t)))
            (local.set $local (struct.new $t (i32.const 23)
                (struct.new $t (i32.const 31) (ref.null $t))))
            (loop $again
                (local.set $temporary (struct.new_default $t))
                (struct.set $t 1 (local.get $temporary) (local.get $temporary))
                (br_if $again (local.tee $count (i32.sub (local.get $count) (i32.const 1)))))
            (struct.get $t 0 (global.get $saved))
            (struct.get $t 0 (table.get (i32.const 0)))
            (struct.get $t 0 (local.get $local))
            (struct.get $t 0 (struct.get $t 1 (local.get $local))))
        (func (export "fresh") (result i32)
            (ref.eq (struct.new_default $t) (table.get (i32.const 0)))))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, SOURCE, false);
    // More than twice the object limit. The dead self-cycles must be reclaimed.
    for action in [
        r#"(invoke "run" (i32.const 10000)) (i32.const 11) (i32.const 17) (i32.const 23) (i32.const 31))"#,
        r#"(invoke "fresh") (i32.const 0))"#,
    ] {
        module.action(&mut literals, RETURN, action);
    }
}

#[test]
fn nested_arrays_retain_aliases_and_failed_copies_preserve_destinations() {
    const SOURCE: &str = r#"module
        (type $leaf (array (mut i8)))
        (type $tree (array (mut (ref null $leaf))))
        (global $root (mut (ref null $tree)) (ref.null $tree))
        (func (export "setup") (param $count i32)
            (global.set $root
                (array.new_fixed $tree 3
                    (array.new_fixed $leaf 1 (i32.const 123))
                    (array.new_fixed $leaf 1 (i32.const 42))
                    (ref.null $leaf)))
            (array.copy $tree $tree (global.get $root) (i32.const 1)
                (global.get $root) (i32.const 0) (i32.const 2))
            (loop $again
                (drop (array.new_default $leaf (i32.const 1)))
                (br_if $again (local.tee $count (i32.sub (local.get $count) (i32.const 1)))))
            (array.set $leaf (array.get $tree (global.get $root) (i32.const 1))
                (i32.const 0) (i32.const -1))
            (array.copy $tree $tree (global.get $root) (i32.const 0)
                (global.get $root) (i32.const 2) (i32.const 2)))
        (func (export "read") (result i32 i32)
            (array.get_u $leaf (array.get $tree (global.get $root) (i32.const 0)) (i32.const 0))
            (array.get_s $leaf (array.get $tree (global.get $root) (i32.const 2)) (i32.const 0))))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, SOURCE, false);
    module.action(
        &mut literals,
        TRAP,
        r#"(invoke "setup" (i32.const 10000)) "out of bounds array access")"#,
    );
    module.action(
        &mut literals,
        RETURN,
        r#"(invoke "read") (i32.const 255) (i32.const 42))"#,
    );
}

#[test]
fn full_live_heap_fails_and_recovers_after_releasing_roots() {
    const HEAP_BUDGET: u64 = 1_000_000;
    const FILL: &str = "fill";
    const RELEASE: &str = "release";
    let bytes = parse_named(
        r#"(module
        (type $t (struct))
        (table 4096 eqref)
        (func (export "fill") (local $i i32)
            (loop $again
                (table.set (local.get $i) (struct.new_default $t))
                (br_if $again (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (table.size))))
            (drop (struct.new_default $t)))
        (func (export "release")
            (table.fill (i32.const 0) (ref.null eq) (table.size))
            (drop (struct.new_default $t))))"#,
    );
    let mut instance = wasm_open_core(&bytes, &mut [], HEAP_BUDGET).unwrap();
    for (name, status) in [(FILL, RESOURCE), (RELEASE, OK)] {
        let result = wasm_invoke(&mut instance, name, &[], &mut [], HEAP_BUDGET, &mut []);
        assert_eq!(result.status, status, "{name}");
    }
}

#[test]
fn i31_payloads_type_tests_casts_and_equality() {
    const SOURCE: &str = r#"module
        (func (export "same") (result i32)
            (ref.eq (ref.i31 (i32.const 0)) (ref.i31 (i32.const 0x80000000))))
        (func (export "zero") (result (ref i31)) (ref.i31 (i32.const 0)))
        (func (export "negative") (result (ref i31)) (ref.i31 (i32.const -1)))
        (func (export "is") (result i32) (ref.test (ref i31) (ref.i31 (i32.const 1))))
        (func (export "nullable") (result i32) (ref.test i31ref (ref.null any)))
        (func (export "nonnull") (result i32) (ref.test (ref i31) (ref.null any)))
        (func (export "cast") (result i32) (i31.get_u (ref.cast (ref i31) (ref.null any)))))"#;
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    let mut module = ScriptModule::new(&literals.engine, SOURCE, false);
    for action in [
        r#"(invoke "same") (i32.const 1))"#,
        r#"(invoke "zero") (ref.i31))"#,
        r#"(invoke "negative") (ref.i31))"#,
        r#"(invoke "is") (i32.const 1))"#,
        r#"(invoke "nullable") (i32.const 1))"#,
        r#"(invoke "nonnull") (i32.const 0))"#,
    ] {
        module.action(&mut literals, RETURN, action);
    }
    module.action(&mut literals, TRAP, r#"(invoke "cast") "cast failure")"#);
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_instance_identity() {
    use std::{env, fs, path::PathBuf};
    const FILE: &str = "instance.wast";
    const DEFINITION: &str = "module definition ";
    const MODULE: &str = "module";
    const INSTANCE: &str = "module instance ";
    const REGISTER: &str = "register ";
    let root = PathBuf::from(env::var_os("VESPER_WASM_SPEC_CORE").unwrap());
    let source = fs::read_to_string(root.join(FILE)).unwrap();
    let forms = directives(&source);
    let definitions: HashMap<_, _> = forms
        .iter()
        .filter_map(|text| text.strip_prefix(DEFINITION))
        .map(|text| {
            (
                text.split_whitespace().next().unwrap(),
                format!("{MODULE} {text}"),
            )
        })
        .collect();
    let mut literals = Literals {
        engine: Engine::new(
            Config::new()
                .consume_fuel(true)
                .wasm_exceptions(true)
                .wasm_multi_memory(true),
        )
        .unwrap(),
        floats: HashMap::new(),
    };
    let mut instances: HashMap<&str, ScriptModule<'_>> = HashMap::new();
    let mut owners: HashMap<&str, &str> = HashMap::new();
    let mut registered = HashMap::new();
    let mut guest: Option<ScriptModule<'_>> = None;
    let mut counts = (0, 0, 0, 0);
    for text in forms {
        if let Some(rest) = text.strip_prefix(DEFINITION) {
            let id = rest.split_whitespace().next().unwrap();
            let bytes = parse_named(&format!("({}", definitions[id]));
            Module::validate(&literals.engine, &bytes).unwrap();
            assert_eq!(wasm_validate_core(&bytes), OK, "{text}");
            counts.0 += 1;
        } else if let Some(rest) = text.strip_prefix(INSTANCE) {
            let (name, definition) = rest.strip_suffix(')').unwrap().split_once(' ').unwrap();
            let instance = if let Some(&owner) = owners.get(definition) {
                // Instantiate the same binary a second time in the same store.
                let root = &instances[owner];
                let module = Module::new(&literals.engine, &root.bytes).unwrap();
                root.attach(owner, root.bytes.clone(), &module)
            } else {
                owners.insert(definition, name);
                ScriptModule::new(&literals.engine, &definitions[definition], false)
            };
            assert!(instances.insert(name, instance).is_none());
            counts.1 += 1;
        } else if let Some(rest) = text.strip_prefix(REGISTER) {
            let (label, name) = invocation_name(rest);
            let name = name.trim().strip_suffix(')').unwrap();
            assert!(instances.contains_key(name));
            assert!(registered.insert(label.into_owned(), name).is_none());
        } else if text.starts_with(MODULE) {
            let bytes = parse_named(&format!("({text}"));
            let module = Module::new(&literals.engine, &bytes).unwrap();
            assert_eq!(wasm_validate_core(&bytes), OK, "{text}");
            let mut imports = module.imports().map(|item| item.module());
            let name = imports.next().unwrap();
            let primary = &instances[registered[name]];
            let peer = imports
                .find(|&other| other != name)
                .map(|other| (other, &instances[registered[other]]));
            guest = Some(primary.attach_peer(name, peer, bytes, &module));
            counts.2 += 1;
        } else {
            let rest = text.strip_prefix(RETURN).unwrap();
            guest.as_mut().unwrap().action(&mut literals, RETURN, rest);
            counts.3 += 1;
        }
    }
    assert_eq!(counts, (2, 3, 3, 12));
    assert_eq!(registered.len(), instances.len());
}

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_linking() {
    run_scripts(&[(LINKING, 24, 139, 0, 0)]);
}

const SPECTEST: &str = "spectest";
const MEMORY_SCRIPTS: &str = "multi-memory/";
const WIDE_IMPORTS: &str = "memory64/memory64-imports.wast";
const SPEC_HOST: &str = r#"module
    (memory (export "memory") 1 2)
    (table (export "table") 10 20 funcref)
    (table (export "table64") i64 10 20 funcref)
    (global (export "global_i32") i32 (i32.const 666))
    (func (export "print"))
    (func (export "print_i32") (param i32))
    (func (export "print_i32_f32") (param i32 f32)))"#;

// All providers in a script belong to the same live store. A second
// namespace can name another member, so keep spectest in the first slot.
fn memory_member<'a>(
    modules: &HashMap<&str, ScriptModule<'a>>,
    registered: &HashMap<&str, &str>,
    module: &Module,
    bytes: Vec<u8>,
    rejection: Option<(u64, Option<Trap>)>,
) -> Option<ScriptModule<'a>> {
    let mut namespaces: Vec<_> = module.imports().map(|i| i.module()).collect();
    namespaces.sort_unstable();
    namespaces.dedup();
    if namespaces.is_empty() {
        namespaces.push(SPECTEST);
    }
    if let Some(i) = namespaces.iter().position(|&s| s == SPECTEST) {
        namespaces.swap(0, i);
    }
    let [name, others @ ..] = namespaces.as_slice() else {
        unreachable!()
    };
    let owner = &modules[registered[name]];
    let peer = match others {
        [] => None,
        [second] => Some((*second, &modules[registered[second]])),
        _ => panic!("too many memory providers {namespaces:?}"),
    };
    if let Some((status, trap)) = rejection {
        let (oracle, actual) = owner.try_attach(name, peer, &bytes, module);
        assert_eq!(oracle.unwrap_err().downcast_ref::<Trap>(), trap.as_ref());
        assert_eq!(actual, Err(status));
        None
    } else {
        Some(owner.attach_peer(name, peer, bytes, module))
    }
}

fn run_scripts(files: &[(&str, usize, usize, usize, usize)]) {
    use std::{env, fs, path::PathBuf};
    const DEFINITION: &str = "definition ";
    const DEFINITION_SCRIPTS: [&str; 4] = [
        "memory.wast",
        "table.wast",
        "memory64/memory64.wast",
        "memory64/table64.wast",
    ];
    const INLINE_FUNC: &str = "(func";
    const LEADING_COMMENT: &str = ";;";
    const BLOCK_COMMENT: &str = "(;";
    const ANNOTATION: &str = "(@";
    const SPECTEST_IMPORT: &str = "(import \"spectest\"";
    const SPECTEST_MEMORY: &str = "(import \"spectest\" \"memory\"";
    const SPECTEST_TABLE: &str = "(import \"spectest\" \"table\"";
    const MODULE: &str = "module";
    const REGISTER: &str = "register";
    const START_TRAP: &str = "(module";
    const INVALID_MODULE: &str = "assert_invalid";
    const UNLINKABLE: &str = "assert_unlinkable";
    let root = PathBuf::from(env::var_os("VESPER_WASM_SPEC_CORE").unwrap());
    // Both interpreters link the same immutable imports and print sinks.
    // The scripts exercise call signatures without asserting on stdout.
    const PRINTS: &str = r#"
          (func (export "print")) (func (export "print_i32") (param i32))
          (func (export "print_i64") (param i64))
          (func (export "print_f32") (param f32))
          (func (export "print_f64") (param f64))
          (func (export "print_i32_f32") (param i32 f32))
          (func (export "print_f64_f64") (param f64 f64))"#;
    let prints = wat::parse_str(format!("(module {PRINTS})")).unwrap();
    let spectest = |memory: &str| {
        wat::parse_str(format!(
            r#"(module {memory} {PRINTS}
          (global (export "global_f32") f32 (f32.const 666.6))
          (global (export "global_f64") f64 (f64.const 666.6))
          (global (export "global_i32") i32 (i32.const 666))
          (global (export "global_i64") i64 (i64.const 666)))"#,
        ))
        .unwrap()
    };
    let functions = spectest("");
    let table = wat::parse_str(r#"(module (table (export "table") 10 20 funcref))"#).unwrap();
    let with_memory = spectest(r#"(memory (export "memory") 1 2)"#);
    let mut literals = Literals {
        engine: engine(),
        floats: HashMap::new(),
    };
    for &(file, modules, count, invalid, malformed) in files {
        let mut source = fs::read_to_string(root.join(file)).unwrap();
        if source.trim_start().starts_with(INLINE_FUNC) {
            source = format!("(module {source})");
        }
        let standalone = count == 0 && !source.contains(REGISTER);
        let mut definitions = 0;
        let mut current = None;
        let mut instances: HashMap<&str, ScriptModule<'_>> = HashMap::new();
        let mut registered: HashMap<&str, &str> = HashMap::new();
        let memory_store = file == WIDE_IMPORTS
            || file.starts_with(MEMORY_SCRIPTS)
                && (source.contains(SPECTEST) || source.contains(REGISTER));
        if memory_store {
            instances.insert(
                SPECTEST,
                ScriptModule::new(&literals.engine, SPEC_HOST, false),
            );
            registered.insert(SPECTEST, SPECTEST);
        }
        let mut providers: HashMap<&str, Vec<u8>> = HashMap::new();
        let mut counts = (0, 0, 0, 0);
        for text in directives(&source) {
            let mut head = text.trim_start();
            while [LEADING_COMMENT, BLOCK_COMMENT, ANNOTATION]
                .iter()
                .any(|prefix| head.starts_with(prefix))
            {
                let end = if head.starts_with(LEADING_COMMENT) {
                    '\n'
                } else {
                    ')'
                };
                head = head.split_once(end).unwrap().1.trim_start();
            }
            let split = head
                .find(|ch: char| ch.is_whitespace() || matches!(ch, ';' | '(' | ')'))
                .unwrap();
            let (kind, rest) = head.split_at(split);
            let rest = rest.trim_start();
            let registered_library = providers.iter().find_map(|(&name, bytes)| {
                text.contains(&format!("(import \"{name}\""))
                    .then_some((name, bytes.as_slice()))
            });
            let extra = (registered_library.is_some() && text.contains(SPECTEST_IMPORT))
                .then_some((SPECTEST, prints.as_slice()));
            let library = if registered_library.is_some() {
                registered_library
            } else if text.contains(SPECTEST_TABLE) {
                Some((SPECTEST, table.as_slice()))
            } else if text.contains(SPECTEST_MEMORY) {
                Some((SPECTEST, with_memory.as_slice()))
            } else if text.contains(SPECTEST_IMPORT) {
                Some((SPECTEST, functions.as_slice()))
            } else {
                None
            };
            match kind {
                MODULE => {
                    let definition = rest.strip_prefix(DEFINITION);
                    if standalone || definition.is_some() {
                        let source = if let Some(content) = definition {
                            format!("(module {content}")
                        } else {
                            format!("({text}")
                        };
                        let bytes = script_binary(&source).unwrap();
                        Module::validate(&literals.engine, &bytes).unwrap();
                        assert_eq!(wasm_validate_core(&bytes), OK, "{file} {text}");
                        if definition.is_some() {
                            definitions += 1;
                        } else {
                            // Ordinary modules still link and start without
                            // invocations. Read imports from the binary so
                            // annotations and quoted sources work as well.
                            let module = Module::new(&literals.engine, &bytes).unwrap();
                            if module.imports().len() == 0 {
                                ScriptModule::new(&literals.engine, text, false);
                            } else {
                                let host = ScriptModule::new(&literals.engine, SPEC_HOST, false);
                                host.attach(SPECTEST, bytes, &module);
                            }
                        }
                        counts.0 += 1;
                        current = None;
                        continue;
                    }
                    let isolate = matches!(file, "i32.wast" | "i64.wast");
                    let name = if rest.starts_with('$') {
                        rest.split([' ', '\n', '\t', '\r', ')']).next().unwrap()
                    } else {
                        ""
                    };
                    current = Some(name);
                    let importer = if memory_store {
                        let bytes = parse_named(&format!("({text}"));
                        let module = Module::new(&literals.engine, &bytes).unwrap();
                        memory_member(&instances, &registered, &module, bytes, None)
                    } else if registered.is_empty() {
                        None
                    } else {
                        let bytes = parse_named(&format!("({text}"));
                        let module = Module::new(&literals.engine, &bytes).unwrap();
                        let mut importer = None;
                        for import in module.imports() {
                            let Some(id) = registered.get(import.module()) else {
                                continue;
                            };
                            let owner = instances.get_mut(id).unwrap();
                            if file == LINKING {
                                importer =
                                    Some(owner.attach(import.module(), bytes.clone(), &module));
                            } else if matches!(import.ty(), wasmtime::ExternType::Table(_))
                                && module.exports().len() == 0
                            {
                                // A pure initializer has no callable exports.
                                // Later actions observe the owner's live table.
                                owner.install_elements(import.module(), &bytes, &module);
                                current = None;
                            } else if matches!(
                                import.ty(),
                                wasmtime::ExternType::Global(_) | wasmtime::ExternType::Func(_)
                            ) {
                                importer = Some(ScriptModule::linked(
                                    &literals.engine,
                                    text,
                                    isolate,
                                    Some((import.module(), &owner.bytes)),
                                ));
                            } else {
                                importer = Some(owner.import_storage(
                                    import.module(),
                                    bytes.clone(),
                                    &module,
                                ));
                            }
                            break;
                        }
                        importer
                    };
                    if current.is_none() {
                        counts.0 += 1;
                        continue;
                    }
                    instances.insert(
                        name,
                        importer.unwrap_or_else(|| {
                            ScriptModule::with_libraries(
                                &literals.engine,
                                text,
                                isolate,
                                library,
                                extra,
                            )
                        }),
                    );
                    counts.0 += 1;
                }
                REGISTER => {
                    let (name, target) = rest
                        .trim()
                        .strip_prefix('"')
                        .unwrap()
                        .split_once('"')
                        .unwrap();
                    let target = target.strip_suffix(')').unwrap().trim();
                    if target.is_empty() && (file == LINKING || memory_store) {
                        if let Some(id) = current.filter(|id| !id.is_empty()) {
                            assert!(registered.insert(name, id).is_none());
                            continue;
                        }
                        let guest = instances.remove(current.unwrap()).unwrap();
                        assert!(instances.insert(name, guest).is_none());
                        assert!(registered.insert(name, name).is_none());
                        current = Some(name);
                    } else if target.is_empty() {
                        assert!(
                            providers
                                .insert(name, instances[current.unwrap()].bytes.clone())
                                .is_none()
                        );
                    } else {
                        assert!(instances.contains_key(target));
                        assert!(registered.insert(name, target).is_none());
                    }
                }
                INVALID_MODULE | MALFORMED => {
                    rejection(&literals.engine, kind, rest);
                    if kind == INVALID_MODULE {
                        counts.2 += 1;
                    } else {
                        counts.3 += 1;
                    }
                }
                UNLINKABLE => {
                    let module = asserted_module(rest);
                    let bytes = script_binary(module).unwrap();
                    assert_eq!(wasm_validate_core(&bytes), OK, "{text}");
                    let guest = Module::new(&literals.engine, &bytes).unwrap();
                    if memory_store {
                        memory_member(
                            &instances,
                            &registered,
                            &guest,
                            bytes,
                            Some((LINK_ERROR, None)),
                        );
                        counts.1 += 1;
                        continue;
                    }
                    let name = guest.imports().next().unwrap().module();
                    if file == LINKING && name == SPECTEST {
                        let provider = guest
                            .imports()
                            .find(|i| i.module() != SPECTEST)
                            .unwrap()
                            .module();
                        let owner = &instances[registered[provider]];
                        let (oracle, actual) = instantiate_script(
                            &literals.engine,
                            &mut Store::new(&literals.engine, ()),
                            module,
                            &bytes,
                            &mut Vec::new(),
                            Some((provider, &owner.bytes)),
                            Some((SPECTEST, &prints)),
                        );
                        assert!(
                            oracle.unwrap_err().downcast_ref::<Trap>().is_none(),
                            "{text}"
                        );
                        assert_eq!(actual.err(), Some(LINK_ERROR), "{text}");
                        counts.1 += 1;
                        continue;
                    }
                    if file == LINKING {
                        instances[registered[name]]
                            .reject_attachment(name, &bytes, &guest, LINK_ERROR, None);
                        counts.1 += 1;
                        continue;
                    }
                    let owner = library.or_else(|| {
                        registered
                            .get(name)
                            .map(|id| (name, instances[id].bytes.as_slice()))
                    });
                    assert!(owner.is_some(), "{text}");
                    let (oracle, actual) = instantiate_script(
                        &literals.engine,
                        &mut Store::new(&literals.engine, ()),
                        module,
                        &bytes,
                        &mut Vec::new(),
                        owner,
                        extra,
                    );
                    assert!(
                        oracle.unwrap_err().downcast_ref::<Trap>().is_none(),
                        "{text}"
                    );
                    assert_eq!(actual.err(), Some(LINK_ERROR), "{text}");
                    counts.1 += 1;
                }
                TRAP if rest.starts_with(START_TRAP) => {
                    let action = rest.strip_suffix(')').unwrap().trim_end();
                    let (module, expected, trap) = if let Some(m) = action.strip_suffix(ACCESS) {
                        (m, BOUNDS, Trap::MemoryOutOfBounds)
                    } else if let Some(m) = action.strip_suffix(TABLE_ACCESS) {
                        (m, BOUNDS, Trap::TableOutOfBounds)
                    } else {
                        (
                            action.strip_suffix(UNREACHABLE_CODE).unwrap(),
                            UNREACHABLE,
                            Trap::UnreachableCodeReached,
                        )
                    };
                    let bytes = wat::parse_str(module).unwrap();
                    if memory_store {
                        let guest = Module::new(&literals.engine, &bytes).unwrap();
                        if guest.imports().len() > 0 {
                            memory_member(
                                &instances,
                                &registered,
                                &guest,
                                bytes,
                                Some((expected, Some(trap))),
                            );
                            counts.1 += 1;
                            continue;
                        }
                    }
                    if file == LINKING {
                        let guest = Module::new(&literals.engine, &bytes).unwrap();
                        let name = guest.imports().next().unwrap().module();
                        instances[registered[name]].reject_attachment(
                            name,
                            &bytes,
                            &guest,
                            expected,
                            Some(trap),
                        );
                        counts.1 += 1;
                        continue;
                    }
                    let mut store = Store::new(&literals.engine, ());
                    let (oracle, actual) = instantiate_script(
                        &literals.engine,
                        &mut store,
                        module,
                        &bytes,
                        &mut Vec::new(),
                        library,
                        extra,
                    );
                    assert_eq!(
                        oracle.unwrap_err().downcast_ref::<Trap>(),
                        Some(&trap),
                        "{text}"
                    );
                    assert_eq!(actual.err(), Some(expected), "{text}");
                    counts.1 += 1;
                }
                RETURN | TRAP | EXHAUSTION | EXCEPTION | INVOKE => {
                    let op = [CALL, GET]
                        .into_iter()
                        .find(|op| rest.starts_with(op))
                        .unwrap_or("");
                    let body = rest[op.len()..].trim_start();
                    let (target, action) = if body.starts_with('$') {
                        let (id, words) = body.split_once(char::is_whitespace).unwrap();
                        (
                            id,
                            std::borrow::Cow::Owned(format!("{op}{}", words.trim_start())),
                        )
                    } else {
                        (current.unwrap(), std::borrow::Cow::Borrowed(rest))
                    };
                    instances
                        .get_mut(target)
                        .unwrap()
                        .action(&mut literals, kind, &action);
                    counts.1 += 1;
                }
                _ => panic!("unexpected directive {file} {kind}"),
            }
        }
        assert_eq!(
            definitions,
            usize::from(DEFINITION_SCRIPTS.contains(&file)),
            "{file}"
        );
        assert_eq!(counts, (modules, count, invalid, malformed), "{file}");
    }
}

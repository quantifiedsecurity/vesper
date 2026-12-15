//! Compare the Vesper interpreter against the current component-host backend.
#![cfg(all(not(target_arch = "wasm32"), feature = "component-host"))]
use vesper_nexus::interpreter::*;
use vesper_nexus::ring::{FILTER_EVEN_DOUBLE_WAT, FILTER_THRESHOLD_WAT};
use wasmtime::{Config, Engine, Instance, Memory, MemoryType, Module, Store, Trap};

const BUDGET: u64 = 50000;
const PAGE: usize = 65536;
const RUN: &str = "run";
const FILTER: &str = "filter";

fn engine() -> Engine {
    Engine::new(Config::new().consume_fuel(true)).unwrap()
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

// The integer scripts at WebAssembly/spec c92c47aa986f7e88a1bf355a17aaeeaa401f23ca
// put one export and one assertion per line. Isolate each exported function
// in a single-entry module, preserving its signature and body. This reader
// only handles the integer invocation grammar in these two pinned files.
fn bits(value: &str, narrow: bool) -> u64 {
    const HEX: u32 = 16;
    let digits = value.trim_start_matches('-').replace('_', "");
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

#[test]
#[ignore = "set VESPER_WASM_SPEC_CORE to the pinned upstream test/core directory"]
fn upstream_integer_actions() {
    use std::{collections::HashMap, env, fs, path::PathBuf};
    use wasmtime::Val;
    const FILES: [(&str, usize, usize); 2] = [("i32.wast", 374, 83), ("i64.wast", 384, 29)];
    const ASSERT_INVALID: &str = "(assert_invalid";
    const TYPE_MISMATCH: &str = "\"type mismatch\"";
    const EXPORT: &str = "(func (export \"";
    const RETURN: &str = "(assert_return ";
    const TRAP: &str = "(assert_trap ";
    const INVOKE: &str = "(invoke \"";
    const I32_CONST: &str = "i32.const";
    const I64_CONST: &str = "i64.const";
    const DIVIDE: &str = "\"integer divide by zero\"";
    const INTEGER_OVERFLOW: &str = "\"integer overflow\"";
    let root = PathBuf::from(env::var_os("VESPER_WASM_SPEC_CORE").unwrap());
    let engine = engine();
    for (file, count, invalid) in FILES {
        let source = fs::read_to_string(root.join(file)).unwrap();
        // Add the required entry export so a missing link cannot hide a
        // validation failure. Leave every invalid function body untouched.
        const ONE_PAGE: &str = "(memory 1)";
        let mut rejected = 0;
        for assertion in source.split(ASSERT_INVALID).skip(1) {
            let (module, _) = assertion.split_once(TYPE_MISMATCH).unwrap();
            let body = module.trim().strip_suffix(')').unwrap();
            let bytes = wat::parse_str(format!("{body} (export \"run\" (func 0)))")).unwrap();
            assert!(Module::validate(&engine, &bytes).is_err(), "{module}");
            let mut memory = vec![0; if module.contains(ONE_PAGE) { PAGE } else { 0 }];
            let actual = wasm_core(&bytes, RUN, &[], &mut memory, BUDGET);
            assert_eq!(actual.status, INVALID, "{module}");
            assert_eq!(actual.consumed, 0, "{module}");
            rejected += 1;
        }
        assert_eq!(rejected, invalid, "{file}");
        let mut entries = HashMap::new();
        let mut checked = 0;
        for line in source.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix(EXPORT) {
                let (name, _) = rest.split_once('"').unwrap();
                let bytes = wat::parse_str(format!("(module {line})")).unwrap();
                let module = Module::new(&engine, &bytes).unwrap();
                assert!(entries.insert(name, (bytes, module)).is_none());
                continue;
            }
            let Some(action) = line
                .strip_prefix(RETURN)
                .or_else(|| line.strip_prefix(TRAP))
            else {
                continue;
            };
            let (name, tail) = action
                .strip_prefix(INVOKE)
                .unwrap()
                .split_once('"')
                .unwrap();
            let (args, expected) = tail.split_once(")) ").unwrap();
            let (bytes, module) = &entries[name];
            let mut input = Vec::new();
            let mut params = Vec::new();
            for arg in args.trim().strip_prefix('(').unwrap().split(") (") {
                let (ty, value) = arg.split_once(' ').unwrap();
                let n = bits(value, ty == I32_CONST);
                input.push(n);
                params.push(match ty {
                    I32_CONST => Val::I32(n as i32),
                    I64_CONST => Val::I64(n as i64),
                    _ => panic!("{line}"),
                });
            }
            let mut store = Store::new(&engine, ());
            store.set_fuel(BUDGET).unwrap();
            let mut output = [Val::I32(0)];
            let result = Instance::new(&mut store, module, &[])
                .unwrap()
                .get_func(&mut store, name)
                .unwrap()
                .call(&mut store, &params, &mut output);
            let actual = wasm_core(bytes, name, &input, &mut [], BUDGET);
            let expected = expected.strip_suffix(')').unwrap();
            if line.starts_with(TRAP) {
                let (status, trap) = match expected {
                    DIVIDE => (DIV_ZERO, Trap::IntegerDivisionByZero),
                    INTEGER_OVERFLOW => (OVERFLOW, Trap::IntegerOverflow),
                    _ => panic!("{line}"),
                };
                assert_eq!(actual.status, status, "{line}");
                assert_eq!(
                    result.unwrap_err().downcast_ref::<Trap>(),
                    Some(&trap),
                    "{line}"
                );
            } else {
                result.unwrap();
                let (ty, value) = expected
                    .strip_prefix('(')
                    .unwrap()
                    .strip_suffix(')')
                    .unwrap()
                    .split_once(' ')
                    .unwrap();
                let oracle = match output[0] {
                    Val::I32(n) if ty == I32_CONST => u64::from(n as u32),
                    Val::I64(n) if ty == I64_CONST => n as u64,
                    _ => panic!("{line}"),
                };
                assert_eq!(oracle, bits(value, ty == I32_CONST), "{line}");
                assert_eq!(actual.status, OK, "{line}");
                assert_eq!(actual.value, oracle, "{line}");
            }
            assert_eq!(
                actual.consumed,
                BUDGET - store.get_fuel().unwrap(),
                "{line}"
            );
            checked += 1;
        }
        assert_eq!(checked, count, "{file}");
    }
}

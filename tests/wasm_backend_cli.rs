//! `vesper build --target wasm32-wasip2`: the CLI writes a component that
//! Wasmtime 50 instantiates and runs.
use std::process::Command;
use wasmtime::{
    Config, Engine, Store,
    component::{Component, Linker, Val},
};

fn vesper() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vesper"))
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-wasm-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn build_writes_a_runnable_component() {
    let out = temp("shapes.wasm");
    let status = vesper()
        .args([
            "build",
            "--target",
            "wasm32-wasip2",
            "tests/fixtures/wasm_backend/shapes.ves",
            "-o",
        ])
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    assert!(String::from_utf8_lossy(&status.stdout).contains("wasm32-wasip2 component"));
    let bytes = std::fs::read(&out).unwrap();
    let mut stripped = bytes.clone();
    vesper::wasm_backend::strip_component_names(&mut stripped).unwrap();
    assert_eq!(
        stripped.len(),
        bytes.len(),
        "optimized output retains names"
    );

    let unoptimized = temp("shapes-with-names.wasm");
    let result = vesper()
        .args([
            "build",
            "--no-opt",
            "--target",
            "wasm32-wasip2",
            "tests/fixtures/wasm_backend/shapes.ves",
            "-o",
        ])
        .arg(&unoptimized)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut with_names = std::fs::read(unoptimized).unwrap();
    let named_size = with_names.len();
    vesper::wasm_backend::strip_component_names(&mut with_names).unwrap();
    assert!(with_names.len() < named_size);
    let mut config = Config::new();
    config.wasm_component_model(true);
    let engine = Engine::new(&config).unwrap();
    let component = Component::new(&engine, &bytes).unwrap();
    let mut store = Store::new(&engine, ());
    let instance = Linker::<()>::new(&engine)
        .instantiate(&mut store, &component)
        .unwrap();
    let iface = instance
        .get_export_index(&mut store, None, vesper::wasm_backend::ENTRY_INTERFACE)
        .unwrap();
    let main = instance
        .get_export_index(&mut store, Some(&iface), "main")
        .unwrap();
    let main = instance.get_func(&mut store, main).unwrap();
    let mut results = [Val::Bool(false)];
    main.call(&mut store, &[], &mut results).unwrap();
    // The evaluator prints (12, 110) for this fixture.
    assert_eq!(results[0], Val::Tuple(vec![Val::S64(12), Val::S64(110)]));
    let run = vesper()
        .args(["run", "tests/fixtures/wasm_backend/shapes.ves"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "(12, 110)");
}

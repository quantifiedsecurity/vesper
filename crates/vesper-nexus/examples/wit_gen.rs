//! Print the bindings generated for a WIT file (default: `PLUGIN_WIT`).
//!
//! ```sh
//! cargo run -p vesper-nexus --example wit_gen -- [file.wit [world]] [--rust] [--native]
//! ```
//!
//! `--native` uses the bounded Vesper reader and emitter. A rejection
//! reports the native WIT status. The default uses wit-parser diagnostics.

#[cfg(not(target_arch = "wasm32"))]
fn print_native(source: &str, world: Option<&str>, rust: bool) {
    use std::io::Write;
    use vesper_nexus::wit_gen::{wit_rust, wit_vesper};

    let emit = if rust { wit_rust } else { wit_vesper };
    let bytes = emit(source.as_bytes(), world.unwrap_or_default()).unwrap_or_else(|status| {
        eprintln!("native WIT generation failed with status {status}");
        std::process::exit(1)
    });
    std::io::stdout().write_all(&bytes).unwrap_or_else(|error| {
        eprintln!("writing bindings failed: {error}");
        std::process::exit(1)
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rust = args.iter().any(|a| a == "--rust");
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let source = match positional.first() {
        Some(path) => std::fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(2)
        }),
        None => vesper_nexus::PLUGIN_WIT.to_string(),
    };
    let world = positional.get(1).map(|s| s.as_str());
    if args.iter().any(|a| a == "--native") {
        #[cfg(not(target_arch = "wasm32"))]
        return print_native(&source, world, rust);
        #[cfg(target_arch = "wasm32")]
        {
            eprintln!("--native requires the Vesper library on a native host");
            std::process::exit(2)
        }
    }
    match vesper_nexus::wit_gen::generate(&source, world) {
        Ok(b) => print!("{}", if rust { b.rust } else { b.vesper }),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}

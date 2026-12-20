//! Print the bindings generated for a WIT file (default: `PLUGIN_WIT`).
//!
//! ```sh
//! cargo run -p vesper-nexus --example wit_gen -- [file.wit [world]] [--rust] [--native]
//! ```
//!
//! `--native` uses the bounded Vesper reader and emitter. A rejection
//! reports the available input diagnostic or the native WIT status.

#[cfg(not(target_arch = "wasm32"))]
fn print_native(source: &str, world: Option<&str>, rust: bool) {
    use std::io::Write;
    use vesper_nexus::wit_gen::{
        MAX_WIT_BYTES, WIT_COLLISION, WIT_PARSE, WIT_TOO_LARGE, WIT_UNSUPPORTED, WIT_WORLD,
        WitGenError, wit_bindings, wit_bindings_for, wit_diagnostic, wit_diagnostic_for,
    };

    let source = source.as_bytes();
    let result = match world {
        Some(selector) => wit_bindings_for(source, selector),
        None => wit_bindings(source, ""),
    };
    let bindings = result.unwrap_or_else(|status| {
        if status == WIT_TOO_LARGE && source.len() > MAX_WIT_BYTES {
            let error = WitGenError::TooLarge {
                len: source.len(),
                max: MAX_WIT_BYTES,
            };
            eprintln!("{error}");
            std::process::exit(1);
        }
        if matches!(
            status,
            WIT_PARSE | WIT_WORLD | WIT_UNSUPPORTED | WIT_COLLISION
        ) {
            let diagnostic = match world {
                Some(selector) => wit_diagnostic_for(source, selector),
                None => wit_diagnostic(source, ""),
            };
            let message = diagnostic.as_ref().message();
            if !message.as_slice().is_empty() {
                let detail = String::from_utf8_lossy(message.as_slice()).into_owned();
                match status {
                    WIT_WORLD => eprintln!("{}", WitGenError::World(detail)),
                    WIT_PARSE => eprintln!("{}", WitGenError::Parse(detail)),
                    _ => eprintln!("{detail}"),
                }
                std::process::exit(1)
            }
        }
        eprintln!("native WIT generation failed with status {status}");
        std::process::exit(1)
    });
    let view = bindings.as_ref();
    let bytes = if rust { view.rust() } else { view.vesper() };
    std::io::stdout()
        .write_all(bytes.as_slice())
        .unwrap_or_else(|error| {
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

//! An unoptimized build lowers a `handle` expression flat in Vesper, as an
//! optimized build does, while Rust walks it through its AST (#6391). The
//! object of such a build is correct but not Rust's, so the byte-for-byte
//! differentials compare only the interface, status and output of a build
//! under `--no-opt` whose package opens a handler.

use std::path::Path;

/// Whether a source line opens a `handle` expression.
pub fn opens_handler(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("handle ") || line.contains("= handle ") || line.contains("=> handle ")
}

/// Whether any `.ves` file under `dir` opens a handler.
pub fn names_handler(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let path = e.path();
        if path.is_dir() {
            names_handler(&path)
        } else if path.extension().is_some_and(|x| x == "ves") {
            std::fs::read_to_string(&path).is_ok_and(|t| t.lines().any(opens_handler))
        } else {
            false
        }
    })
}

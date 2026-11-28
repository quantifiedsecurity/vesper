//! `vesper tool-facts lint --source <list> --out <path>`: the checked facts
//! `vesper lint` analyzes, for many sources in one call (#2838, part of
//! #1397).
//!
//! The corpus differential of crates/vesper-lint (its port against the
//! frozen seed) used to link this library to build the facts. It now names
//! the sources in a list file, one path per line, and reads back
//! `{"programs": [{"path", "facts"} | {"path", "error"}]}` in the same
//! order, so it holds no compiler and the facts come from whichever `vesper`
//! ships. A source the checker panics on gets an error, as one that does
//! not check does.
use serde_json::{Value as Json, json};
use std::path::Path;

/// The kind the lint corpus differential asks for.
pub const KIND: &str = "lint";

/// The facts of every source `list` names.
pub fn lint(list: &str) -> Result<Json, String> {
    let programs: Vec<Json> = list
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|path| match program(Path::new(path)) {
            Ok(facts) => json!({ "path": path, "facts": facts }),
            Err(error) => json!({ "path": path, "error": error }),
        })
        .collect();
    Ok(json!({ "programs": programs }))
}

fn program(path: &Path) -> Result<Json, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let facts = std::panic::catch_unwind(|| vesper::tooling::lint::checked_facts(&source))
        .map_err(|_| "the checker panicked".to_string())??;
    serde_json::to_value(&facts).map_err(|e| e.to_string())
}

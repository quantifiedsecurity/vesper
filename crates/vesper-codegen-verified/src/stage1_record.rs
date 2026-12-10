//! Record `bootstrap/stage1.lock` from an evidence directory written by the
//! Rust-free Stage 1 runner (#6898), so the runner links no compiler.
//!
//! The runner writes, for every program `NAME` it measured, into the directory:
//! - `NAME.object`: the object the Stage 2 vesper emitted for the entry point;
//! - `NAME.result`: the i64 word that program returns when run natively;
//! - `NAME.evaluated`: the i64 word the evaluator returns for the same text
//!   (the independent seed result; the Rust parser's CST digest is gone);
//! - either `NAME.verified` (the verified Words executable) and
//!   `NAME.verified.result` (the word it printed), or `NAME.unavailable`
//!   (the typed refusal text).
//!
//! Program sources and the frontend are read from the repository root, so the
//! lock binds the exact corpus and frontend the runner was given.
use crate::stage1::{FrontendOutput, ProgramEvidence, ResultKind, Stage1Evidence, Stage1Lock};
use std::path::Path;

/// Frontend inputs hashed into the lock, in order (the runner file follows).
pub const FRONTEND: [&str; 6] = [
    "packages/vesper-compiler/Loom.toml",
    "packages/vesper-compiler/src/lexer.ves",
    "packages/vesper-compiler/src/cursor.ves",
    "packages/vesper-compiler/src/types_items.ves",
    "packages/vesper-compiler/src/expressions.ves",
    "packages/vesper-compiler/src/driver.ves",
];
pub const PARENT_LOCK: &str = "bootstrap/stage0_seed.lock";
pub const CORPUS_DIR: &str = "bootstrap/corpus";
pub const PROBE_SOURCE: &str = "bootstrap/byte-class-probe.ves";
/// Program name of the lexer byte-class probe in the evidence directory.
pub const PROBE_NAME: &str = "lexer-byte-classes";
const SOURCE_EXTENSION: &str = "ves";
const OBJECT: &str = "object";
const RESULT: &str = "result";
const EVALUATED: &str = "evaluated";
const VERIFIED: &str = "verified";
const VERIFIED_RESULT: &str = "verified.result";
const UNAVAILABLE: &str = "unavailable";
/// Byte-class probe range and bit weights, from `bootstrap/byte-class-probe.ves`.
const PROBE_FIRST: i64 = -1;
const PROBE_LAST: i64 = 256;
const PROBE_MULTIPLIER: i64 = 131;

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_word(path: &Path) -> Result<i64, String> {
    let text = String::from_utf8(read(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    text.trim()
        .parse()
        .map_err(|e| format!("{}: not an i64: {e}", path.display()))
}

/// The checksum the probe must return, computed independently of any compiler.
pub fn byte_class_checksum() -> i64 {
    let mut checksum = 0i64;
    for i in PROBE_FIRST..=PROBE_LAST {
        let digit = (48..=57).contains(&i);
        let upper = (65..=90).contains(&i);
        let lower = (97..=122).contains(&i) || i == 95;
        let hex = digit || (65..=70).contains(&i) || (97..=102).contains(&i) || i == 95;
        let space = [32, 9, 10, 13, 12].contains(&i);
        let bits = i64::from(digit)
            + 2 * i64::from(upper)
            + 4 * i64::from(lower)
            + 8 * i64::from(digit || upper || lower)
            + 16 * i64::from(hex)
            + 32 * i64::from(space);
        checksum = checksum.wrapping_mul(PROBE_MULTIPLIER).wrapping_add(bits);
    }
    checksum
}

struct Measured {
    name: String,
    kind: ResultKind,
    source: Vec<u8>,
    evaluated: i64,
    object: Vec<u8>,
    result: i64,
    verified: Result<(Vec<u8>, i64), String>,
}

fn measured(root: &Path, evidence: &Path) -> Result<Vec<Measured>, String> {
    let mut names: Vec<String> = std::fs::read_dir(evidence)
        .map_err(|e| format!("{}: {e}", evidence.display()))?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(&format!(".{RESULT}"))
                .filter(|stem| !stem.ends_with(&format!(".{VERIFIED}")))
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    let corpus = std::fs::read_dir(root.join(CORPUS_DIR))
        .map_err(|e| format!("{CORPUS_DIR}: {e}"))?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == SOURCE_EXTENSION)
                .then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .collect::<Vec<_>>();
    // Exactly the corpus plus the probe: a missing or extra program is an error.
    let mut expected: Vec<String> = corpus;
    expected.push(PROBE_NAME.into());
    expected.sort();
    if names != expected {
        return Err(format!(
            "evidence programs {names:?} differ from the corpus {expected:?}"
        ));
    }
    let mut out = Vec::new();
    for name in names {
        let (kind, source_path) = if name == PROBE_NAME {
            (ResultKind::LexerByteClasses, root.join(PROBE_SOURCE))
        } else {
            (
                ResultKind::CstDigest,
                root.join(CORPUS_DIR)
                    .join(format!("{name}.{SOURCE_EXTENSION}")),
            )
        };
        let file = |suffix: &str| evidence.join(format!("{name}.{suffix}"));
        let evaluated = read_word(&file(EVALUATED))?;
        if kind == ResultKind::LexerByteClasses && evaluated != byte_class_checksum() {
            return Err(format!(
                "{name}: evaluator result is not the byte-class checksum"
            ));
        }
        let verified = if file(UNAVAILABLE).exists() {
            Err(String::from_utf8(read(&file(UNAVAILABLE))?)
                .map_err(|e| e.to_string())?
                .trim()
                .to_owned())
        } else {
            Ok((read(&file(VERIFIED))?, read_word(&file(VERIFIED_RESULT))?))
        };
        out.push(Measured {
            kind,
            source: read(&source_path)?,
            evaluated,
            object: read(&file(OBJECT))?,
            result: read_word(&file(RESULT))?,
            verified,
            name,
        });
    }
    Ok(out)
}

/// Build the lock. `runner` is the root-relative path of the runner source,
/// hashed with the frontend sources; `seed` is the Stage 2 vesper that ran it.
pub fn record(
    root: &Path,
    evidence: &Path,
    target: &str,
    seed: &[u8],
    runner: &str,
) -> Result<Stage1Lock, String> {
    let measured = measured(root, evidence)?;
    let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
    for path in FRONTEND.iter().copied().chain([runner]) {
        inputs.push((path.to_owned(), read(&root.join(path))?));
    }
    let inputs: Vec<(&str, &[u8])> = inputs
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let programs: Vec<_> = measured
        .iter()
        .map(|m| ProgramEvidence {
            name: &m.name,
            kind: m.kind,
            source: &m.source,
            seed_result: m.evaluated,
            cranelift: FrontendOutput {
                artifact: &m.object,
                result: m.result,
            },
            verified: match &m.verified {
                Ok((artifact, result)) => Ok(FrontendOutput {
                    artifact,
                    result: *result,
                }),
                Err(reason) => Err(reason.as_str()),
            },
        })
        .collect();
    let parent = read(&root.join(PARENT_LOCK))?;
    Stage1Lock::record(
        target,
        &Stage1Evidence {
            parent_lock: &parent,
            seed_binary: seed,
            frontend_sources: &inputs,
            programs: &programs,
        },
    )
    .map_err(|e| e.to_string())
}

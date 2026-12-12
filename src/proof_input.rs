//! Use the same checked erasure as Stage 2 in the bootstrap compiler.
//! The compiler builds the verifier, so it cannot link it. Only modules
//! containing proof syntax require the separately built Vesper tool.
use crate::{
    ast::{Diagnostic, Span},
    lexer, tool_commands,
};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const TOOL: &str = "proof";
const REJECTED: i32 = 1;
const INVALID_SOURCE: &str = "E0002";

// Dispatch only. Leave names, comments, literals and quoted sugar
// definitions alone. The verifier decides whether a contract is valid.
fn marker(source: &str) -> Option<Span> {
    if !["proof", "calc", "invariant"]
        .iter()
        .any(|word| source.contains(word))
    {
        return None;
    }
    let lexed = lexer::sugar_lex_with_limits(source, Default::default()).ok()?;
    let mut prev = "";
    let mut quoted = false;
    let mut depth = 0usize;
    let mut in_loop = false;
    for t in lexed.tokens.iter().filter(|t| !t.kind.trivia()) {
        let word = &source[t.span.clone()];
        if quoted {
            match word {
                "{" => depth += 1,
                "}" if depth > 0 => {
                    depth -= 1;
                    quoted = depth != 0;
                }
                _ => {}
            }
        } else {
            match (prev, word) {
                ("@", "proof") | ("ghost", "calc") => return Some(t.span.clone()),
                (_, "invariant") if in_loop && prev != "while" => return Some(t.span.clone()),
                (_, "while") => in_loop = true,
                (_, "{" | "}" | ";") => in_loop = false,
                ("" | "pub" | "}" | ";" | "lean_notation", "sugar") => quoted = true,
                _ => {}
            }
        }
        prev = word;
    }
    None
}

fn rejected(text: &str, source: &str, marker: Span) -> Diagnostic {
    let (range, reason) = text.split_once(' ').unwrap_or(("", text));
    let span = range.split_once("..").and_then(|(start, end)| {
        let range = start.parse().ok()?..end.parse().ok()?;
        source
            .get(range.clone())
            .filter(|v| !v.is_empty())
            .map(|_| range)
    });
    Diagnostic::new(INVALID_SOURCE, reason, span.unwrap_or(marker))
}

pub(crate) fn prepare(source: &str) -> Result<Option<String>, Diagnostic> {
    let Some(site) = marker(source) else {
        return Ok(None);
    };
    let fail = |message| Diagnostic::new(INVALID_SOURCE, message, site.clone());
    let path = tool_commands::locate(TOOL).ok_or_else(|| fail(
        "source verification requires vesper-proof beside vesper or on PATH (build //:vesper_tool_proof)".to_owned()
    ))?;
    let mut child = Command::new(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| fail(format!("could not launch vesper-proof: {e}")))?;
    // The verifier reads to EOF before writing its answer. Close the
    // pipe and reap the child even if it refuses an oversize input.
    let sent = child
        .stdin
        .take()
        .expect("piped source")
        .write_all(source.as_bytes());
    let output = child
        .wait_with_output()
        .map_err(|e| fail(format!("vesper-proof: {e}")))?;
    sent.map_err(|e| fail(format!("could not supply verification input: {e}")))?;
    let text = String::from_utf8(output.stdout)
        .map_err(|e| fail(format!("invalid verification output: {e}")))?;
    if output.status.code() == Some(REJECTED) && !text.is_empty() {
        return Err(rejected(&text, source, site));
    }
    if !output.status.success() || text.len() != source.len() {
        return Err(fail(format!(
            "verification did not produce a complete module ({})",
            output.status
        )));
    }
    Ok((text != source).then_some(text))
}

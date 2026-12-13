//! Source migrations for usage qualifiers and checked call markers.
use std::collections::BTreeMap;
use std::path::Path;
use vesper::ast::Pass;
use vesper::check::{self, call_markers};
use vesper::lexer::{self, TokenKind as K};
use vesper::tooling::doc::sources::{SourceLimits, package_root};
use vesper::{ffi_lowering, packages, parser};

pub const CALL_MODES: &str = "--call-modes";
pub const USAGE_MODES: &str = "--usage-modes";
const CALL_MODES_HELP: &str = "Usage: vesper migrate --call-modes FILE [--write]\n\nInsert explicit inout and non-copy sink argument markers using the checked signatures. Print the checked result, or update FILE with --write.\n";
const USAGE_MODES_HELP: &str = "Usage: vesper migrate --usage-modes FILE [--write]\n\nConvert legacy usage-mode bounds, function types and field annotations to leading qualifiers. Print the parsed result, or update FILE with --write.\n";

pub fn run(args: Vec<String>) -> Result<(), String> {
    let [flag, rest @ ..] = args.as_slice() else {
        return Err(CALL_MODES_HELP.into());
    };
    let help = match flag.as_str() {
        CALL_MODES => CALL_MODES_HELP,
        USAGE_MODES => USAGE_MODES_HELP,
        _ => return Err(CALL_MODES_HELP.into()),
    };
    if matches!(rest, [arg] if matches!(arg.as_str(), "--help" | "-h")) {
        print!("{help}");
        return Ok(());
    }
    let (file, write) = match rest {
        [file] => (file, false),
        [file, write] if write == "--write" => (file, true),
        _ => return Err(help.into()),
    };
    let path = Path::new(file);
    let (source, permissions) = crate::lint_commands::read_source(path)?;
    let candidate = if flag == USAGE_MODES {
        parser::migrate_usage_modes(&source)?
    } else {
        rewrite_call_modes(path, &source)?
    };
    if write {
        if candidate != source {
            crate::lint_commands::replace_source(path, &source, &candidate, permissions)?;
        }
    } else {
        print!("{candidate}");
    }
    Ok(())
}

fn rewrite_call_modes(path: &Path, source: &str) -> Result<String, String> {
    let absolute = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let (root, manifest) = package_root(
        absolute.parent().ok_or("source path has no parent")?,
        SourceLimits::default(),
    )?;
    let owner = manifest
        .as_ref()
        .filter(|_| {
            absolute.starts_with(root.join("src"))
                || absolute.starts_with(root.join(format!("src-{}", std::env::consts::OS)))
        })
        .map(|_| (root.as_path(), absolute.as_path()));
    rewrite(source, |text| {
        owner.map_or_else(
            || checked(text),
            |(root, file)| checked_package(root, file, text),
        )
    })
}

fn checked(source: &str) -> Result<Vec<call_markers::MissingMarker>, String> {
    let parsed = parser::parse_for_compilation(source, true);
    if let Some(diagnostic) = parsed.diagnostics.first() {
        return Err(format!("{}: {}", diagnostic.code, diagnostic.message));
    }
    let (checked, markers) = call_markers::collect(|| check::check(&parsed.module));
    if let Some(diagnostic) = checked.diagnostics.first() {
        return Err(format!("{}: {}", diagnostic.code, diagnostic.message));
    }
    Ok(markers)
}

fn checked_package(
    root: &Path,
    file: &Path,
    source: &str,
) -> Result<Vec<call_markers::MissingMarker>, String> {
    let package = packages::load_with_source(root, file, source)?;
    if let Some((manifest, diagnostic)) = package.manifest_errors.first() {
        return Err(format!(
            "{manifest}: {}: {}",
            diagnostic.code, diagnostic.message
        ));
    }
    if let Some(diagnostic) = package.diagnostics.first() {
        return Err(format!(
            "{}: {}",
            diagnostic.diagnostic.code, diagnostic.diagnostic.message
        ));
    }
    let relative = file.strip_prefix(root).map_err(|e| e.to_string())?;
    let source_file = package
        .root_package_files
        .iter()
        .filter_map(|&id| package.sources.files.get(id))
        .find(|entry| {
            entry
                .id
                .as_ref()
                .is_some_and(|id| id.package == package.package && id.relative == relative)
        })
        .or_else(|| {
            // A package can expose its source directory through a symlink.
            package
                .root_package_files
                .iter()
                .map(|&i| &package.sources.files[i])
                .find(|entry| {
                    Path::new(&entry.display)
                        .canonicalize()
                        .is_ok_and(|path| path == file)
                })
        })
        .ok_or("the source is outside the active package modules")?;
    // The loader may replace include_str() or expand local sugar. In that
    // case its checked offsets do not describe this on-disk text.
    if source_file.text != source {
        return Err("the package expands this file before checking its call arguments".into());
    }
    let (result, markers) = if package.vsys.is_empty() {
        let (checked, markers) = call_markers::collect(|| check::check(&package.module));
        let result = checked.diagnostics.first().map_or(Ok(()), |diagnostic| {
            Err(format!("{}: {}", diagnostic.code, diagnostic.message))
        });
        (result, markers)
    } else {
        let imports = package.imports(None)?;
        let (checked, markers) =
            call_markers::collect(|| ffi_lowering::check_module(&package.module, &imports));
        (checked.map(|_| ()).map_err(|e| e.to_string()), markers)
    };
    result?;
    let local_span = |span| source_file.local_span(&span);
    Ok(markers
        .into_iter()
        .filter_map(|marker| {
            Some(call_markers::MissingMarker {
                pass: marker.pass,
                argument: local_span(marker.argument)?,
                call: local_span(marker.call)?,
            })
        })
        .collect())
}

fn rewrite(
    source: &str,
    check: impl Fn(&str) -> Result<Vec<call_markers::MissingMarker>, String>,
) -> Result<String, String> {
    let markers = check(source)?;
    if markers.is_empty() {
        return Ok(source.to_owned());
    }
    let (tokens, _) = lexer::lex(source);
    let tokens: Vec<_> = tokens
        .into_iter()
        .filter(|token| !token.kind.trivia())
        .collect();
    let mut opening = vec![None; tokens.len()];
    let mut parens = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            K::LParen => parens.push(index),
            K::RParen => opening[index] = parens.pop(),
            _ => (),
        }
    }
    let mut edits = BTreeMap::new();
    for marker in markers {
        // A source call ends at its closing parenthesis. Ignore calls
        // introduced by desugaring until we have an editable source argument.
        let close = tokens.partition_point(|t| t.span.end < marker.call.end);
        let Some(open) = opening.get(close).copied().flatten() else {
            continue;
        };
        let Ok(mut argument) =
            tokens.binary_search_by_key(&marker.argument.start, |t| t.span.start)
        else {
            continue;
        };
        if tokens[open].span.start <= marker.call.start || argument <= open || argument >= close {
            continue;
        }
        // The AST elides redundant grouping around a place. Insert outside
        // that grouping, leaving the opening parenthesis of the call alone.
        while argument > open + 1 && tokens[argument - 1].kind == K::LParen {
            argument -= 1;
        }
        if argument != open + 1 && tokens[argument - 1].kind != K::Comma {
            continue;
        }
        let at = tokens[argument].span.start;
        let text = match marker.pass {
            Pass::Inout => "inout ",
            Pass::Sink => "sink ",
            Pass::Escrow => "escrow ",
            Pass::Out => "out ",
            Pass::In => continue,
        };
        if edits
            .insert(at, text)
            .is_some_and(|previous| previous != text)
        {
            return Err(format!("conflicting passing markers at byte {at}"));
        }
    }
    let mut candidate = source.to_owned();
    for (at, text) in edits.into_iter().rev() {
        candidate.insert_str(at, text);
    }
    if let Some(remaining) = check(&candidate)?.first() {
        return Err(format!(
            "could not locate an explicit call argument at byte {}",
            remaining.argument.start
        ));
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::{checked, rewrite};

    #[test]
    fn migrates_modes_of_places_and_preserves_copy_and_temporary_arguments() {
        let source = "
linear struct Ticket { id: u64 }
fn close(sink ticket: Ticket) -> u64 { let Ticket { id } = ticket; id }
fn add(inout n: u64, sink delta: u64) { n = n +% delta; }
fn main() -> u64 {
    let mut n = 0;
    let one = Ticket { id: 19 };
    let two = 2;
    add((n), two);
    close(/* owned */ (one)) +% close(Ticket { id: 21 }) +% n
}";
        let candidate = rewrite(source, checked).unwrap();
        assert!(candidate.contains("add(inout (n), two)"));
        assert!(candidate.contains("close(/* owned */ sink (one)) +% close(Ticket { id: 21 })"));
        assert_eq!(rewrite(&candidate, checked).unwrap(), candidate);
    }

    #[test]
    fn leaves_trait_receivers_unmarked() {
        let source = "
linear struct Ticket { id: u64 }
trait Redeem {
    fn redeem(sink self) -> u64;
}
impl Redeem for Ticket {
    fn redeem(sink self) -> u64 {
        let Ticket { id } = self;
        id
    }
}
fn main() -> u64 {
    let ticket = Ticket { id: 42 };
    ticket.redeem()
}";
        assert_eq!(rewrite(source, checked).unwrap(), source);
    }

    #[test]
    fn marks_owned_arguments_of_region_operations() {
        let source = "
linear struct Ticket { id: u64 }
fn main() -> u64 {
    region r {
        let checkpoint = r.checkpoint();
        r.commit(checkpoint);
        let old = r.checkpoint();
        r.rewind(old);
        let ticket = Ticket { id: 42 };
        let boxed = r.box(ticket);
        let Ticket { id } = r.take(boxed);
        id
    }
}";
        let candidate = rewrite(source, checked).unwrap();
        assert!(candidate.contains("r.commit(sink checkpoint);"));
        assert!(candidate.contains("r.rewind(sink old);"));
        assert!(candidate.contains("r.box(sink ticket);"));
        assert!(candidate.contains("r.take(sink boxed);"));
    }
}

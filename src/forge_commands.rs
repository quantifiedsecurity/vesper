//! Explicit bounded Tier1 commands. Never executes native code or components.
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use vesper::{
    ast::{Diagnostic, Mode, Pass},
    forge_frontend::{
        self as forge, CompileConfig, CompileLimits, ExpandedChecked, MapKind, PolicyConfig, Stage,
    },
    ir::Op,
};

const HELP: &str = "Usage: vesper forge <check|expand|lean|migrate> SOURCE [--package @local/source] [--policy FILE] [--json] [--provenance FILE]\n\nCheck declarative Expr macros using whole-body hygiene, the ordinary checker and actual compiler-derived authority.\ncheck returns bounded JSON with the source map and per-function macro provenance; expand writes exactly the fully checked expanded source.\nmigrate writes checked source with legacy Expr macro declarations converted to hygienic call sugar.\nlean writes the Lean extraction of the expanded program with `$macro_provenance` marker constants; --provenance FILE (lean only) writes the provenance manifest that `vesper proof-audit --macro-provenance` requires for theorems about expanded code.\nMacro-bearing functions must be top-level and nongeneric, with at most eight plain named parameters.\nProjected parameters, source Tier2, attributes, derives, recursive/nested macros and other categories are unsupported.\nNo native code or WASI component is executed. Existing check/LSP behavior is unchanged.\n";
const MAX_POLICY: usize = 64 * 1024;
const MAX_JSON: usize = 2 * 1024 * 1024;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Check,
    Expand,
    Lean,
    Migrate,
}
struct Args {
    check: bool,
    action: Action,
    provenance: Option<PathBuf>,
    input: PathBuf,
    package: String,
    policy: Option<PathBuf>,
}
fn args(args: &[String]) -> Result<Args, String> {
    if args.len() > 16
        || args
            .iter()
            .try_fold(0usize, |n, s| n.checked_add(s.len()))
            .is_none_or(|n| n > 16384)
    {
        return Err("source macro argument budget exceeded".into());
    }
    let action = args
        .first()
        .ok_or("missing forge action; see forge --help")?;
    let action = match action.as_str() {
        "check" => Action::Check,
        "expand" => Action::Expand,
        "lean" => Action::Lean,
        "migrate" => Action::Migrate,
        _ => return Err("expected forge check, expand, lean or migrate".into()),
    };
    let check = action == Action::Check;
    let mut provenance = None;
    let mut input = None;
    let mut package = None;
    let mut policy = None;
    let mut json = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--package" => {
                i += 1;
                let value = args.get(i).ok_or("--package requires a namespace")?;
                if value.len() > 256 || package.replace(value.clone()).is_some() {
                    return Err("duplicate or oversized package namespace".into());
                }
            }
            "--policy" => {
                i += 1;
                let value = args.get(i).ok_or("--policy requires a file")?;
                if policy.replace(PathBuf::from(value)).is_some() {
                    return Err("duplicate --policy".into());
                }
            }
            "--json" if check && !json => json = true,
            "--provenance" if action == Action::Lean => {
                i += 1;
                let value = args.get(i).ok_or("--provenance requires a file")?;
                if provenance.replace(PathBuf::from(value)).is_some() {
                    return Err("duplicate --provenance".into());
                }
            }
            value if value.starts_with('-') => {
                return Err(format!("unsupported source macro option '{value}'"));
            }
            value => {
                if input.replace(PathBuf::from(value)).is_some() {
                    return Err("only one source file is supported".into());
                }
            }
        }
        i += 1;
    }
    Ok(Args {
        check,
        action,
        provenance,
        input: input.ok_or("missing source file")?,
        package: package.unwrap_or_else(|| "@local/source".into()),
        policy,
    })
}
struct InputError {
    stage: Stage,
    message: String,
}
impl From<io::Error> for InputError {
    fn from(error: io::Error) -> Self {
        Self {
            stage: Stage::Io,
            message: error.to_string(),
        }
    }
}
fn read_regular(path: &Path, max: usize) -> Result<String, InputError> {
    if !fs::symlink_metadata(path)
        .map_err(InputError::from)?
        .is_file()
    {
        return Err(InputError {
            stage: Stage::Io,
            message: "source macros require a regular UTF-8 file without final symlinks".into(),
        });
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path).map_err(InputError::from)?;
    let metadata = file.metadata().map_err(InputError::from)?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(InputError {
            stage: Stage::Resource,
            message: "source macro file byte limit exceeded".into(),
        });
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(InputError::from)?;
    if bytes.len() > max {
        return Err(InputError {
            stage: Stage::Resource,
            message: "source macro file byte limit exceeded".into(),
        });
    }
    String::from_utf8(bytes).map_err(|_| InputError {
        stage: Stage::Io,
        message: "source macro files must be UTF-8".into(),
    })
}
struct Output {
    bytes: Vec<u8>,
}
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self
            .bytes
            .len()
            .checked_add(bytes.len())
            .is_none_or(|n| n > MAX_JSON)
        {
            return Err(io::Error::other("source macro output byte limit exceeded"));
        }
        self.bytes
            .try_reserve(bytes.len())
            .map_err(|_| io::Error::other("source macro output allocation failed"))?;
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn write_json(value: &impl Serialize) -> Result<(), String> {
    let mut output = Output { bytes: Vec::new() };
    serde_json::to_writer(&mut output, value).map_err(|e| e.to_string())?;
    output.write_all(b"\n").map_err(|e| e.to_string())?;
    io::stdout()
        .lock()
        .write_all(&output.bytes)
        .map_err(|e| e.to_string())
}
#[derive(Serialize)]
struct Success<'a> {
    schema: &'static str,
    status: &'static str,
    scope: &'static str,
    package: &'a str,
    source_blake3: String,
    expanded_blake3: String,
    source_bytes: usize,
    expanded_bytes: usize,
    macro_definitions: usize,
    invocations: usize,
    expanded_source: &'a str,
    source_map: &'a [forge::SourceMapSegment],
    audits: &'a [forge::InvocationAudit],
    provenance: &'a forge::provenance::ProvenanceTable,
}
impl<'a> From<&'a ExpandedChecked> for Success<'a> {
    fn from(value: &'a ExpandedChecked) -> Self {
        Self {
            schema: forge::SCHEMA,
            status: "expanded_checked",
            scope: "tier1_source",
            package: value.package(),
            source_blake3: blake3::Hash::from_bytes(value.original_hash())
                .to_hex()
                .to_string(),
            expanded_blake3: blake3::Hash::from_bytes(value.expanded_hash())
                .to_hex()
                .to_string(),
            source_bytes: value.original_source().len(),
            expanded_bytes: value.expanded_source().len(),
            macro_definitions: value.macro_definitions(),
            invocations: value.invocations(),
            expanded_source: value.expanded_source(),
            source_map: value.source_map(),
            audits: value.audits(),
            provenance: value.provenance(),
        }
    }
}
#[derive(Serialize)]
struct Rejected<'a> {
    schema: &'static str,
    status: &'static str,
    stage: Stage,
    message: &'a str,
    source_blake3: Option<String>,
    expanded_source: Option<&'a str>,
    diagnostics: &'a [Diagnostic],
    /// Aligned with `diagnostics`: original span and macro of each one.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    origins: &'a [Option<forge::provenance::DiagnosticOrigin>],
    source_map: [(); 0],
}
fn reject(
    check: bool,
    stage: Stage,
    message: &str,
    source: Option<&str>,
    expanded: Option<&str>,
    diagnostics: &[Diagnostic],
) -> Result<(), String> {
    reject_with_origins(check, stage, message, source, expanded, diagnostics, &[])
}
fn reject_with_origins(
    check: bool,
    stage: Stage,
    message: &str,
    source: Option<&str>,
    expanded: Option<&str>,
    diagnostics: &[Diagnostic],
    origins: &[Option<forge::provenance::DiagnosticOrigin>],
) -> Result<(), String> {
    if check {
        write_json(&Rejected {
            schema: forge::SCHEMA,
            status: "rejected",
            stage,
            message,
            source_blake3: source.map(|s| blake3::hash(s.as_bytes()).to_hex().to_string()),
            expanded_source: expanded,
            diagnostics,
            origins,
            source_map: [],
        })?;
    }
    Err(message.chars().take(4096).collect())
}
pub fn run(arguments: Vec<String>) -> Result<(), String> {
    if arguments.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return Ok(());
    }
    let check = arguments.first().is_some_and(|a| a == "check");
    let args = match args(&arguments) {
        Ok(args) => args,
        Err(e) => return reject(check, Stage::Config, &e, None, None, &[]),
    };
    let limits = CompileLimits::default();
    let source = match read_regular(&args.input, limits.max_source_bytes) {
        Ok(s) => s,
        Err(e) => return reject(args.check, e.stage, &e.message, None, None, &[]),
    };
    let policy = if let Some(path) = &args.policy {
        let text = match read_regular(path, MAX_POLICY) {
            Ok(s) => s,
            Err(e) => {
                return reject(
                    args.check,
                    Stage::Config,
                    &e.message,
                    Some(&source),
                    None,
                    &[],
                );
            }
        };
        match serde_json::from_str::<PolicyConfig>(&text) {
            Ok(policy) => policy,
            Err(e) => {
                return reject(
                    args.check,
                    Stage::Config,
                    &e.to_string(),
                    Some(&source),
                    None,
                    &[],
                );
            }
        }
    } else {
        PolicyConfig::default()
    };
    let config = CompileConfig {
        package: args.package,
        policy,
    };
    match forge::expand_source(&source, &config, limits) {
        Ok(artifact) => {
            if args.action == Action::Migrate {
                let migrated = migrate_declarations(&artifact)?;
                forge::expand_source(&migrated, &config, limits).map_err(|failure| {
                    let details = failure
                        .diagnostics()
                        .iter()
                        .map(|d| format!("{} {}", d.code, d.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "migrated source failed checking: {}\n{details}",
                        failure.message()
                    )
                })?;
                return io::stdout()
                    .lock()
                    .write_all(migrated.as_bytes())
                    .map_err(|e| e.to_string());
            }
            if args.action == Action::Lean {
                return write_lean(&artifact, args.provenance.as_deref());
            }
            if args.check {
                if let Err(error) = write_json(&Success::from(&artifact)) {
                    return reject(true, Stage::Resource, &error, Some(&source), None, &[]);
                }
                Ok(())
            } else {
                io::stdout()
                    .lock()
                    .write_all(artifact.expanded_source().as_bytes())
                    .map_err(|e| e.to_string())
            }
        }
        Err(error) => reject_with_origins(
            args.check,
            error.stage(),
            error.message(),
            Some(&source),
            error.expanded_source(),
            error.diagnostics(),
            error.origins(),
        ),
    }
}

fn migrate_declarations(artifact: &ExpandedChecked) -> Result<String, String> {
    use vesper_syntax::{
        lexer::{TokenKind, sugar_lex_with_limits},
        macro_source,
        parser::{self, SURFACE_MACRO_ARG, SURFACE_MACRO_CALL, SURFACE_MACRO_DECL},
    };

    let source = artifact.original_source();
    let surface = parser::parse_surface_with_limits(source, Default::default())
        .map_err(|error| error.to_string())?;
    let tree = surface.syntax();
    // Keep the original offsets while letting the legacy parser read only
    // declaration syntax. Other sugar and its argument expressions remain
    // in the lossless surface tree.
    let mut declarations = vec![b' '; source.len()];
    for node in tree
        .descendants()
        .filter(|node| node.kind() == SURFACE_MACRO_DECL)
    {
        let range = node.text_range();
        let span = usize::from(range.start())..usize::from(range.end());
        declarations[span.clone()].copy_from_slice(&source.as_bytes()[span]);
    }
    let declarations = String::from_utf8(declarations).map_err(|error| error.to_string())?;
    let parsed = macro_source::parse(&declarations, macro_source::Limits::default())
        .map_err(|error| error.to_string())?;
    let definition_by_name: BTreeMap<_, _> = parsed
        .definitions()
        .iter()
        .map(|definition| (&source[definition.name_span.clone()], definition.id.index()))
        .collect();
    // A migration can make the consumption of a caller place explicit only
    // when the checked legacy expansion actually moved that source argument.
    let mut moves = BTreeSet::new();
    let world = artifact.checked().world();
    for function in artifact.ir().functions.values() {
        for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
            if matches!(
                instruction.op,
                Op::Read {
                    pass: Pass::Sink,
                    ..
                }
            ) && world.mode(&instruction.ty, &function.bounds) != Mode::Copy
                && let Some(origin) =
                    forge::provenance::origin_of(artifact.source_map(), &instruction.span)
                && origin.kind == MapKind::Source
            {
                moves.insert((origin.original.start, origin.original.end));
            }
        }
    }
    let mut variants: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    let mut insertions = BTreeSet::new();
    let lexed = sugar_lex_with_limits(source, Default::default()).map_err(|e| e.to_string())?;
    if let Some(limit) = lexed.limit {
        return Err(limit.to_string());
    }
    let tokens = lexed.tokens;
    let is_consumed = |span: &vesper::ast::Span| {
        let start = tokens.partition_point(|token| token.span.start < span.start);
        let end = tokens.partition_point(|token| token.span.end <= span.end);
        let Some(argument) = tokens.get(start..end) else {
            return Err("macro argument is outside the source token ranges");
        };
        let mut significant = argument.iter().filter(|token| !token.kind.trivia());
        while let Some(first) = significant.next() {
            let last = significant.next_back().unwrap_or(first);
            if moves.contains(&(first.span.start, last.span.end)) {
                return Ok(true);
            }
            if first.kind != TokenKind::LParen || last.kind != TokenKind::RParen {
                return Ok(false);
            }
        }
        Ok(false)
    };
    for invocation in tree
        .descendants()
        .filter(|node| node.kind() == SURFACE_MACRO_CALL)
    {
        let Some(name) = invocation.first_token() else {
            continue;
        };
        let Some(&definition) = definition_by_name.get(name.text()) else {
            continue;
        };
        let consuming: Vec<_> = invocation
            .children()
            .filter(|node| node.kind() == SURFACE_MACRO_ARG)
            .map(|node| {
                let range = node.text_range();
                let span = usize::from(range.start())..usize::from(range.end());
                let consumes = is_consumed(&span)?;
                if consumes {
                    insertions.insert(span.start);
                }
                Ok(consumes)
            })
            .collect::<Result<_, &str>>()?;
        variants.entry(definition).or_default().insert(consuming);
    }
    let mut output = String::with_capacity(source.len());
    let mut start = 0;
    let append_source = |out: &mut String, mut start, end| {
        for &at in insertions.range(start..end) {
            out.push_str(&source[start..at]);
            out.push_str("sink ");
            start = at;
        }
        out.push_str(&source[start..end]);
    };
    for definition in parsed.definitions() {
        append_source(&mut output, start, definition.span.start);
        let name = &source[definition.name_span.clone()];
        let first = tokens.partition_point(|tok| tok.span.start < definition.span.start);
        let last = tokens.partition_point(|tok| tok.span.end <= definition.span.end);
        let comments = tokens[first..last]
            .iter()
            .filter(|tok| matches!(tok.kind, TokenKind::Comment | TokenKind::BlockComment));
        for comment in comments
            .clone()
            .filter(|tok| tok.span.end <= definition.quote_span.start)
        {
            output.push_str(&source[comment.span.clone()]);
            output.push('\n');
        }
        output.push_str(&format!("sugar {name}: call {{\n"));
        let rules = variants.entry(definition.id.index()).or_default();
        rules.insert(vec![false; definition.parameters.len()]);
        // Put explicitly marked place rules before the unmarked expression
        // rule, which preserves lazy and non-place arguments.
        for consuming in rules.iter().rev() {
            output.push_str(&format!("    rule ({name}!("));
            for (index, parameter) in definition.parameters.iter().enumerate() {
                if index != 0 {
                    output.push_str(", ");
                }
                let parameter = &source[parameter.name_span.clone()];
                if consuming[index] {
                    output.push_str(&format!("sink ${parameter}:place"));
                } else {
                    output.push_str(&format!("${parameter}:expr_syntax"));
                }
            }
            output.push_str(")) => {");
            output.push_str(&source[definition.quote_span.clone()]);
            output.push_str("}\n");
        }
        output.push('}');
        for comment in comments.filter(|tok| tok.span.start >= definition.quote_span.end) {
            output.push('\n');
            output.push_str(&source[comment.span.clone()]);
            output.push('\n');
        }
        start = definition.span.end;
    }
    append_source(&mut output, start, source.len());
    Ok(output)
}

/// Write the provenance manifest first (refusing to replace an existing file),
/// then the marked Lean extraction, so no Lean text is emitted whose manifest
/// was not recorded.
fn write_lean(artifact: &ExpandedChecked, manifest: Option<&Path>) -> Result<(), String> {
    let lean = forge::provenance::extract_lean(artifact)?;
    if let Some(path) = manifest {
        let bytes = serde_json::to_vec_pretty(artifact.provenance()).map_err(|e| e.to_string())?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        file.write_all(&bytes)
            .and_then(|()| file.write_all(b"\n"))
            .map_err(|e| e.to_string())?;
    }
    io::stdout()
        .lock()
        .write_all(lean.text.as_bytes())
        .map_err(|e| e.to_string())
}

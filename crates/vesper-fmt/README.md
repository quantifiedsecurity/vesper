# Bounded canonical source formatter

The Vesper CLI provides `vesper fmt --proof-comments PATH` for standalone source
contracts. It formats just the marked clauses and accepts `--check`, `--json`,
and directory paths. Long expressions wrap at logical operators, quantifier
binders, and argument boundaries within the 100-column ribbon. For example:

```vesper
// @verify ensures forall(|i: Int, j: Int| (0 <= i && i < j && j < s.view().len())
// @verify         ==> s.view()[i].cmp(s.view()[j]) != Greater)
```

A continuation uses the same leading indentation as its clause and at least
four extra spaces after `// @verify `. Keep the lines consecutive. A new
`// @verify requires …` or `// @verify ensures …` starts a separate clause.
Ordinary source formatting preserves comment payloads.


This allocating host library uses the existing `vesper-syntax` lossless lexer
and Rowan CST. It formats the grammar currently accepted by that parser; it does
not implement the entire design's new surface grammar or semantic autofixes.
No checker/native/compiler production code is changed.

`format_source(&str, FormatLimits) -> Result<FormatResult, FormatError>` returns
`output: String` and `changed: bool`. Every success has passed all of:

1. Input lexing, delimiter/chain resource guards, and production parser/CST.
2. CST token ranges/kinds/text agree exactly with the lossless lexer.
3. Lowering to a bounded Doc arena and a fixed 100-column/four-space policy.
4. Exact combined non-whitespace token kind/text conservation, including every
   comment byte in its original order relative to both comments and code.
5. Reparse and a second formatting pass giving byte-identical output.

The formatter uses a 100-column ribbon. When an expression wraps, it breaks
at the weakest operator first. For example, each operand of a long `&&` chain
can keep its member calls and comparisons on one line. Wrapped method calls
and return types indent their contents relative to the continuation line.
Delimited lists keep one item per line when they break. A `use` group
(`use a::{b, c};`) is such a list, so it stays on one line when it fits. A trailing comma
selects vertical layout even when comments follow it. Paths joined by `::`
stay together, and an indivisible token can exceed the ribbon.

Prefix `-`/`!` bind to their operand, calls/generic arguments attach to what they
apply to, and a keyword such as `return` keeps a space before `(`. Where the source
has one or more blank lines between two items or statements, exactly one is kept;
blank lines just inside a block are dropped. An item that takes more than one
line, at the top level or in an `impl`, `trait` or `test` body, is followed by
one blank line. A match arm's struct literal, call, method call, tuple or array
body stays on the `=>` line when it can't fit on a line of its own, as in
rustfmt (`None => Row {`). A block in a broken list starts its own line. A
match pattern that can't fit on one line puts each `|` alternative on its own
line, with the body after the last one's `=>` when it fits there; alternatives
that are each one literal (`103 | 104`) fill their lines instead.

Line comments always have a hard newline before the next token, including closing
delimiters. Nested block comments, CR bytes in line comments, Unicode text and
string spelling are preserved. Whitespace outside tokens is
canonicalized (up to one blank line is kept between items); a terminal LF is emitted. The ribbon counts Unicode scalar values,
not terminal cells/graphemes. Indivisible tokens and comment payloads are never
reflowed and may exceed 100 columns. Groups reserve following punctuation/brace
space; member chains have empty flat-mode break points.

`format_source` supports the fixed, nonrecursive expression-macro profile accepted
by the actual `vesper-syntax::macro_source` parser. It validates the complete
macro module before using recovery CST token locations for formatting. Formatted
output must pass the same profile again. The formatter never expands or executes
macros. Unknown invocations, other categories, repetitions, derives and nested
invocations remain errors. Bare `quote`/`quasiquote`/`syntax_quote` names retain
their conservative opaque boundary unless a complete supported macro module is
recognized. Comment and string spelling are conserved exactly.

Built-in forms such as `for` and `continue` keep their source spelling through
formatting. The parser's later lowering of these forms is independent of layout.

Stylus formats user-defined `sugar` before import resolution. Its syntax-only
parser, `vesper_syntax::parser::parse_surface_with_limits`, returns a lossless
CST for declarations, rules, typed holes, clause heads, same-line continuations,
tagged literals, and pipeline and dotted operators. For example, it keeps
`bits{…}` adjacent and keeps `} on_error(e) {` on a single line. Balanced
groups can contain tokens that acquire their meaning when a rule is expanded.
Formatting checks that the sugar nodes still cover the same tokens after
reparsing. The port-backed formatter uses this shared Rust surface parser for
both sugar and modules that mix sugar with expression-macro declarations.
The compiler matches rules and checks their expansions when running a program.
Stylus preserves the declarations and call sites so the formatted file can
still be edited and compiled as written.
See the [manuscript, sections 2.2, 7.5 and 19](../../docs/manuscript/content.typ).

Default source formatting still rejects invalid or incomplete buffers. The
separate `format_recovery_source(&str, Limits)` API offers syntax-only formatting
of independently complete top-level functions in a damaged buffer. It constructs
sealed recovery syntax, reparses eligible complete items, and formats only those
declaration spans. Every opaque/damaged gap and all bytes outside those spans
remain exact. Global lexical uncertainty rejects. There is no manufactured
checked program, semantic repair or diagnostics suppression.

The recovery result has private fields and getters for output, changed status,
original source hash, sorted disjoint byte edits and the number of safely
formatted declarations (including already canonical ones). All passes share a
cumulative work budget: parsing, fragment formatting, edit/output storage,
token/comment conservation, recovery-inventory comparison and a second complete
idempotence pass. Each replacement omits the formatter-added terminal LF so
outside whitespace cannot grow between passes. Valid large inputs can be refused
by conservative bounds.

The public `Document`/`Doc` algebra has nil, text/comment, hard/soft lines, nest,
concat and group. Opaque Doc IDs are origin-bound and reference only previously
inserted nodes, so cross-document references and cycles cannot silently resolve.
Cached flat widths and indentation arithmetic are checked. Iterative rendering
and bounded lookahead choose flat/broken groups. Both creation and rendering
charge work; repeated/shared subtrees cannot bypass output/work limits. The arena
avoids recursive Doc destruction. No O(N), timing or Rust-renderer refinement
theorem is claimed. The separate document-model proof path below has a narrower
kernel-checked comment-conservation theorem.

Defaults are 1 MiB input, 4 MiB output, 131,072 lexer tokens (twice a 64k-token
file, trivia included), 1,000,000 Doc nodes, 24 delimiter levels and 512 Mi
deterministic work units. Requested limits above the lexer's hard ceilings
(8 MiB, 262,144 tokens) are clamped; delimiter depth stays capped at 24. Files
that use source macros, and the recovery and proof profiles, keep the 8,192-token
ceiling because their parsers in `vesper-syntax` are not linear. Parser
preflight charges a fixed number of work units per token (it used to charge
N² per call), and render lookahead walks the pending stack in place, so
formatting time and work grow linearly with file size. A separate
128-component path/chain guard mirrors the parser's expression height limit:
child commas/semicolons do not reset an ancestor's unary/assignment/postfix/type
chain. Root declaration boundaries reset their own path counter, and so does a
closing `}` followed by a token that cannot continue the expression, so a block
of many methods is not a chain. Doc depth is capped
at 256. Valid but unusually complex source can be rejected by these conservative
guards. Work units count scans, conservative parser preflight, nodes, lookahead
and output bytes; they are not measured CPU instructions or an RSS limit.
Existing lexer/parser internal allocations are not converted into fallible arena
APIs. There is no OOM/crash-recovery guarantee or zero-allocation claim.

`src/fmt_commands.rs` provides `vesper fmt [PATH...] [--recovery] [--check] [--json]`.
With no PATH it formats the current directory. Directory arguments are walked
for `.ves` files in sorted order without following symlinks, skipping hidden,
`target/` and `bazel-*` directories (at most 200,000 entries). Each file uses the
single-file commit below; one failing file is reported in the `files` array and
does not stop the others. A single non-directory PATH keeps the original
single-file JSON report; multi-file runs report `file_count`, `formatted`,
`needs_format`, `errors` and per-file entries, and exit nonzero on any error or,
with `--check`, any noncanonical file.
The explicit recovery flag selects the complete-declaration mode. JSON retains
schema_version1, adds mode source/recovery, and includes the edit count in recovery
mode. Check mode never writes and reports noncanonical
source with nonzero exit. Regular UTF-8 input has no size limit beyond memory and the lexer
token ceiling (262,144 tokens); final symlinks/nonregular files are rejected. Success stages output with exclusive
creation beside the destination, preserves file permissions, syncs the staging
file, checks for observed source changes, then renames as the single commit.
All returned precommit errors preserve the input. Cleanup attempts to remove
only staging files owned by this invocation. On Windows it first clears an
inherited readonly bit on that owned stage; Unix permission bits are not changed.
A colliding existing staging name is neither made writable nor deleted. Cleanup
is best effort: an OS permission/sharing/device error can still prevent removal;
there is no process-crash or arbitrary OS-failure cleanup guarantee.
This is not crash-durable directory fsync, metadata/xattr/ownership preservation,
or a filesystem compare-and-swap against an uncoordinated concurrent writer
between the final check and rename. Callers must coordinate concurrent edits.

Editor formatting first tries ordinary/recognized-macro formatting and falls
back only for syntax/opaque errors. It reserves two 64 Mi work-unit stages from
one finite operation allowance; resource or conservation failures never retry
with a fresh budget. A recovery fallback offers only current-source UTF16 edits
for complete declarations, with syntax-only provenance. With no safe complete
declarations, formatting remains unavailable. No edit is automatically applied,
and no URI is treated as a filesystem path.

## Explicit document-model verification

```sh
vesper verify example.ves --format --json
vesper verify example.ves --format --emit-lean > FormatWitness.lean
```

This explicit operation captures the actual first rendered formatter Doc arena.
It retains the projection only after the normal source token/comment conservation,
reparse and idempotence checks succeed. A private `FormatVerification` associates
the current source/output hashes and checks that actual lexer comment payloads
match the projected document. `format_for_verification` does not create checked
program semantics or a kernel certificate by itself.

`Document::proof_model` validates current-owner Doc IDs and preflights expanded
occurrences, including shared repeated children, payload bytes, depth, retained
comment copies, metadata and work before cloning. Model fields are private and
cannot be deserialized from cached approval. The Lean witness uses only the
central structured AST, including list literals and a typed noncomputable
document definition. Source payloads remain escaped strings.

The CLI compiles the bundled total logical model and witness with real Lean
4.35.0 in private staging, then reuses the existing kernel-replay auditor with an
empty axiom policy. No accepted report or `--emit-lean` witness is published
before that replay succeeds. The report scope is `formatter_document_model`;
verification never writes the source and ordinary fmt/LSP/check do not start Lean.
The selected Lean toolchain and artifact parser remain trusted.

The model proves ordered tagged-comment conservation for arbitrary group-choice
schedules and includes the generic projection-subset/disjointness lemma. Its
public concat operation normalizes lists to binary append so strict kernel replay
requires no nested inductive recursor. Logical definitions are noncomputable to
omit unsafe codegen helpers; the auditor policy is unchanged. This is not a proof
that the Rust renderer refines Lean, that the lexer is correct, that a program is
semantically valid, or that a particular autofix is certified. Runtime token
conservation and source association remain separate checks.

The source-proof profile caps input at128KiB, output256KiB, tokens8192 and format
work128Mi units, retaining tighter caller limits. Projection/emission default to
4096 expanded nodes,128KiB payload, depth64,1MiB metadata/Lean output and64Mi work
units each. Finite HARD ceilings are explicit in ProofLimits. Default logical
work is prepaid across128Mi formatting+64Mi projection+64Mi emission; failures
never recycle a stage's allowance. Escaped printer temporaries are preflighted.
Valid larger inputs can refuse verification; this is not an RSS or timing claim.

Run the independent example with:

```sh
cargo run --manifest-path crates/vesper-fmt/Cargo.toml --example canonical
```

It formats the repository's projection fixture and asserts idempotence. The leaf
manifest also runs the real source-adapter file tests without building the native
facade. When the same root `tests/fmt_cli.rs` runs with Cargo's Vesper binary, it
uses subprocess `vesper fmt` calls instead; the coordinator validates that route.

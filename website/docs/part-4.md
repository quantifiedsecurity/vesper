# 18 Lens and the editor

Vesper Lens (`vesper lsp`, `@vesper/lsp*`, and `crates/vesper-lsp`) brings the full modal, projection, and effect checker into the editor—recovering cleanly at incomplete member accesses so half-typed lines do not cascade bogus linear-drop errors across the file.

<!-- technical-detail -->

Type half a method call and the editor already has an incomplete program to check. Vesper Lens runs the compiler's ownership, field-projection, and effect analyses directly on unsaved buffers so editor diagnostics match batch builds. When an expression is still unfinished, localized syntax and capability recovery keep that partial edit from flooding neighboring code with false leak errors.

Lens is implemented in `crates/vesper-lsp` and `crates/vesper-span` with CLI entry points in `src/lsp.rs` and `src/check.rs`, shipping `vesper lsp` over bounded stdio JSON-RPC frames and `vesper check [--json]` for batch verification. Its ownership, place-splitting, and guard-stack rules connect to `lean/VesperUnifiedTypeTheory.lean` and `lean/OrderedContexts.lean`. Per `REVIEW-STATUS.md`, the sub-2-millisecond keystroke budget is a design target requiring workload-specific measurement, `GRAM-01` through `GRAM-06` note that the surface grammar is not yet proven unambiguous, and `TYPE-09` plus `REPO-02` leave full source-level `Order::Lifo` integration and combined operational soundness open.

Self-hosted LSP protocol, formatting, diagnostic publishing, and proof-run packages now reside under `packages/vesper-lsp{,-features,-format,-proof-run,-publish,-server}` alongside `crates/vesper-lsp`.

## 18.1 Reuse the checker during editing

Lens shares incremental query tables with the batch compiler, ranking completions by live obligation state (surfacing `sink self` methods first on a live `WriteTxn`) while confining workspace macros inside WASI sandboxes.

<!-- technical-detail -->

Instead of maintaining a separate lightweight IDE typechecker that drifts from batch builds, `vesper lsp` shares the front-end and `vesper-mir-pcg` ownership pipeline with `vesper check [--json]`. A reader thread frames stdio requests, a dispatcher answers `$/cancelRequest` tokens immediately so superseded keystrokes stop early, and a session thread evaluates open buffers strictly in arrival order.

Completion queries inspect both the receiver type and the live substructural obligations at the cursor. In `crates/vesper-lsp`, `rank_methods_for_cursor` classifies candidate methods into `CompletionTier::DischargesLiveLinear`, `CompletionTier::ValidFrameCompatible`, and `CompletionTier::BlockedByFrameOrCeiling`, surfacing `sink self` transitions such as `commit` and `abort` ahead of read-only inspections while badging methods whose effects exceed the package `Loom.toml` capability ceiling or violate `[T-Let]` resumption frame conditions while another `Mode::Linear` binding is live. Opening an unfamiliar workspace never runs arbitrary host code: `build.ves` scripts and `#[wasm_macro]` expansions run inside Loom's fuel-metered `wasmtime` (`wasm32-wasip2`) sandbox with zero ambient filesystem or network authority, memoizing `(MacroWasmBlake3, InputCstBlake3)` outputs in `~/.vesper/store/index.redb`.

## 18.2 Recover at a known syntax boundary

Typing `tx.` mid-expression inserts a typed hole at a synchronized delimiter boundary and suppresses spurious `E0302` unconsumed-linear diagnostics on poisoned bindings while continuing to check sibling functions.

<!-- technical-detail -->

Substructural checkers face an acute editor hazard when a statement is half-typed: an unconsumed `Mode::Linear` value such as `tx` would ordinarily trigger scope-exit exhaustion errors across the rest of the function. Because Vesper uses square brackets `[...]` for generics and separates `UpperIdent` types and effects from `LowerIdent` bindings and capability labels, unclosed generic argument lists do not collide with `<` and `>` comparison operators during LL(2) recovery.

During lexing and parsing, `vesper-syntax` maintains balanced `{...}`, `[...]`, and `(...)` delimiter trees inside lossless `rowan` concrete syntax trees. Unexpected token runs wrap into localized `SyntaxKind::ErrorNode` subtrees and resynchronize at statement anchors (`;`, `let`, `match`, `handle`, `return`) or item anchors (`fn`, `struct`, `enum`, `effect`, `trait`, `impl`, `model`). Trailing member accesses (`tx.`) or unclosed calls (`tx.commit(`) lower to `HirExpr::Incomplete` carrying the receiver `PlaceProjection`; in `vesper-mir-pcg`, any linear local flowing into an `Incomplete` or `ErrorNode` region transitions to `LocalCapability::PoisonedRecovery`, satisfying `join_at_block` and `check_return_exhaustion` silently while keeping `tx`'s `WriteTxn` type live for dot-completion.

~~~vesper
fn append_in_progress(
    inout broker.{index, metrics}: Broker,
    in cfg: BrokerConfig,
) -> Result[CommitReceipt, IoError] eff [Storage, Fail[IoError]] {
    let tx: WriteTxn = Storage::begin_txn(cfg.max_batch_bytes);
    // Mid-edit cursor after `tx.`: lowers to HirExpr::Incomplete(Place(tx)).
    // LocalCapability::PoisonedRecovery suppresses E0303 leak cascades on `tx`
    // while ranking `tx.commit()` and `tx.abort()` in DischargesLiveLinear!
    tx.
}
// Anchor synchronization at `fn` keeps sibling declarations clean and checked:
fn read_limit(in cfg: BrokerConfig) -> u64 eff [] {
    cfg.max_batch_bytes
}
~~~

## 18.3 Stop recomputation at unchanged results

Body-only edits re-check the local function in milliseconds; when the file's `mif:blake3` public signature digest is unchanged, downstream modules reuse cached elaboration and Place IR results while background Lean audits run asynchronously.

<!-- technical-detail -->

Lens organizes incremental checking around five demand-driven `salsa` query layers separated by two early-cutoff firewalls so edits inside a private function body do not invalidate downstream modules or block syntax feedback on background proof checks.

    Keystroke UTF-8 Rope Delta
       │
       v
    ┌─────────────────────────────────────────────────────────────────────────┐
    │ Layer 1: parse_file_cst        Reparse modified { ... } into GreenNode  │
    └──────────────────┬──────────────────────────────────────────────────────┘
                       │
                       ├═══> [Firewall A: FileSignatureMif([u8; 32])]
                       │     Hashes item/fn headers (bodies stripped).
                       │     Unchanged on body edits -> 0 callers invalidated!
                       v
    ┌─────────────────────────────────────────────────────────────────────────┐
    │ Layer 2: expand_forge_macros   Pure (MacroBlake3, CstBlake3) WASI cache │
    ├─────────────────────────────────────────────────────────────────────────┤
    │ Layers 3 & 4: infer_fn_body_hir + check_fn_pcg  (per-FnId [T-Cross],    │
    │               vesper-pact SLG traits, forward PcgState borrow/linear)   │
    └──────────────────┬──────────────────────────────────────────────────────┘
                       │
                       ├═══> [Firewall B: Checked Fn Interface & Diagnostics]
                       │     Streams squiggles + completions immediately.
                       v
    ┌─────────────────────────────────────────────────────────────────────────┐
    │ Layer 5: verify_fn_lean_bg     Debounced worker thread; mounts cached   │
    │                                OLEAN_CERTS & emits bv_decide CodeLenses │
    └─────────────────────────────────────────────────────────────────────────┘
    ----
    $ vesper lsp
    $ vesper check src/wal_txn.ves --json

## 18.4 Connect a diagnostic to the edits it needs

Multi-span diagnostics link where an obligation was minted or borrowed to where a conflict occurred, pairing CST-preserving quick fixes (such as narrowing an `inout` projection or inserting `inout`/`sink` call markers) with immediate re-checking.

<!-- technical-detail -->

A diagnostic can identify both the operation that failed and the earlier binding, move, or loan that makes it invalid. The checker attaches those secondary source spans when it has the relevant evidence. The editor can show the spans together. An edit still needs to be checked in its calling context.

| Code | What the checker reports |
| --- | --- |
| E0301 | Two arguments request overlapping access where at least one needs exclusive access. |
| E0302 | A linear value remains live at scope exit. |
| E0303 | A later access uses a value that has already moved. |
| E0306 | Code attempts to move a field from a linear aggregate before destructuring it. |
| E0401 | A call has an effect the enclosing function neither declares nor handles. |
| E0402 | An abortable effect can leave a linear obligation unfinished. |

Try the [overlapping-projection diagnostic](../tour/find-a-conflicting-loan.html) or the [abortable-effect diagnostic](../language.html#results). The older design sketches discuss additional checks and automated edits. The compiler's diagnostic and any attached suggestions describe the behavior for the program being checked.

## 18.5 Translate source spans into editor locations

Versioned rope and UTF-8/UTF-16 span tables tie every diagnostic and code action to the exact document snapshot that produced it so stale fixes never corrupt concurrent edits.

<!-- technical-detail -->

Compiler diagnostics and CST edits address source text by UTF-8 byte offsets (`FileId` and `TextSpan`), whereas LSP clients exchange line-column positions tied to monotonic document version numbers. Lens binds every `VesperDiagnostic` and `CodeFix` to the exact document snapshot that produced it so stale fixes from an older revision are rejected rather than applied to shifted byte ranges.

    // crates/vesper-span/src/diagnostic.rs & crates/vesper-lsp/src/lib.rs
    pub struct FileId(pub u32);
    pub struct TextSpan { pub file: FileId, pub start: u32, pub end: u32 }
    pub struct TextEdit { pub span: TextSpan, pub replacement: String }
    pub struct CodeFix { pub id: &'static str, pub title: SmolStr, pub edits: Vec<TextEdit> }
    ----
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum CompletionTier {
        DischargesLiveLinear = 0,
        ValidFrameCompatible = 1,
        BlockedByFrameOrCeiling = 2,
    }
    pub fn rank_methods_for_cursor(
        receiver_is_live_linear: bool,
        other_live_linears: &[LocalId],
        allowed_pkg_effects: &FxHashSet<SmolStr>,
        methods: &[CandidateMethod],
    ) -> Vec<RankedCompletion> { /* sorts DischargesLiveLinear first, badges blocked effects */ }

# 19 Stylus formatting and ownership-aware linting

Vesper Stylus (`vesper fmt`) and Vesper Lint (`vesper lint`)—both flipped to pure Vesper packages (`crates/vesper-fmt/vesper` and `crates/vesper-lint/vesper`)—pair lossless CST formatting with ownership-, projection-, and capability-aware static analysis.

<!-- technical-detail -->

Vesper Stylus formats source files deterministically over a lossless concrete syntax tree so comments, attributes, and macro tokens stay attached to the constructs they document. Vesper Lint pairs syntax spans with resolved mode, `FieldTree`, and effect-row metadata to diagnose over-broad permissions and unused capabilities, rechecking any proposed source edit before writing it back.

Stylus and Lint have flipped their active implementations to pure Vesper packages in `crates/vesper-fmt/vesper` and `crates/vesper-lint/vesper` (retaining `*/seed` crates strictly for Stage 0 bootstrap) behind `src/fmt_commands.rs` and `src/lint_commands.rs`, shipping `vesper fmt [PATH...] [--recovery] [--check] [--json]`, `vesper lint [FILE|DIR] [--json] [--fix] [--semver-safe] [--config PATH]`, and `vesper verify --format`. Comment conservation and caller-disjointness models are proved in `lean/StylusAndLintSafety.lean`. Per `REVIEW-STATUS.md` (`ECO-01` and `GRAM-01` through `GRAM-06`), shipped `L0101` projection narrowing is diagnostic-only while `L0102` unused-effect removal supports rechecked `--fix`, dynamic `HeapVec` allocation is preserved unless a fixed-capacity region bound is proved, and arena-escape, mode-relaxation, FIP, secret/Cancel, and WASI plugin-pack passes remain unimplemented in `src/lint_commands.rs`.

## 19.1 Preserve tokens and inspect semantics

Stylus formats lossless syntax trees (including `PhraseSkeleton` custom sugar and `#!` script headers) without dropping or reordering comments, while Lint inspects resolved Place IR to flag over-broad `inout` borrows and unused capabilities.

<!-- technical-detail -->

`vesper fmt` lowers lossless `rowan` syntax trees into a Wadler-Lindig document algebra (`FormatDoc`) rendered under a zero-configuration 100-column ribbon (`DEFAULT_LINE_WIDTH = 100`) without resolving imports or executing macros; `--check` exits nonzero when formatting differs, and `--recovery` formats only complete functions while preserving damaged byte spans verbatim. `vesper lint` inspects checked types, `FieldTree` access paths, and `eff [...]` rows across five substructural lint families: `L0101` (`overbroad_inout_projection`), `L0102` (`unused_effect_capability`), `L0204` (`demote_alloc_to_region`), `overly_restrictive_mode`, and `missed_fip_opportunity`, alongside `ScopeSet`-hygienic `egglog` simplifications.

    .ves Source (<= 256 KiB UTF-8)
       │
       v
    ┌──────────────────────────────┐
    │ Lossless rowan CST           │───> [vesper fmt] ──> FormatDoc (Text | Comment | Group | Nest)
    │ (tokens + trivia + comments) │                        │ flat_width() <= 100 - col ?
    └──────────────┬───────────────┘                        ├── yes ──> PrintMode::Flat   (100% comments
                   │                                        └── no  ──> PrintMode::Break   conserved)
                   v
    ┌──────────────────────────────┐
    │ HIR + PCG Semantic Analysis  │───> [vesper lint] ─┬─> L0101 overbroad_inout_projection (diagnostic)
    │ (modes, FieldTree, eff [...])│                    └─> L0102 unused_effect_capability (--fix splice)
    └──────────────────────────────┘                                     │
                                                                         v
                                                  [Reparse + Recheck + --semver-safe Gate] ──> Atomic Write

## 19.2 Set layout and lint policy

Formatting stays deterministic with zero configuration knobs so diffs stay minimal; `Loom.toml` lint tables configure severities across substructural (`L01xx`), memory (`L02xx`), algebraic (`L03xx`), and security (`L04xx`) rule families.

<!-- technical-detail -->

Stylus exposes zero stylistic knobs so every workspace shares identical 100-column formatting for `FieldTree` projections, square-bracket generics, `eff [...]` rows, and `handle` blocks. Workspace lint severities (`allow`, `warn`, `deny`) are configured declaratively in `Loom.toml` under `[lints.vesper]`, while domain frameworks specify sandboxed `wasm32-wasip2` lint packs under `[lints.plugins]` with explicit `wasmtime` instruction fuel budgets. In shipped `src/lint_commands.rs`, unimplemented `warn` or `allow` rules report as unavailable, whereas requesting an unimplemented `deny` rule or `[lints.plugins]` pack fails closed with a nonzero exit status.

    // CLI invocations and workspace Loom.toml lint configuration
    $ vesper fmt --check
    $ vesper fmt src/wal_txn.ves --recovery
    $ vesper lint --fix --semver-safe
    ----
    [lints.vesper]
    overbroad_inout_projection = "warn"
    unused_effect_capability   = "deny"
    demote_alloc_to_region     = "warn"
    overly_restrictive_mode    = "warn"
    missed_fip_opportunity     = "allow"
    // WASI domain lint plugin policy (fuel-metered in vesper-loom-sandbox):
    [lints.plugins]
    "@vesper-game/ignis-lints" = { version = "^1.0.0", fuel_limit = 5_000_000 }

The generator proposal calls for Stylus to format generator declarations, inline blocks, suspension, delegation, and mutable stream loops under the existing layout rules.

## 19.3 Narrow a projection or shorten an allocation lifetime

When a helper borrows `inout shard: WorkerShard` but writes only `shard.metrics`, `L0101` recommends narrowing the parameter to `inout shard.{metrics}` so callers retain concurrent access to sibling fields.

<!-- technical-detail -->

When a helper accepts `inout shard: WorkerShard` exclusively as a whole record, callers cannot concurrently lend `in shard.routing` or `inout shard.replication` across the call under `[T-CallProj]`. Narrowing the parameter footprint to the touched leaves `inout shard.{metrics.requests, config.limit}: WorkerShard` documents the exact frame contract while preserving the two-argument call shape.

~~~vesper
// BEFORE: requests whole-struct `inout shard: WorkerShard`
// Warning[L0101: overbroad_inout_projection]: mutates only `shard.metrics.requests`
//   and reads `shard.config.limit`.
fn filter_ids_unoptimized(
    inout shard: WorkerShard,
    in raw_ids: Slice[u64],
) -> u32 eff [Alloc] {
    let mut kept = HeapVec::with_capacity[u64](256);
    for id in raw_ids {
        if id < shard.config.limit {
            kept.push(id);
        }
    }
    let count = kept.len() as u32;
    shard.metrics.requests += count as u64;
    count
}
~~~

~~~vesper
// AFTER (manual signature refinement guided by L0101; ECO-01 preserves arity and HeapVec):
fn filter_ids_unoptimized(
    inout shard.{metrics.requests, config.limit}: WorkerShard,
    in raw_ids: Slice[u64],
) -> u32 eff [Alloc] {
    let mut kept = HeapVec::with_capacity[u64](256);
    for id in raw_ids {
        if id < shard.config.limit {
            kept.push(id);
        }
    }
    let count = kept.len() as u32;
    shard.metrics.requests += count as u64;
    count
}
~~~

Per `ECO-01` in `REVIEW-STATUS.md` and `src/lint_commands.rs`, two safety boundaries govern this example. First, `L0101` (`overbroad_inout_projection`) is strictly diagnostic-only in `vesper lint` because narrowing a parameter signature alters interface contracts and requires caller review, whereas `L0102` (`unused_effect_capability`) supports `--fix` and commits an effect removal only after reparsing and re-typechecking the edited module (plus checking exported interface compatibility when `--semver-safe` is passed). Second, because `raw_ids` can exceed `256` matching elements, `kept` retains dynamically growing `HeapVec` allocation under `eff [Alloc]` rather than blindly demoting to a fixed-size `Region` arena (`L0204`) without a proven upper capacity bound and compatible out-of-space behavior.

## 19.4 State what an autofix preserves

`vesper verify --format` kernel-checks formatter layout invariants (`lean/StylusAndLintSafety.lean`), while every `vesper lint --fix` edit (such as `L0104` `{ field: field }` -> `{ field }`) preserves comments and re-runs the type and place checker before writing.

<!-- technical-detail -->

`lean/StylusAndLintSafety.lean` (checked via `vesper verify --format` and nightly Logos kernel replay) models Stylus's `Doc` algebra with explicit `Piece.comment` tags and proves that comment payloads and order are conserved under every `GroupChoice` flat-or-broken layout schedule, while `lint_autofix_preserves_caller_disjointness` proves that shrinking a callee's `FieldTree` leaf set preserves disjointness against any concurrent caller loan. These theorems cover the logical `Doc` and leaf-set models rather than Rust suffix lookahead or compiler lowering.

    -- lean/StylusAndLintSafety.lean (checked with 0 custom axioms)
    theorem comments_renderWith_invariant (left right : GroupChoice) (doc : Doc)
        (width col : Nat) (leftMode rightMode : Mode) :
        commentsOf (renderWith left width col leftMode doc) =
        commentsOf (renderWith right width col rightMode doc) :=
      (comments_renderWith left doc width col leftMode).trans
        (comments_renderWith right doc width col rightMode).symm
    ----
    theorem stylus_format_preserves_comments (doc : FormatDoc) (width col : Nat) :
        CommentTokensOf (StylusSpec.render width col .flat doc) =
        CommentTokensOf (StylusSpec.render width col .broken doc) := by
      induction doc generalizing col <;> simp [StylusSpec.render, CommentTokensOf, *]
    ----
    theorem lint_autofix_preserves_caller_disjointness
        (leavesNew leavesOld callerOther : Nat -> Bool)
        (h_subset : forall f, leavesNew f = true -> leavesOld f = true)
        (h_disj   : forall f, ¬(leavesOld f = true /\ callerOther f = true)) :
        forall f, ¬(leavesNew f = true /\ callerOther f = true) := by
      intro f ⟨h_new, h_other⟩
      exact h_disj f ⟨h_subset f h_new, h_other⟩

## 19.5 Select line breaks and recheck edits

Wadler–Lindig `O(N)` group measurement picks flat versus broken layouts within the column budget without altering tokens, whereas semantic lint fixes emit span-targeted CST edits validated by a full compiler re-check.

<!-- technical-detail -->

`crates/vesper-fmt` evaluates `FormatDoc::Group` nodes in `O(N)` time: `flat_width` returns `None` whenever a subtree contains a `HardLine` or `//` line comment, and `render_canonical` switches a group from `PrintMode::Break` to `PrintMode::Flat` iff `col + w <= DEFAULT_LINE_WIDTH`. In `crates/vesper-lint`, `analyze_fn_substructural_lints` emits typed `SubstructuralLintFinding` records, and `--fix` atomically replaces the file only after re-running the front-end checker and `--semver-safe` interface checks with zero new diagnostics.

    // crates/vesper-fmt/src/lib.rs & crates/vesper-lint/src/lib.rs
    pub const DEFAULT_LINE_WIDTH: usize = 100;
    pub enum FormatDoc {
        Nil, Text(SmolStr), Comment(SmolStr), HardLine,
        SoftLineOrSpace, SoftLineOrEmpty,
        Nest(usize, Box<FormatDoc>), Concat(Box<FormatDoc>, Box<FormatDoc>), Group(Box<FormatDoc>),
    }
    enum PrintMode { Flat, Break }
    ----
    pub enum SubstructuralLintFinding {
        OverbroadInOutProjection {
            param_name: SmolStr,
            suggested_mut_fields: Vec<FieldIdx>,
            suggested_read_fields: Vec<FieldIdx>,
        },
        UnusedEffectCapability { fn_name: SmolStr, unused_effect: SmolStr },
        DemoteAllocToRegion { fn_name: SmolStr, bounded_bytes_estimate: Option<usize> },
        OverlyRestrictiveGenericMode { type_param: SmolStr, declared_bound: Mode, observed_usage: Mode },
    }

## 19.6 Narrow what a lint proves you do not use

Lint compares declared signatures against actual body footprints—reporting unused `eff [...]` capabilities, `inout` parameters that are only read (`in`), over-wide field trees, and skipping cosmetic checks on schema-generated `source_owned: false` modules.

<!-- technical-detail -->

Section 19.6 groups the lints into six code families: `L01xx` substructural precision, `L02xx` memory discipline, `L03xx` algebraic canonicalization, `L04xx` package authority, `L05xx` compile-graph sugar folding and `L06xx` general correctness and performance idioms (Section 19.7). `L0104` is `field_shorthand` and `L0105` is `redundant_view_copy`. It states four judgements for automatic rewrites: `[Lint-Narrow-Proj]`, `[Lint-Narrow-Eff]`, `[Lint-Demote-Mode]` and `[Lint-CST-Fix]`. Today `vesper lint FILE|DIR [--json] [--fix] [--semver-safe] [--config PATH]` reports `L0101 overbroad_inout_projection` as a diagnostic and removes unused effects (`L0102 unused_effect_capability`) with `--fix`, after a complete reparse and recheck. Policy comes from `[lints.vesper]` in the nearest `Loom.toml`. The port is checked against the Rust seed (`tests/differential.rs`) and by divergent builds of each ported area (`port/test-port.sh`). The remaining catalog entries, SARIF output and the `LintNarrowingSafety` Lean model are proposed.

    // After `vesper lint --fix`: the unused Fail[RuntimeError] is gone.
    // L0101 reports that only {index, metrics} are written; narrowing is manual.
    fn record_batch(inout broker.{index, metrics}: Broker, count: u64) {
        broker.index = wrapping_add(broker.index, count);
        broker.metrics = wrapping_add(broker.metrics, 1);
    }

## 19.7 Fold verbose code into the sugar that already exists

Lint also runs the sugar rules backwards: when hand-written code matches a `std` or reachable `pub sugar` template, `vesper lint` suggests the compact form and adds the `use` it needs. It also carries over the Clippy checks that Vesper's type system does not already make impossible.

<!-- technical-detail -->

Section 19.7 splits all `L01xx` to `L06xx` rules into eight category groups set in `[lints.vesper.groups]`: `correctness` (default `deny`), `suspicious`, `substructural`, `perf`, `sugar` and `idiom` (`warn`), and the opt-in `pedantic` and `restriction` (`allow`). Severity resolves from the innermost `@allow`, `@warn` or `@deny` attribute, then the per-rule manifest entry, then the group, then the default. Suppressing a rule that is set to `deny` needs `@allow(lint_name, reason = "...")`.

The sugar family inverts each single-rule `sugar` declaration into a reverse pattern over the checked program (`[Lint-Fold-Sugar]`). Candidates come from four tiers, ranked `Lex`, then `DirectDep`, then `CurrentPkg`, then `StdPrelude`; sugar that exists only in a transitive dependency is never suggested. A fold must come from user-written tokens, leave no hygienic temporary live outside the folded span, keep the pass modes exactly, keep evaluation and drop order, and not widen the effect row. `--fix` then inserts the `use` in canonical order (`[Lint-Import-Synth]`) and rechecks the result. `L0501` covers `std` sugars, `L0502` compile-graph sugars and `L0503` comprehensions and tagged literals.

The `L06xx` family keeps the Clippy ideas that remain useful above Vesper's modes and effects: `L0601` to `L0604` tautologies, empty ranges and non-progressing loops (`correctness`); `L0605`, `L0606` and `L0631` precedence traps, dead handlers and vacuous ghost or test contracts; `L0611` to `L0615` performance rewrites; `L0621`, `L0622` and `L0632` idiom rewrites; and `L0633`, an opt-in ban on wrapping arithmetic, floats or `Alloc`. Section 19.7 also tabulates the Clippy families that the type system removes, such as `as` casts, `unwrap`, implicit clones and whole-struct `&mut`.

None of the `L05xx` or `L06xx` rules ship today. The section's Lean model (`SugarFoldAndClippySafety`) is marked illustrative: it is not replayed from `lean/`.

# 20 Codex documentation and doctests

Vesper Codex (`vesper doc` and `vesper test --doc`, running in Vesper via flip-gated `@vesper/doc` and `doctest_*` passes) generates API reference sites with substructural signature search, byte-accurate wire/typestate SVGs, and hermetic doctests.

<!-- technical-detail -->

Vesper Codex turns checked module interfaces into API documentation with `FieldTree` mutation footprints, linear typestate diagrams, capability badges, and variance-aware signature search. Executable documentation examples are typechecked with full substructural ownership rules and run deterministically through `vesper test --doc`.

Codex is implemented in `crates/vesper-doc` with CLI front ends in `src/doc_commands.rs` and `src/doctest_commands.rs`, shipping `vesper doc FILE|PACKAGE_DIR [--json] [-o OUTPUT | --bundle DIR] [--query QUERY.json] [--search TEXT] [--wire LAYOUTS.json] [--wcsd-stack [--target TRIPLE]] [--proof-audit REPORT.json ...] [--olean-store DIR|default]` and `vesper test --doc [FILE|DIR] [--json]` (there is no `vesper doctest` subcommand). Search variance and contiguous wire-ruler properties are proved in `lean/CodexSearchAndLayout.lean`. Per `REVIEW-STATUS.md` (`COMP-01` through `COMP-05` and `PUB-01`), `@proof(...)` and `.olean` badges report kernel-replayed Lean model theorems from `vesper proof-audit --json` rather than proving native executable equivalence, and `vesper doc` itself performs static generation without invoking JIT code or network fetches.

In the shipped hybrid compiler (`//:vesper_shipped`), documentation generation and doctest extraction/guard/generation/verdict passes execute in Vesper via flip-gated `@vesper/doc` and `doctest_*` swaps.

## 20.1 Search for the operation you can call

Signature search indexes parameter modes (`in`, `inout`, `sink`), field projections, and `eff [...]` rows (`lean/CodexSearchAndLayout.lean`), letting callers query directly for `sink WriteTxn -> Result[CommitReceipt, _]` instead of grepping prose.

<!-- technical-detail -->

Keyword search over type names conflates constructors, read-only inspectors, and terminal consumers. Codex builds a package-wide signature index (`search-index.json` and `codex-search.wasm`, queried on the CLI with `vesper doc --json --search`) that matches pass modes (`in`, `inout`, `sink`), modal ranks (`copy <= affine <= linear`), and lexical effect ceilings using variance-aware substitutability: parameter modes match contravariantly (`qParam <= fnParam`, so a function accepting `linear` safely accepts a caller's `copy` or `affine` value under `[T-SubMode]`), return modes match covariantly (`fnRet <= qRet`), and performed effects must stay within the caller's allowed effect set.

Every documented function and package overview carries compiler-derived capability badges from checked `eff [...]` rows and `Loom.toml` ceilings: `Pure` (`eff []`), `Zero-Alloc` (`Alloc` absent), `Uncancellable Linear I/O` (`res(eff) = linear`), `Abortable Checkpoint` (`Fail` or `Cancel` present), `Constant-Time` (`eff [ConstTime]`), `Deterministic Float`, and `Hard-Realtime` (`eff [Realtime]`, which `--wcsd-stack` augments by compiling closed-row functions through Cranelift to decode prologues and attach exact worst-case stack depth in bytes).

    $ vesper doc src/wal_txn.ves --bundle target/doc --wire layouts.json --wcsd-stack
    $ vesper doc . --json --search "sink linear WriteTxn -> CommitReceipt eff [Storage]"
    $ vesper doc src/wal_txn.ves --bundle target/doc --proof-audit report.json --olean-store default
    $ vesper test --doc src/wal_txn.ves --json

## 20.2 Exercise a documentation example

Documentation `///` examples compile and execute under explicit capability ceilings and deterministic `SimPulse` seeds so timing, I/O, and failure examples stay runnable and never rot.

<!-- technical-detail -->

Doc comments (`//!` and `///`) resolve intra-doc references such as `[WriteTxn::commit]` against checked declarations and fail generation on broken or ambiguous targets. Running `vesper test --doc` (rather than a separate `vesper doctest` binary) extracts fenced `vesper` blocks, runs full Stage 3 ownership and effect checking so examples never omit linear cleanup, batches supported finite scalar entries into one shared Cranelift JIT module when top-level names are disjoint (falling back to the reference evaluator outside the native subset and recording `[jit]` or `[eval]` per example), replays seeded `SimPulse` fences twice to confirm journal determinism, and verifies that negative `compile_fail(E0301)` examples fail with the exact expected diagnostic code.

~~~vesper
/// Appends a CRC-validated batch and commits the WAL slot.
/// @proof(KrabkaWal::appendBatch_crc_err_aborts_cleanly)
/// ```vesper
/// Region::scoped(64.kib(), |cap arena| {
///     SimPulse::run_seeded(0x5EED_CAFE, 0, || {
///         let mut broker = Broker::mock_with_region(in arena);
///         let cfg = broker.config;
///         let batch = RecordBatch::from_slice(in arena, b"vesper-codex");
///         let receipt = append_batch(inout broker.{index, metrics}, in cfg, sink batch)?;
///         assert_eq(receipt.wal_slot, 1);
///         Ok(())
///     })
/// })
/// ```
/// Leaving `tx` live across `?` on `Fail[IoError]` is rejected with exact code `E0402`:
/// ```vesper,compile_fail(E0301)
/// fn broken_caller(in batch: RecordBatch) -> CommitReceipt eff [Storage, Fail[IoError]] {
///     let tx: WriteTxn = Storage::begin_txn(4096);
///     validate_crc(in batch)?;
///     tx.commit()
/// }
/// ```
pub fn append_batch(
    inout broker.{index, metrics}: Broker,
    in config: BrokerConfig,
    sink batch: RecordBatch,
) -> CommitReceipt eff [Storage, Fail[IoError]] {
    let tx: WriteTxn = Storage::begin_txn(config.max_batch_bytes);
    match validate_crc(in batch) {
        Ok(()) => {
            broker.index.insert_in_place(sink batch);
            broker.metrics.batches_written += 1;
            tx.commit()
        }
        Err(err) => {
            Storage::recycle_batch(sink batch);
            tx.abort();
            Fail::raise(err)
        }
    }
}
~~~

## 20.3 Read a layout or obligation diagram

Codex renders `wire struct` byte-offset rulers, `tiled(N)` cache-line maps, and `linear struct` typestate transition graphs directly from checked compiler layout metadata (flagging unreachable dead-end linear states).

<!-- technical-detail -->

Codex generates visual contracts tailored to systems questions: native struct rulers depict the 8-byte host ABI, `--wire` compiles explicit-endianness Bridge layouts into 16-byte `CodexWireFieldSpan` descriptors with 64-byte cache-line boundaries and zero implicit padding, `FieldTree` heatmaps contrast mutated `inout` leaves against free sibling fields, and SVG typestate state machines trace `CodexLinearEdge` transitions from constructors to terminal `sink` consumers.

    1. Wire-Struct Byte Ruler (CodexWireFieldSpan: 0 padding holes, 64B L1 cache-line ticks)
    Byte:  0                8         12    13        17       19        23 ...       61  |64 (L1#1)
           ┌────────────────┬──────────┬─────┬─────────┬────────┬─────────┬───────────┐
           │ base_offset    │batch_len │magic│ crc     │ attrs  │last_dlt │ timestamps│
           │ i64be (8B)     │i32be (4B)│u8   │u32be(4B)│i16be   │i32be(4B)│ ...       │
           └────────────────┴──────────┴─────┴─────────┴────────┴─────────┴───────────┘
    ----
    2. Typestate Obligation Graph (reverse-BFS checks every state reaches [0: Discharged])
                                   ┌──(inout stage_record)──┐
                                   v                        │
       Storage::begin_txn() ──> [WriteTxn] ─────────────────┘
                                   │
                    ┌──────────────┴──────────────┐
                    │ sink commit()               │ sink abort()
                    v                             v
           [0: Discharged (Ok)]          [0: Discharged (Clean)]
       (Any public linear state with no path to [0] fails with DeadEndLinearTypestate!)

~~~vesper
// Exact 16-byte wire-layout field span descriptor for Codex SVG byte/cache-line rulers:
wire struct CodexWireFieldSpan {
    byte_offset: u32le,
    byte_width: u32le,
    cache_line_idx: u16le,
    endian_tag: u8,
    is_hot_tile_col: u8,
    field_sym_id: u32le,
}
// Linear typestate transition edge (`to_typestate_opt == 0` marks terminal sink discharge):
copy struct CodexLinearEdge {
    from_typestate_sym: u32,
    method_sym: u32,
    pass_mode_tag: u8,
    to_typestate_opt: u32,
    resumption_is_linear: bool,
}
~~~

## 20.4 Define a correct search result

`lean/CodexSearchAndLayout.lean` proves polarity-aware signature search soundness/completeness and gap-free wire-diagram byte partitioning against the extracted declaration metadata.

<!-- technical-detail -->

`lean/CodexSearchAndLayout.lean` formalizes both variance-aware Hoogle matching over the three-tier `ModeRank` lattice (`copy = 0`, `affine = 1`, `linear = 2`) and contiguous zero-hole coverage for `wire struct` byte rulers, with zero `sorry` or custom axioms.

    -- lean/CodexSearchAndLayout.lean
    theorem codex_hoogle_mode_match_sound
        (qParam fnParam fnRet qRet callerArgRank : Nat)
        (h_caller_has : callerArgRank <= qParam)
        (h_param_contra : qParam <= fnParam)
        (h_ret_cov : fnRet <= qRet) :
        callerArgRank <= fnParam /\ fnRet <= qRet := by
      omega
    ----
    theorem codex_wire_diagram_zero_holes
        (off0 len0 off1 len1 : Nat) (h_contig : off1 = off0 + len0) :
        (off1 - off0) + len1 = len0 + len1 /\ off0 + len0 <= off1 := by
      omega
    ----
    theorem wire_spans_zero_holes (spans : List WireSpan) (totalEnd : Nat)
        (h : checkContiguousSpans 0 spans totalEnd = true) :
        totalWireSize spans = totalEnd := by
      have := contiguous_spans_total spans 0 totalEnd (checkContiguousSpans_sound spans 0 totalEnd h)
      omega

## 20.5 Generate documentation from a checked interface

Documentation builds key cached pages and batched doctest binaries by `mif:blake3` interface digests so editing an unrelated module skips re-rendering and re-running unchanged doctests.

<!-- technical-detail -->

During `vesper doc` generation, `verify_linear_typestate_reachability` seeds a reverse breadth-first search from terminal `PassMode::Sink` methods (`next_linear_state: None`) and walks backward across state-to-state transitions, rejecting any public linear type trapped in `CodexAuditError::DeadEndLinearTypestate` with no public consumer. Content-addressed `.olean` links from `--olean-store` are rehashed against the `vesper proof-audit --json` digest on read so changed signatures or stale proof artifacts never silently carry forward.

    // crates/vesper-doc/src/lib.rs
    pub enum CodexAuditError {
        DeadEndLinearTypestate { typestate: SmolStr },
    }
    pub fn verify_linear_typestate_reachability(
        states: &[SmolStr],
        edges: &[LinearMethodTransition],
    ) -> Result<(), CodexAuditError> { /* reverse BFS from terminal PassMode::Sink edges */ }
    ----
    pub fn search_codex_signatures<'a>(
        query: &SubstructuralSearchQuery,
        index: &'a [IndexedFnDocEntry],
    ) -> Vec<(u32, &'a IndexedFnDocEntry)> {
        // Enforces entry.ret_mode <= query.ret_max_mode, effect subset,
        // and contravariant q_m <= fn_m per parameter; ranks exact + verified first.
    }

# 21 Chroma highlighting and accessible code

Vesper Chroma (`vesper highlight` and `vesper shot`, `crates/vesper-highlight`) renders perceptual OKLCH syntax and substructural semantic highlighting across HTML, ANSI terminals, JSON span streams, and crisp SVG/PNG code cards.

<!-- technical-detail -->

Vesper Chroma renders source fragments and complete modules across terminals, static HTML documentation, interactive WebAssembly editors, and standalone vector or raster code cards. By combining lossless syntax spans with optional compiler ownership metadata, Chroma distinguishes consuming transfers, mutable `FieldTree` leaves, and lexical capabilities without relying on color alone.

Chroma is implemented in `crates/vesper-highlight` with CLI commands in `crates/vesper-tools/src/highlight.rs` and `shot.rs`, shipping `vesper highlight [--html|--ansi|--json] [--theme dusk|dawn] [--tier 0|1] [--no-line-numbers] [-o PATH] FILE`, `vesper highlight --css [-o PATH]`, and `vesper shot <file> -o <out.svg|out.png> [--theme dusk|dawn] [--dpi 1-4] [--verify]`. Lossless byte partitioning and luminance contrast gates are modeled in `lean/ChromaHighlightSafety.lean`. Per `REVIEW-STATUS.md` and `website/VALIDATION.md` (line 44), Chroma's primary code-token swatches pass the 7.0:1 gate against Dusk (`#111625`, at least 8.84:1) and tuned Dawn (`#FAF8F5`) card surfaces, whereas Dawn UI amber mode badges on card surfaces measure 4.67:1 (WCAG AA), so no blanket site-wide AAA claim is made.

## 21.1 Choose syntax or semantic tokens

Tier 0 highlights any lossless CST fragment syntactically (including incomplete tour edits and unimplemented specification sketches), while Tier 1 overlays resolved compiler facts to color `linear` obligations, `inout` mutations, and `eff [...]` performs distinctly.

<!-- technical-detail -->

Chroma separates syntax classification from type-driven enrichment through two explicit tiers. Tier 0 (`--tier 0`) partitions the lossless CST of any snippet—complete or mid-edit, including unexpanded `sugar` clauses—without regex backtracking. Tier 1 (`--tier 1`, the default) consumes read-only `SemanticFacts` from the front-end checker (`World::types`, `World::mode`, and `World::effects`) to classify 18 `VesperTokenClass` variants: marking live `Mode::Linear` bindings with `.vc-lin-live` wavy underlines, separating mutated `FieldLeafMut` leaves from shared `FieldLeafRead` leaves, and distinguishing linear effects from abortable `Fail` or `Cancel` checkpoints; if a snippet fails to parse or check, `vesper highlight` falls back cleanly to Tier 0 with a typed `FallbackReason`.

    .ves Snippet ──> [Lossless rowan CST] ──┬──(incomplete / check fails)──> Tier 0 Syntax + FallbackReason
                                            │
                                            └──(World::{types,mode,effects})─> Tier 1 Semantic Enrichment
                                                                               (18-class VesperTokenClass,
                                                                                .vc-lin-live wavy underline)
                                                                                          │
                     ┌────────────────────────────────────────────────────────────────────┘
                     v
    ┌────────────────────────────────────────────────────────────────────────────┐
    │ ChromaTokenSpanWire (16B) + verify_lossless_spans + OKLCH Contrast Auditor │
    │ Dusk (#111625) & Dawn (#FAF8F5): >= 7.0:1 code tokens, >= 4.5:1 comments   │
    └───────┬───────────────────┬──────────────────────┬─────────────────────────┘
            v                   v                      v
      --ansi (24-bit)    --html (--vc-* CSS,     vesper shot (--verify SimPulse,
                          copy-exact source)      SVG / 4x PNG cached in CAS)

## 21.2 Attach meaning to a source range

Compact 16-byte `vesper.chroma.spans/1` records attach semantic roles and primary/secondary diagnostic lenses without mutating underlying source text, keeping every website listing copy-pasteable and screen-reader friendly.

<!-- technical-detail -->

Across `vesper highlight --json` (schema `vesper.chroma.spans/1`), Lens semantic tokens, and `vesper shot`, Chroma encodes spans into a 16-byte `ChromaTokenSpanWire` record. Showcase files can start with an `@shot(...)` header and embed non-compiled Twoslash comment pins (`//  ^?` to display a token's inferred type and mode or diagnostic, and `//^!` for callout notes); passing `vesper shot --verify` compiles and runs the example inside the Codex doctest sandbox before rendering and caching the output in `~/.vesper/store` under `BLAKE3(source_partition, theme, config)`.

~~~vesper
// Exact 16-byte token span wire record (schema vesper.chroma.spans/1):
wire struct ChromaTokenSpanWire {
    byte_start: u32le,
    byte_len: u32le,
    token_class: u16le,
    semantic_flags: u16le,
    hover_sym_id: u32le,
}
// Showcase file rendered via: vesper shot examples/wal_txn.ves -o card.svg --dpi 4 --verify
@shot(title = "wal_txn.ves — Disjoint Projections & Linear Exhaustion", theme = "dusk", dpi = 4)
fn append_verified_batch(
    inout broker.{index, metrics}: Broker,
    in config: BrokerConfig,
    sink batch: RecordBatch,
) -> CommitReceipt eff [Storage, Fail[IoError]] {
    let tx: WriteTxn = Storage::begin_txn(config.max_batch_bytes);
    //  ^? WriteTxn : mod linear (rendered with .vc-lin-live wavy underline until discharged)
    match validate_crc(in batch) {
        Ok(()) => {
            broker.index.insert_in_place(sink batch);
            broker.metrics.batches_written += 1;
            tx.commit() //^! Discharges linear tx on Ok branch
        }
        Err(err) => {
            Storage::recycle_batch(sink batch);
            tx.abort(); //^! Mandatory linear cleanup on Err branch (enforced by [T-Let])
            Fail::raise(err)
        }
    }
}
~~~

Chroma and TextMate would recognize `gen`, `yield`, and `from` in the proposed suspension syntax while preserving identifier styling in ordinary name positions.

## 21.3 Render a static example or an editable snippet

Static builds bake Dusk/Dawn CSS custom properties (`--vc-*`) into `<pre data-vc-tier>` blocks that work without JavaScript, while the browser tour worker recomputes Chroma spans live on each keystroke.

<!-- technical-detail -->

`vesper highlight --html` emits copy-exact HTML styled by `vesper-chroma.css` custom properties (`--vc-*`) so static pages toggle between Vesper Dusk (`#111625`) and Vesper Dawn (`#FAF8F5`) with zero JavaScript, while `.vc-gutter` and `.vc-twoslash-pin` set `user-select: none` so copying a snippet yields pure Vesper source. Interactive playground blocks hydrate the WebAssembly highlighter to recompute token classes and linear obligation spans on live edits.

    $ vesper highlight --html --theme dusk --tier 1 examples/wal_txn.ves -o wal_txn.html
    $ vesper highlight --css -o vesper-chroma.css
    $ vesper shot examples/wal_txn.ves -o card.svg --dpi 4 --verify
    ----
    /* vesper-chroma.css — OKLCH-derived theme custom properties for Dusk & Dawn */
    :root, [data-vesper-theme='dusk'] {
        --vc-bg-card:    #111625;  --vc-fg-primary: #E2E8F5;
        --vc-linear:     #FFB454;  --vc-inout:      #5CCFE6;
        --vc-effect:     #D2A6FF;  --vc-wire-proof: #6EE7B7;
        --vc-keyword:    #FF8F9C;  --vc-comment:    #8B97B3;
    }
    [data-vesper-theme='dawn'] {
        --vc-bg-card:    #FAF8F5;  --vc-fg-primary: #1B2030;
        --vc-linear:     #B85200;  --vc-inout:      #006B80;
        --vc-effect:     #6B2FD6;  --vc-wire-proof: #087443;
        --vc-keyword:    #B4233C;  --vc-comment:    #55607A;
    }
    .vc-lin-live {
        color: var(--vc-linear);
        text-decoration: underline wavy var(--vc-linear) 1.5px;
        text-underline-offset: 4px;
    }
    .vc-gutter, .vc-twoslash-pin { user-select: none; }

## 21.4 Check both source coverage and contrast

`lean/ChromaHighlightSafety.lean` and integer luminance gates verify lossless byte coverage (concatenating spans reproduces exact input bytes) and WCAG contrast floors across Dusk and Dawn palettes.

<!-- technical-detail -->

`lean/ChromaHighlightSafety.lean` proves that any span list accepted by `verify_lossless_spans` partitions `[0, src.length)` with zero gaps (`chroma_contiguous_spans_lossless` and N-span `chroma_verify_reconstructs`), and formalizes the integer luminance gate `(max + 50) >= 7 * (min + 50)` for primary code tokens and `2 * (max + 50) >= 9 * (min + 50)` (4.5:1) for comments (`chroma_wcag_aaa_gate_sound` and `verifyGates_sound`). It also records `design_dawn_accents_fail`, showing why initial draft Dawn accents (`4.7:1` to `6.6:1` against `#FAF8F5`) were darkened for shipped code tokens (`dawn_gates`), while `website/VALIDATION.md:44` notes that Dawn UI amber badges remain `4.67:1` (WCAG AA) alongside Dusk code tokens at `>= 8.84:1`.

    -- lean/ChromaHighlightSafety.lean
    theorem chroma_contiguous_spans_lossless
        (s0 e0 s1 e1 srcLen : Nat)
        (h_start : s0 = 0) (h_le0 : s0 <= e0) (h_join : e0 = s1)
        (h_le1 : s1 <= e1) (h_end : e1 = srcLen) :
        (e0 - s0) + (e1 - s1) = srcLen := by
      omega
    ----
    theorem chroma_wcag_aaa_gate_sound
        (lumFg lumBg : Nat)
        (h_gate : (Nat.max lumFg lumBg + 50) >= 7 * (Nat.min lumFg lumBg + 50)) :
        let lMax := Nat.max lumFg lumBg
        let lMin := Nat.min lumFg lumBg
        lMax >= lMin /\ (lMax + 50) >= 7 * (lMin + 50) := by
      constructor
      · omega
      · exact h_gate

## 21.5 Generate a reusable code card

`vesper shot` lays out highlighted code and diagnostic callouts into self-contained SVG or 1x–4x PNG cards using the canonical OKLCH tokens from Appendix B.

<!-- technical-detail -->

`crates/vesper-highlight` defines the 18-variant `#[repr(u16)] pub enum VesperTokenClass`, stores OKLCH lightness/chroma/hue coordinates alongside thousandths-of-luminance (`rel_lum_x1000`) on `ThemeSwatch`, gates palettes in `verify_contrast_gates`, validates span contiguity in `verify_lossless_spans`, and lays out `PositionedGlyphRun` vectors in `build_code_card_scene` using bundled JetBrains Mono 2.304 for headless-browser-free vector SVG and `1x` to `4x` PNG export.

    // crates/vesper-highlight/src/lib.rs
    #[repr(u16)]
    pub enum VesperTokenClass {
        KeywordControl = 0,   ModalSpecifier = 1,   PassModeIn = 2,
        PassModeInOut = 3,    PassModeSink = 4,     LinearBinding = 5,
        FieldLeafMut = 6,     FieldLeafRead = 7,    EffectLinear = 8,
        EffectAbortable = 9,  TypeNominal = 10,     WireEndianScalar = 11,
        FunctionIdent = 12,   LiteralScalar = 13,   DocProofAnchor = 14,
        PunctLigature = 15,   CommentTrivia = 16,   Whitespace = 17,
    }
    pub fn verify_lossless_spans(src_len: usize, spans: &[HighlightSpan]) -> Result<(), ChromaError>;
    pub fn build_code_card_scene(
        title: &str, src: &str, spans: &[HighlightSpan], palette: &ChromaPalette, dpi_scale: u32,
    ) -> Result<CodeCardScene, ChromaError>;

# 22 Crucible testing and migration

Vesper Crucible (`vesper fuzz`, `vesper verify --refute`, and `vesper migrate`) unifies coverage-guided concolic fuzzing, native `@vesper/sundance` SMT refutation, shortlex `ChoiceTape` shrinking, DPOR schedule exploration, and C/Rust migration.

<!-- technical-detail -->

Vesper Crucible pairs coverage-guided and concolic property testing with obligation-safe counterexample shrinking and differential C/Rust migration harnesses. Every generated input and simulated scheduling decision flows from a flat `ChoiceTape` so failing traces replay deterministically and shrink to minimal reproducers without violating linear resource cleanup.

Crucible is implemented in `crates/vesper-crucible` (with C/Rust lifting in `crates/vesper-migrate` and CLI tools in `crates/vesper-tools/src/fuzz.rs` and `migrate.rs`), shipping `vesper fuzz <file.ves> --target <fn> [--native] [--native-coverage] [--differential <fn>]`, `vesper verify --refute <file.ves> --contract <fn>`, `vesper test <FILE|DIR> --mutate`, and `vesper migrate --source <path> -o <dir> --artifact <lib>`. Termination, migration header equivalence, and sleep-set DPOR models are proved in `lean/CrucibleShrink.lean`, `lean/CrucibleMigrationSafety.lean`, and `lean/CrucibleDpor.lean`. Per `REVIEW-STATUS.md`, `TYPE-09` confines Bitwuzla solving to finite `QF_UFBV` bit-vector guards while shipped `fuzz.rs` restricts CLI parameter carriers to `i64`, `u64`, `u32`, `u8`, and `bool`, `ECO-02` through `ECO-04` require manual review of foreign pointer aliasing in lifted signatures, and `SYS-04` leaves hardware MPK/PKRU sandbox isolation unverified.

Symbolic refutation (`vesper verify --refute`) is backed by `@vesper/sundance` (`packages/vesper-sundance`), Vesper's self-hosted 35-module SMT and LRAT engine covering CDCL watch lists, EUF, LIA/BigLIA, NIA, BitVec, algebraic datatypes, and Horn clauses, while `vesper migrate --call-modes` (`crates/vesper-migrate/vesper`) automates `inout` and `sink` call-site migration.

## 22.1 Explore program behavior with properties

Parameterized property tests draw structured inputs and virtual thread schedules from a unified 64-bit `ChoiceTape`, pairing branch-distance feedback with `@vesper/sundance` (Vesper's self-hosted CDCL/EUF/LIA/NIA/BitVec/Datatype/Horn solver) to solve new path conditions.

<!-- technical-detail -->

`vesper fuzz` drives checked functions from a `ChoiceTape` in the reference evaluator and, with `--native`, cross-checks every execution against the Cranelift JIT. Passing `--native-coverage` compiles the target with Stage 5 Cranelift edge counters (`CoverageFeedbackMap` power-of-2 hit buckets) and branch comparison-operand logging (`vesper::native_coverage`), pairing input-to-state mutation with Bitwuzla `QF_UFBV` bit-vector path negation when a guard stalls. In shipped `fuzz.rs`, CLI fuzz and `--refute` targets accept scalar `i64`, `u64`, `u32`, `u8`, and `bool` parameters; before attempting a Lean proof, `vesper verify --refute` searches for counterexamples to a `bool` contract under an optional `--requires` predicate and writes shrunk failures as formatted `@test` regression functions via `--regressions`, while `vesper test --mutate` measures suite adequacy against source mutants.

    $ vesper fuzz src/codec.ves --target parse_frame --native-coverage --differential shadow_frame --regressions reg.ves
    $ vesper verify --refute src/codec.ves --contract prop_roundtrip --requires valid_len --native-coverage
    $ vesper test src/codec.ves --mutate --max-mutants 128
    $ vesper migrate --source legacy/codec.h -o port/ --artifact target/release/libcodec.a

## 22.2 Shrink a failing choice tape

When a property or concurrency test fails, Crucible shrinks the `ChoiceTape` in shortlex order while preserving pairing and linear-resource balance invariants (`lean/CrucibleShrink.lean`), collapsing thousand-step schedules into minimal counterexamples.

<!-- technical-detail -->

Attaching shrinkers to types breaks down when shrinking interleaved `SimPulse` fiber schedules or stateful `Mode::Linear` protocols such as `WriteTxn`. Crucible records both `FuzzSource` data draws and simulated scheduling choices on a single `ChoiceTape` of `u64` words (complemented by sleep-set DPOR schedule exploration). On failure, two-phase shortlex shrinking strictly lowers `ShrinkKey = (tape.len, sum(tape))` while re-running the unmodified handler so every intermediate candidate stays 100 percent linear-obligation-valid.

    ChoiceTape [u64; N]  <═══════ Bitwuzla QF_UFBV Negated Guard / Mutated Seed
           │
           v
    ┌─────────────────────────────────────────────────────────────────────────┐
    │ Handler Execution: FuzzSource draws + SimPulse seeded schedule          │
    │ Cranelift CoverageFeedbackMap (virgin_edges) + Evaluator Cross-Check    │
    └──────┬───────────────────────────────────────────┬──────────────────────┘
           │ novel edge / pass                         │ Failure / Refutation!
           └──> Corpus                                 v
                                       ┌──────────────────────────────────────┐
                                       │ Two-Phase Shortlex Shrinker          │
                                       │ 1. Delete spans  (len' < len)        │
                                       │ 2. Binary-zero   (len'=len, sum'<sum)│
                                       │ Accept iff fails & Mode::Linear ok   │
                                       └───────────────┬──────────────────────┘
                                                       v
                                           Minimal @test Regression Case

~~~vesper
linear effect FuzzSource {
    fn draw_u64_bounded(max_inclusive: u64) -> u64;
    fn draw_bytes[r: Region](in arena: RegionCap[r], max_len: usize) -> RegionSlice[r, u8];
    fn assume_guard(cond: bool) -> Unit;
}
@fuzz_prop(concolic = true, max_runs = 1_000_000)
fn prop_wal_crash_recovery_idempotent[P: IsaProfile]()
    -> Result[Unit, WalError] eff [FuzzSource, Isa[P], Fail[WalError]]
{
    Region::scoped(256.kib(), |cap scratch| {
        let raw_payload = FuzzSource::draw_bytes(in scratch, 4096);
        let crash_after_sqe = FuzzSource::draw_u64_bounded(8);
        let schedule_seed = FuzzSource::draw_u64_bounded(0xFFFF_FFFF_FFFF_FFFF);
        SimPulse::run_seeded(schedule_seed, crash_after_sqe, || {
            let mut store = MemNvmeStorage::with_region(in scratch);
            let tx: WriteTxn = store.begin_txn(4096);
            match store.stage_and_commit_checked[P](sink tx, in raw_payload) {
                Ok(receipt) => store.verify_recovered_slot(receipt.wal_slot, in raw_payload),
                Err(_io_fault) => store.verify_zero_orphaned_pages(),
            }
        })
    })
}
~~~

## 22.3 Compare implementations during a migration

`vesper migrate` lifts C/Rust headers into `.vsys` manifests and Vesper stubs—and `vesper migrate --call-modes` inserts explicit `inout`/`sink` call markers—paired with differential lockstep harnesses (`lean/CrucibleMigrationSafety.lean`) that compare state and output parity.

<!-- technical-detail -->

`vesper migrate --source <path> -o <dir> --artifact <lib>` lifts preprocessor-free C headers (`.h`), Rust files (`.rs`), or Rust crates (`Cargo.toml` plus `src/lib.rs`) into `<stem>.ves` declarations, `<stem>.migrate.txt` notes, and a Bridge `<stem>.vsys` manifest; omitting `--artifact` suppresses `.vsys` emission because every Bridge manifest must pin a concrete library `BLAKE3` digest. Differential harnesses (`--differential` and `@differential_shadow`) compare both return codes and mutated state across fuzz corpora.

~~~vesper
// 1. Bridge .vsys manifest synthesized by `vesper migrate` (pinned to artifact BLAKE3):
sys library LegacyCodecAbi (rust_crate = "legacy_codec ^0.8.0") {
    fn legacy_parse_batch_header(
        nocapture in raw_bytes: CSlice[u8],
        nocapture inout out_crc: u32,
        nocapture inout out_count: i32,
    ) -> ForeignVal[i32];
}
// 2. Lifted lifetime-free Vesper parser over a 61-byte KafkaBatchWireHeader:
fn vesper_parse_batch_header(
    in raw_bytes: ByteSlice,
    inout state.{last_crc, record_count}: DecoderStats,
) -> Result[i64, WireLayoutError] eff [Fail[WireLayoutError]] {
    let in hdr = raw_bytes.view_wire_prefix[KafkaBatchWireHeader]()?;
    state.last_crc = hdr.crc.to_native();
    state.record_count = hdr.records_count.to_native();
    Ok(hdr.base_offset.to_native())
}
// 3. Differential shadow harness comparing C/Rust outputs and state mutations:
@differential_shadow
fn shadow_verify_legacy_vs_vesper(
    in raw_input: ByteSlice,
) -> Result[Unit, DiffMismatch] eff [Ffi[LegacyCodecAbi], Fail[DiffMismatch]] {
    let mut legacy_crc: u32 = 0;
    let mut legacy_cnt: i32 = 0;
    let legacy_rc = handle Ffi[LegacyCodecAbi] isolated(mpk) in {
        LegacyCodecAbi::legacy_parse_batch_header(
            in raw_input.as_cslice(), inout legacy_crc, inout legacy_cnt,
        ).validate_i32()
    };
    let mut v_stats = DecoderStats { last_crc: 0, record_count: 0 };
    let vesper_res = handle Fail[WireLayoutError] in {
        Ok(vesper_parse_batch_header(in raw_input, inout v_stats.{last_crc, record_count}))
    } with {
        return r => r,
        raise(e) => Err(e),
    };
    Crucible::assert_differential_equiv(legacy_rc, legacy_crc, legacy_cnt, in vesper_res, in v_stats)
}
~~~

Two `REVIEW-STATUS.md` caveats apply directly when migrating foreign code. Under `ECO-02` through `ECO-04`, lifted `nocapture` and disjoint `inout` projections reflect syntactic C/Rust parameter inspection and must be audited manually against hidden foreign pointer aliasing, interior mutability, or shared globals; under `SYS-04`, the `isolated(mpk)` (`WRPKRU` / `POR_EL0`) hardware sandbox shown above remains a proposed design control rather than a verified isolation boundary.

## 22.4 Explain why reduction stops

Shortlex well-foundedness guarantees that shrinking terminates in finitely many steps, while bounded DPOR sleep-set exploration (`lean/CrucibleDpor.lean`) prunes commuting fiber interleavings without missing race classes.

<!-- technical-detail -->

Three Lean 4 developments model Crucible's guarantees with zero custom axioms. `lean/CrucibleShrink.lean` proves `smaller_wf`, `choice_tape_shrink_terminates`, `delete_span_smaller`, `set_lower_smaller`, and total `shrink` termination under `Prod.Lex (· < ·) (· < ·)` on `(tape.length, tapeSum tape)`. `lean/CrucibleMigrationSafety.lean` proves `choice_tape_shrink_terminates` alongside full round-trip and parser equivalence (`migrated_batch_header_matches_spec`) for the signed big-endian 61-byte `KafkaBatchWireHeader`. `lean/CrucibleDpor.lean` proves `every_trace_class_visited`: sleep-set depth-first exploration under symmetric action independence (`Commutes`) visits at least one representative of every Mazurkiewicz trace class within the fuel bound (without claiming FG05 persistent sets or Rust code refinement).

    -- lean/CrucibleShrink.lean & lean/CrucibleMigrationSafety.lean & lean/CrucibleDpor.lean
    theorem choice_tape_shrink_terminates
        (len1 len2 sum1 sum2 : Nat)
        (h_step : len2 < len1 ∨ (len2 = len1 ∧ sum2 < sum1)) :
        Prod.Lex (· < ·) (· < ·) (len2, sum2) (len1, sum1) := by
      rcases h_step with h_lt | ⟨h_eq, h_sum⟩
      · exact Prod.Lex.left _ _ h_lt
      · subst h_eq; exact Prod.Lex.right _ h_sum
    ----
    theorem migrated_batch_header_matches_spec (hdr : KafkaBatchWireHeader) (st : DecoderStats) :
        (vesperParseBatchHeader (Wire.toBytes hdr) st).map Prod.fst = .ok hdr.baseOffset.toNative := by
      simp [vesperParseBatchHeader]
    ----
    -- CrucibleDpor: sleep-set DFS from empty sleep set visits every maximal Mazurkiewicz trace class <= fuel:
    theorem every_trace_class_visited (hcomm : Commutes step indep) (w : List α) ...

## 22.5 Preserve the smallest useful replay

Failing runs seal minimal `.vchrono` regression capsules and `@case(...)` source pins so every discovered counterexample replays deterministically in `vesper test`.

<!-- technical-detail -->

In `crates/vesper-crucible`, `ChoiceTape::shrink_failure` enforces the exact `ShrinkKey` descent modeled in `lean/CrucibleShrink.lean`, `CoverageFeedbackMap::record_iteration` updates `virgin_edges` hit buckets, and `lift_rust_param_to_vesper_projection` synthesizes lifetime-free `in`, `inout x.{...}`, or `sink` signatures from extracted read/write field paths.

    // crates/vesper-crucible/src/lib.rs
    pub struct ChoiceTape { pub values: Vec<u64> }
    impl ChoiceTape {
        pub fn shrink_failure(&self, mut reproduces_failure: impl FnMut(&Self) -> bool) -> Self {
            // Phase 1: chunk deletion (halving chunk = len/2 .. 1) strictly lowers tape.len()
            // Phase 2: per-index binary search [0..best[i]) strictly lowers sum(tape)
        }
    }
    pub struct CoverageFeedbackMap { pub virgin_edges: Vec<u8>, pub discovered_edges: usize }
    pub fn lift_rust_param_to_vesper_projection(summary: &LegacyRustParamSummary) -> String;

# 23 Chrono recording and reverse debugging

Vesper Chrono (`vesper replay`, `crates/vesper-chrono`) records compact `.vchrono` flight-recorder capsules at lexical effect boundaries so engineers can step backward to the exact fiber yield, message, or ownership transfer behind a production or test failure.

<!-- technical-detail -->

When a long-running service stalls or corrupts a field, a final core dump shows what remains in memory but not which earlier transition moved a linear handle or overwrote a projection. Vesper Chrono records nondeterministic outcomes at lexical effect boundaries and indexes both `inout` mutations and `Mode::Linear` obligation hops for backward inspection.

Chrono is implemented in `crates/vesper-chrono` with CLI front ends in `crates/vesper-tools/src/replay.rs` and `top.rs`, shipping `vesper replay <bundle.vchrono> (--key <hex> | --key-file <path>) [--timeline] [--watch <place> [--before <seq>]] [--lineage <id>]` and `vesper top --chrono <bundle.vchrono> (--key <hex> | --key-file <path>)`. Interaction-tree replay, snapshot folds, lineage completeness, and reverse watchpoints are proved in `lean/ChronoReplay.lean`. Per `REVIEW-STATUS.md` and `crates/vesper-tools/src/replay.rs`, the shipped CLI verifies keyed-BLAKE3 `.vchrono` MACs and replays event transcripts, watchpoints, and obligation lineages without restoring full process-image memory snapshots, while the proposed sub-2-percent recording overhead, hardware IPT/ETM branch reconstruction, and external FFI nondeterminism bounds remain workload- and runtime-dependent.

## 23.1 Record what makes a run nondeterministic

Because nondeterminism enters Vesper code through explicit lexical effects (`Clock`, `Net`, `Storage`, `Scope`) rather than ambient globals, recording effect completions between periodic snapshots reconstructs deterministic execution with low overhead and `@pii` redaction.

<!-- technical-detail -->

Chrono interposes a lock-free recording handler on the lexical `EvidenceVector` (`r15` on `x86_64`, `x28` on AArch64) across nondeterministic capabilities (`Net`, `Storage`, `Clock`, `RdmaQp`, and `Ffi`) so pure computation between effect boundaries runs without syscall traps. In the full architecture, zero-`Pin` relocatable fiber stacks and contiguous `VirtualArena` slabs allow incremental copy-on-write shard checkpoints (`userfaultfd` write-protect on Linux, Mach `vm_copy` on macOS, and `MEM_RESET` tracking on Windows) at fiber yield points, while optional hardware branch tracing synchronizes Intel Processor Trace (`IPT`) or Arm CoreSight `ETM` rings via `ipt_tsc_anchor` (`rdtscp` / `cntvct_el0`). Before serializing any `.vchrono` bundle, Chrono excludes `Vesper Vault` `SecretSlab` pages (`MADV_DONTDUMP`), scrubs `@pii` fields, and authenticates retained records under a 32-byte keyed-BLAKE3 MAC.

## 23.2 Decode a flight-log entry

Padding-free 32-byte `vchrono` frame headers record virtual timestamps, fiber IDs, effect tags, and linear-handle mint/move/consume lineage events in lock-free per-worker rings.

<!-- technical-detail -->

Every recorded effect completion begins with a padding-free 32-byte `ChronoEventWireHeader` storing a monotonic `lamport_seq`, `fiber_id`, hardware `ipt_tsc_anchor`, `effect_id`, `op_tag`, and `payload_byte_len`. Alongside effect records, Chrono tracks `ObligationHop` chains (`Mint`, `SinkMove`, `ChannelHandoff`, `UnpackDischarge`) under `linear effect ChronoReplay` so `ReplaySession` itself obeys linear open-to-close cleanup.

~~~vesper
// Exact 32-byte padding-free flight-log frame header:
wire struct ChronoEventWireHeader {
    lamport_seq: u64le,
    fiber_id: u64le,
    ipt_tsc_anchor: u64le,
    effect_id: u16le,
    op_tag: u16le,
    payload_byte_len: u32le,
}
copy struct TraceCursor { epoch_id: u32, lamport_seq: u64 }
copy struct ObligationHop {
    lamport_seq: u64,
    fiber_id: u64,
    source_span_id: u32,
    hop_kind_tag: u8,
}
linear struct ReplaySession { bundle_fd: u32, active_cursor: TraceCursor }
linear effect ChronoReplay {
    fn open_bundle(in path: ByteSlice) -> Result[ReplaySession, ReplayError];
    fn reverse_watch_inout(
        inout session: ReplaySession,
        local_place_hash: u64,
    ) -> Result[TraceCursor, ReplayError];
    fn query_linear_lineage[r: Region](
        in session: ReplaySession,
        in scratch: RegionCap[r],
        obligation_id: u64,
    ) -> RegionSlice[r, ObligationHop];
    fn close_session(sink session: ReplaySession) -> Unit;
}
~~~

## 23.3 Work backward from a bad outcome

Reverse debugging restores the nearest preceding keyframe, replays the recorded effect transcript forward to `target_step - 1`, and answers both memory reverse-watchpoints and generational `ResId` ownership-lineage queries.

<!-- technical-detail -->

On a stalled shard or failed invariant, operators inspect open `Mode::Linear` obligations and wait-for cycles with `vesper top --chrono` and query the authenticated `.vchrono` bundle via `vesper replay` or a programmatic `ChronoReplay` triage routine. Note that in shipped `crates/vesper-tools/src/replay.rs`, `vesper replay` folds retained events through an authenticated BLAKE3 transcript chain and answers `--timeline`, `--watch`, and `--lineage` queries directly from the verified log; reconstructing live domain state from checkpoint bytes is an embeddable library `Replayer` trait hook rather than an OS process-snapshot restore.

    $ vesper top --chrono crash.vchrono --key-file bundle.key
    $ vesper replay crash.vchrono --key-file bundle.key --timeline
    $ vesper replay crash.vchrono --key-file bundle.key --watch 0x8fa1_2204 --before 9400
    $ vesper replay crash.vchrono --key-file bundle.key --lineage 42

~~~vesper
fn diagnose_stalled_wal_bundle(
    in bundle_path: ByteSlice,
    stalled_txn_obligation_id: u64,
    corrupted_index_place_hash: u64,
) -> Result[(TraceCursor, u32), ReplayError] eff [ChronoReplay, Fail[ReplayError]] {
    let mut sess: ReplaySession = ChronoReplay::open_bundle(in bundle_path)?;
    // [T-Let] forbids `?` across Fail[ReplayError] while linear `sess` is live:
    match ChronoReplay::reverse_watch_inout(inout sess, corrupted_index_place_hash) {
        Ok(culprit_cursor) => {
            let hop_count = Region::scoped(64.kib(), |cap arena| {
                let hops = ChronoReplay::query_linear_lineage(
                    in sess, in arena, stalled_txn_obligation_id,
                );
                hops.len() as u32
            });
            ChronoReplay::close_session(sink sess);
            Ok((culprit_cursor, hop_count))
        }
        Err(err) => {
            ChronoReplay::close_session(sink sess);
            Fail::raise(err)
        }
    }
}
~~~

## 23.4 Identify the replay assumptions

`lean/ChronoReplay.lean` proves deterministic replay equivalence and linear-lineage conservation over modeled effect transcripts; unrecorded foreign memory races or external OS state lie outside the capsule boundary.

<!-- technical-detail -->

`lean/ChronoReplay.lean` proves four model theorems with zero custom axioms: `chrono_replay_reproduces_live_execution` (replaying a recorded `(op, answer)` `Tape` over an interaction tree `Prog α` reproduces the live output, consumes the exact tape, and re-emits the identical trace), `replay_from_snapshot` and `checkpoint_restore_replays_to_live` (suffix replay from an epoch state equals full-prefix execution, while `restore_rejects_relocation` guards base-address identity), `lineage_complete` (every moved, discharged, or leaked obligation in a valid hop log has a unique preceding `mint`), and `reverse_watch_finds_latest_mutation`. Unrecorded shared-memory data races or FFI mutations outside modeled effects lie outside the replay guarantee.

    -- lean/ChronoReplay.lean
    theorem chrono_replay_reproduces_live_execution {α : Type}
        (env : Nat → Nat → Nat) (p : Prog α) :
        let live := recordRun env 0 p
        replay live.2 p = some (live.1, live.2, []) := by
      have h := replay_recorded_prefix env p 0 []
      simpa using h
    ----
    theorem reverse_watch_finds_latest_mutation
        (writes : List Nat) (queryTs hitTs : Nat)
        (h_mem : hitTs ∈ writes) (h_lt : hitTs < queryTs)
        (h_max : ∀ w ∈ writes, w < queryTs -> w ≤ hitTs) :
        hitTs < queryTs ∧ ∀ w ∈ writes, hitTs < w -> queryTs ≤ w := ...

## 23.5 Index a trace for repeated questions

Indexing traces by `(address, step)` and generational `(slot, gen)` separates memory reuse from resource identity:

    Event 10   mint WriteTxn T1 in slot 4
    Event 12   move T1 into WalWriter::flush
    Event 15   consume T1 in WriteTxn::commit
    Event 21   mint WriteTxn T2 in slot 4

A raw slot-4 watchpoint hits both transactions, whereas a generational lineage query for `T1` terminates cleanly at Event 15.

<!-- technical-detail -->

`ChronoTimelineIndex` in `crates/vesper-chrono` indexes writes by `place_hash` (`writes_by_place`) and resource hops by monotonic 64-bit `obligation_id` (`linear_lineages`) so physical slot reuse never conflates distinct linear lifetimes, rejecting any duplicate consumption after `LineageStepKind::UnpackedTerminal` with `ChronoError::DoubleTerminalDischarge`.

Consider a trace in which two transactions reuse storage slot 4 (`place_hash = 0x04`):

    Lamport:  [Snap E0] ──> Seq 10 ──────> Seq 12 ──────> Seq 15 ──> [Snap E1] ──> Seq 21 ──> Seq 25
    Event:                  mint T1        transfer T1    consume T1               mint T2    (query)
    Slot 4:                 write(0x04)    write(0x04)    write(0x04)              write(0x04)   │
    id=101:                 [Minted] ────> [SinkMoved] ─> [UnpackedTerminal]                     │
    id=102:                                                                        [Minted] ─────┤
    Watch:    find_last_writer_before(0x04, 25) <═════════(nearest Snap E1 + hit Seq 21)═════════┘
    Lineage:  obligation_lineage(101) ══> [Seq 10, Seq 12, Seq 15] (stops at 15; never bleeds into T2!)
    ----
    // crates/vesper-chrono/src/lib.rs
    pub enum ChronoError {
        DoubleTerminalDischarge { obligation_id: u64 },
        UnknownObligation { obligation_id: u64 },
    }
    impl ChronoTimelineIndex {
        pub fn find_last_writer_before(
            &self, place_hash: u64, before_seq: u64,
        ) -> Option<(Option<SnapshotEpoch>, InOutWriteEvent)> { /* partition_point O(log N) */ }
        pub fn record_obligation_hop(
            &mut self, obligation_id: u64, hop: ObligationLineageEvent,
        ) -> Result<(), ChronoError> { /* errors with DoubleTerminalDischarge after UnpackedTerminal */ }
    }

A reverse watchpoint `find_last_writer_before(0x04, 25)` inspects `writes_by_place` and sees mutations from both `T1` and `T2`, paired with the nearest preceding `SnapshotEpoch` (`E1`). By contrast, `obligation_lineage(101)` terminates cleanly at event `15` (`UnpackedTerminal`), never attributing slot 4's event `21` lifetime (`obligation_id = 102`) to `T1` and catching any erroneous second discharge of `101` with `DoubleTerminalDischarge`.

# 24 Metronome performance measurements

Vesper Metronome (`vesper bench`, `crates/vesper-bench`, and `crates/vesper-bench-pmu`) pairs hardware PMU cycle, instruction, and cache-miss counters with randomized layout stabilization and statistical regression gates.

<!-- technical-detail -->

Comparing two versions of a hot path requires isolating the measured work from setup noise, accounting for hardware counter wraparound, and separating genuine algorithmic changes from memory-layout accidents or shared host drift. Vesper Metronome combines hardware performance monitoring unit (PMU) counters, interleaved A/B execution, layout randomization, and non-parametric confidence-interval gates.

Metronome is implemented in `crates/vesper-bench` and `crates/vesper-bench-pmu` with CLI execution in `crates/vesper-tools/src/bench.rs` and CI port gating in `aspect ci flip-gate --`, shipping `vesper bench FILE [--compare git:REV] [--pmu] [--pmu-provider group|rdpmc|kpc] [--randomize-layout N] [--deterministic] [--asm] [--expect-vectorized] [--expect-zero-alloc]`. Counter wraparound and paired drift arithmetic are modeled in `lean/MetronomeArithmetic.lean`. Per `REVIEW-STATUS.md` and `crates/vesper-tools/src/bench.rs`, the shipped CLI compiles bounded nongeneric pure scalar kernels (leaving recursive, aggregate, or fallible kernels and the library-only `vesper_bench::causal` profiler to Rust/library harnesses), `--randomize-layout` perturbs child-process heap, stack, and environment offsets rather than relocating JIT machine code, and `--deterministic` counts reference-evaluator steps rather than proving constant hardware execution time.

## 24.1 Pick counters that answer the question

Hardware performance monitoring units (`perf_event_open`, Apple `kpc`, Windows PMU) measure actual retired instructions, branches, and L1/LLC misses alongside `AllocationObserver` zero-allocation checks (`zero_alloc = true`).

<!-- technical-detail -->

`crates/vesper-bench-pmu` reads hardware counters via Linux `perf_event_open` group syscalls (`--pmu-provider group`), Linux `x86_64` user-space `RDPMC` over mapped perf pages (`--pmu-provider rdpmc`), or macOS Apple Silicon fixed `kpc` counters (`--pmu-provider kpc`), along with optional `--pmu-events` (`ref-cycles`, `l1d-read-misses`, `llc-read-misses`, `branch-mispredicts`, `simd-ops`, `tma-slots`, `tma-backend-bound`). When `--pmu` is requested and hardware counters are unavailable (for instance under restrictive `perf_event_paranoid` or unprivileged `kpc`), `vesper bench` reports an explicit `UnavailableReason` and exits inconclusive without silently falling back to wall-clock timers.

Hardware cycle counts and structural source contracts answer distinct questions. Passing `--expect-zero-alloc` audits per-thread heap allocations across every measured window via `CountingAllocator`, `--expect-vectorized` and `--asm` inspect Cranelift CLIF value types and emitted SIMD instructions directly, and `--deterministic` counts exact reference-evaluator steps with zero variance.

    $ vesper bench benches/hash.ves --compare git:main --pmu --pmu-provider rdpmc --max-regression-bp 100
    $ vesper bench benches/hash.ves --randomize-layout 16 --signed-rank
    $ vesper bench benches/simd_scan.ves --asm --expect-vectorized --expect-zero-alloc
    $ vesper bench benches/scalar_step.ves --deterministic --json

## 24.2 Measure a batch that consumes its inputs

Benchmarking a `sink` function such as `WriteTxn::commit` requires preparing a fresh batch of linear inputs outside the timed window, then snapshotting PMU registers strictly around the consuming kernel.

<!-- technical-detail -->

Benchmarking a consuming operation such as `WriteTxn::commit(sink self)` must not time input allocation or clone overhead, and optimization barriers must not force SIMD registers onto the stack. Metronome records per-window counters into a 64-byte L1-cache-line `PmuSampleWire` struct, provides a register-preserving Stage 5 Cranelift `black_box` value barrier, and exposes `BenchHarness::iter_linear_batched` to mint linear batches inside an untimed `Region` arena before bracketing only the `sink` consumer with PMU fences.

~~~vesper
// Exact 64-byte (1 L1 cache line, 0 implicit padding) PMU & TMA sample wire record:
wire struct PmuSampleWire {
    ref_cycles: u64le,
    instructions_retired: u64le,
    l1d_read_misses: u64le,
    llc_misses: u64le,
    branch_mispredicts: u64le,
    simd_vec_uops_retired: u64le,
    arena_bump_bytes: u64le,
    tma_backend_bound_slots_bp: u32le,
    icache_rand_offset_bytes: u32le,
}
fn black_box[T: mod linear](sink val: T) -> T eff [];
linear effect BenchHarness {
    fn iter_linear_batched[In: mod linear, Out: mod affine, r: eff](
        setup: fn(in RegionCap[bench_reg], usize) -> In eff [bench_reg: Region],
        body: fn(sink In) -> Out eff [r],
    ) -> PmuSampleWire eff [r];
    fn causal_progress_point(point_name: StaticStr) -> Unit;
}
~~~

## 24.3 Express a gate for a real workload

`@bench(...)` gates bind cycle, instruction, or zero-allocation budgets to scalar and SIMD kernels across representative input sizes and partial vector tails while black-boxing outputs against dead-code elimination.

<!-- technical-detail -->

In full Vesper benchmark suites, `@bench(...)` annotations attach zero-allocation, SIMD vectorization, L1D miss, and instruction-per-byte budgets directly to workload functions, while shipped CLI `vesper bench` runs direct scalar kernels and `vesper_bench::causal` provides library-level virtual-speedup profiling for multi-thread host pipelines.

~~~vesper
@bench(
    zero_alloc = true,
    expect_vectorized = true,
    max_instructions_per_byte = 2.2,
    stabilizer_pages = 16,
)
fn bench_simd_json_ndjson_ingest[P: IsaProfile](
    in sample_ndjson_64k: AlignedSlice[u8, 64],
) -> u32 eff [BenchHarness, Isa[P], Fail[JsonError]] {
    Region::scoped(256.kib(), |cap scratch| {
        let mut tiles = TiledSeq::with_region[TelemetryPoint](in scratch, 1024);
        let input = black_box(sample_ndjson_64k.as_bytes());
        let parsed = ingest_ndjson_to_tiles[P, scratch](in scratch, in input, inout tiles)?;
        black_box(parsed)
    })
}
@bench(zero_alloc = true, max_l1d_misses_per_op = 4)
fn bench_linear_wal_commit_fastpath() -> PmuSampleWire eff [BenchHarness, Storage] {
    BenchHarness::iter_linear_batched(
        |in arena, idx| Storage::mock_staged_txn_in_region(in arena, idx as u64, 512),
        |sink tx: WriteTxn| {
            handle Fail[IoError] in {
                Ok(black_box(tx.commit()))
            } with {
                return res => res,
                raise(e) => Err(e),
            }
        },
    )
}
~~~

## 24.4 Account for wraparound and shared drift

`lean/MetronomeArithmetic.lean` verifies wrap-safe modular PMU delta recovery (`(end - start) mod 2^W` when elapsed counts stay below `2^W`) and paired interleaved A/B epoch sampling that cancels background thermal drift.

<!-- technical-detail -->

Take a toy 8-bit counter: a start reading of `250` and an end reading of `4` represent `(4 - 250) mod 256 = 10` events provided fewer than `256` events elapsed, whereas a second full wrap produces the same readings. On `x86_64`, user-space `RDPMC` performance counters are 48 bits wide (`mask48 = (1 << 48) - 1`): masked modular subtraction `((endRaw - (startRaw &&& mask48)) &&& mask48)` recovers the exact elapsed count whenever `delta < 2^48` (`rdpmc_48bit_wrap_delta_exact` via `bv_decide`, alongside `width64_modular_delta_exact` in `lean/MetronomeArithmetic.lean`).

Similarly, running interleaved pairs cancels common additive thermal or hypervisor drift `commonDrift` in paired differences `(b + commonDrift) - (a + commonDrift) = b - a` (`paired_interleaving_cancels_common_drift` and `paired_additive_drift_difference`). Crucially, `lean/MetronomeArithmetic.lean` also proves `common_drift_ratio_counterexample`: additive drift does not cancel in a ratio `(b + d) / (a + d)`, which is why Metronome inspects paired differences alongside median ratios.

    -- Manuscript 48-bit x86_64 RDPMC wrap-exactness & lean/MetronomeArithmetic.lean
    theorem rdpmc_48bit_wrap_delta_exact (startRaw delta : BitVec 64)
        (h_delta_fits : delta < (1#64 <<< 48)) :
        let mask48 : BitVec 64 := (1#64 <<< 48) - 1#64
        let endRaw : BitVec 64 := (startRaw + delta) &&& mask48
        ((endRaw - (startRaw &&& mask48)) &&& mask48) = delta := by
      bv_decide
    ----
    theorem paired_interleaving_cancels_common_drift (trueA trueB commonDrift : Int) :
        let measA := trueA + commonDrift
        let measB := trueB + commonDrift
        measB - measA = trueB - trueA := by
      omega
    ----
    -- lean/MetronomeArithmetic.lean: additive drift cancels in differences, NOT ratios:
    theorem paired_additive_drift_difference (a b commonDrift : Int) :
        (b + commonDrift) - (a + commonDrift) = b - a := by omega
    theorem common_drift_ratio_counterexample : (2 + 1) * 1 ≠ 2 * (1 + 1) := by decide

## 24.5 Compare paired measurements

Paired non-parametric confidence intervals and randomized instruction/stack cache offsets (`stabilizer_icache_offset_bytes`) separate true algorithmic regressions from code-alignment luck before failing a CI benchmark gate.

<!-- technical-detail -->

`crates/vesper-bench` executes paired `ABBA` (`A, B, B, A`) epochs (`run_abba`) to balance linear drift within each epoch, generates SplitMix64 64-byte cache-line offsets (`stabilizer_icache_offset_bytes`) and child-process stack/heap/environment padding (`--randomize-layout`) to verify that speedups survive layout perturbation, and computes Hodges-Lehmann Walsh-average shift estimates (`hodges_lehmann.rs`), exact binomial order-statistic 95 percent median confidence intervals (`analyze_pairs`), and exact Wilcoxon signed-rank p-values (`signed_rank_exact_paired_samples`).

    Epoch k (SplitMix64 64B Offset + Stack/Heap/Env Padding):
    ┌─────────────────┐   RDPMC   ┌───────────────────────────┐   RDPMC   ┌──────────────────┐
    │ Untimed Region  │ ────────> │ Paired ABBA Quanta        │ ────────> │ PmuSampleWire    │
    │ Linear Setup    │  start48  │ [ A(Rust) -> B -> B -> A ]│   end48   │ (64B, 48b delta) │
    └─────────────────┘           └───────────────────────────┘           └────────┬─────────┘
                                                                                   │
         ┌─────────────────────────────────────────────────────────────────────────┘
         v
    ┌────────────────────────────────────────────┐     ┌─────────────────────────────────────┐
    │ Statistical Engine (crates/vesper-bench)   │     │ CI flip-gate (scripts/ci/flip_gate) │
    │ - Hodges-Lehmann shift & 95% binomial CI   │ ──> │ 1. [[tests]] exit 0                 │
    │ - Exact Wilcoxon signed-rank p-value       │     │ 2. [differential] differences = 0   │
    │ - CountingAllocator 0-alloc & CLIF SIMD    │     │ 3. [[abba]] 95% CI upper <= 1.5x    │
    └────────────────────────────────────────────┘     └─────────────────────────────────────┘

In continuous integration, `aspect ci flip-gate --` and per-crate `flip-gate.json` manifests (such as `crates/vesper-aegis/flip-gate.json`) enforce the repository's self-hosting Rust-exit bar before any Rust module is deleted in favor of its Vesper port: every `tests` suite must exit `0`, `differential` fuzzing must report `differences=0`, and every `abba` workload compiled with `-C target-cpu=native` must keep the upper bound of `vesper-bench`'s 95 percent `ABBA` Vesper/Rust median-ratio interval at or below `1.5x`.

    // CI Rust-to-Vesper port gate (aspect ci flip-gate -- & crates/vesper-aegis/flip-gate.json)
    $ python3 aspect ci flip-gate -- vesper-aegis --epochs 30 --threshold 1.5
    ----
    name = "vesper-aegis"
    build = ["cargo build --locked --release -p vesper-aegis --example abba"]
    [[tests]]
    run = "cargo test --locked --release -p vesper-aegis"
    [differential]
    run = "cargo test --locked --release -p vesper-aegis --test port_differential"
    [[abba]]
    workload = "snp"
    run = "aspect crate aegis bench-abba -- flip-gate snp"
    ----
    // crates/vesper-bench/src/lib.rs: 48-bit RDPMC delta & SplitMix64 64B Stabilizer offset
    pub const PMU_COUNTER_MASK_48: u64 = (1u64 << 48) - 1;
    pub const fn pmu_delta_48bit(start_raw: u64, end_raw: u64) -> u64 {
        end_raw.wrapping_sub(start_raw & PMU_COUNTER_MASK_48) & PMU_COUNTER_MASK_48
    }
    pub fn stabilizer_icache_offset_bytes(seed: u64, epoch: u64) -> u32;
    pub fn evaluate_paired_benchmark_gate(
        spec: &BenchGateSpec, samples: &[PairedEpochSample],
    ) -> Result<i64, BenchGateFailure>;

# 25 Check distributed protocols with Tempest

Vesper Tempest (`@vesper-test/tempest` in `packages/vesper-tempest`) tests distributed protocols and storage engines without rewriting them into mock actor traits—combining symmetry-reduced state-space exploration, deterministic nemesis fault schedules, Wing–Gong–Lowe (WGL) linearizability, Elle transactional cycle detection, and in-memory `NightmareFs` storage fault injection.

<!-- technical-detail -->

`Vesper Tempest` (`@vesper-test/tempest`) bridges single-process property and DPOR testing in Crucible (`Chapter 22`), deterministic multi-node replay in `crates/vesper-sim-session` (`Section 15.6`), and local Lean 4.35 proofs (`Chapter 9`). In the repository, `packages/vesper-tempest` implements bounded state-space exploration (`src/explore.ves`), Tarjan SCC fair-lasso cycle detection (`src/graph.ves`), 40-byte wire history encoding and error classification (`src/history.ves`), Wing–Gong–Lowe linearizability (`src/linear.ves`), Elle append-list cycle detection (`src/elle.ves`), deterministic fault plans (`src/nemesis.ves`), and the in-memory `NightmareFs` storage fault model (`src/nightmare.ves`). Automatic lexical handler capture, live Maelstrom JSON-stdio cluster transport, and `vesper tempest` CLI wrappers remain design proposals (`content.typ` Chapter 25).

| Capability | Stateright (`0.31.0`) | Jepsen (`0.3.15`) + Elle | Crucible + `sim-session` | Vesper Tempest (`@vesper-test/tempest`) |
| --- | --- | --- | --- | --- |
| Code Under Test | Bespoke `Cow<State>` `Actor` | Opaque OS procs over SSH/`iptables` | Single-node `SimFiber` or static JSON | Unmodified `.ves` via lexical handlers (design) + pure transition API |
| Search & Reduction | BFS/DFS + `Representative` | Seeded PRNG (`jepsen.random`) | Sleep-set DPOR + `ChoiceTape` | BFS/DFS + `[Sym-Canon]` symmetry + `ChoiceTape` |
| Cyclic Liveness | Incomplete on cycle-closing edges | Timeout heuristics only | Virtual-time / fuel cap | Tarjan SCC fair-lasso `prefix ++ cycle` witness |
| Crash & Error Typing | Manual `Storage` reload | Untyped `:fail` vs `:info` convention | `process-epochs-v1` + `TailDamage` | Compile-time `OutcomeClass` (`DefiniteFail` vs `IndeterminateInfo`) |
| Consistency Oracles | `LinearizabilityTester` | Knossos WGL + Elle Adya `DSG` | Point assertions | Memoized WGL (`linear.ves`) + Elle `DSG` (`elle.ves`) |
| Storage Faults | None | Path-keyed FUSE `LazyFS` | Two-file `SimDevice` | Inode-keyed `NightmareFs` (`fsyncgate`, torn sectors, 3-point cuts) |

## 25.1 Choose a check

Choose state-space exploration (`explore`) to exhaustively search small replica clusters for safety and fair-lasso liveness counterexamples, or history checking (`linear` and `elle`) to validate client operation logs recorded under seeded network partitions, clock strobes, and torn WAL writes.

<!-- technical-detail -->

Tempest separates verification into three execution tiers sharing one history and invariant vocabulary:

1. `StateSpace` (`packages/vesper-tempest/src/explore.ves` and `src/graph.ves`): explores bounded transition graphs via BFS/DFS up to `max_states` / `max_depth` (returning `UnknownLimit` when cut off), checks `Always` safety invariants and `Sometimes` reachability witnesses, and runs Tarjan strongly connected component (SCC) decomposition under weak fairness classes to report minimal `prefix ++ lasso_cycle` counterexamples when continuously enabled actions fail to satisfy `EventuallyFair`.
2. `SimChaos` (`src/nemesis.ves`, `src/linear.ves`, `src/elle.ves`): drives pure functional workload and fault generators from Crucible's 64-bit `ChoiceTape`, validating recorded operation histories against sequential specifications (WGL) or transactional dependency graphs (Elle `PL-1`..`PL-SS` / `StrictSerializable`).
3. `Maelstrom` (proposed): binds compiled `//:vesper_shipped` binaries to Maelstrom's JSON-stdio wire protocol (`init`/`init_ok`, `msg_id`, `in_reply_to`) for black-box cluster testing.

## 25.2 Explore canonical states and classify errors

Supplying a symmetry canonicalizer collapses states that differ only by permuting interchangeable replica or client IDs. At the client boundary, every error variant must classify as `DefiniteFail` (provably uncommitted) or `IndeterminateInfo` (timeout or crash that may still take effect).

<!-- technical-detail -->

Symmetry reduction (`[Sym-Canon]`) quotients homogeneous `NodeId` and `ClientId` permutations by sorting replica states lexicographically and assigning dense canonical IDs before hashing state fingerprints; soundness requires transition logic not to branch on raw numeric node order outside the declared rewrite algebra. At the client boundary, misclassifying an uncertain RPC timeout or mid-commit disconnect as a definite abort hides split-brain writes, so `[T-OutcomeClass]` partitions errors into `DefiniteFail` (zero state effect; client ID reusable) and `IndeterminateInfo` (operation interval stays open; logical client ID retired) serialized in a padding-free 40-byte `TempestOpWireRecord`:

~~~rule [Sym-Canon]
pi* = argmin_(pi in S_N x S_C) lex_encode(pi . W)    forall a in enabled(W), pi . step(W, a) = step(pi . W, pi . a)
---
canon(W) = pi* . W    fingerprint(W) = blake3_64(canon(W))
~~~

~~~rule [T-OutcomeClass]
Impl(Err, OutcomeClass)    forall c_i in variants(Err), class(c_i) in {DefiniteFail, IndeterminateInfo}    ReachableTransportTimeout(e_inv, c_k) => class(c_k) = IndeterminateInfo
---
Delta ; Sigma ; Phi |- classify_op(e_inv) : HistoryEvent[Req, Resp] sound
~~~

~~~vesper
// 40-byte padding-free history record (packages/vesper-tempest/src/history.ves & content.typ §25.2)
wire struct TempestOpWireRecord {
    op_index: u64le,
    virtual_time_ns: u64le,
    logical_process: u32le,
    op_kind_tag: u8,
    event_phase_tag: u8,   // 0 = Invoke, 1 = Ok, 2 = Fail (definite), 3 = Info (indeterminate)
    error_code: u16le,
    target_key_hash: u64le,
    payload_digest: u64le,
}

copy enum OutcomeKind {
    DefiniteFail(u16),
    IndeterminateInfo(u16),
}
~~~

## 25.3 Exercise partition and recovery schedules

Tempest composes rotating network grudge topologies (`Bisect`, `Bridge`, `MajoritiesRing`), clock skews, and torn writes with mandatory `HealAndQuiesce` phases so recovery bugs surface alongside split-brain safety violations.

<!-- technical-detail -->

In `content.typ` §25.3, a two-tier `test { ... }` showcase verifies a replicated Chorus Raft + Quarry MVCC cluster: Tier 1 runs symmetry-reduced BFS (`MAX_BFS_DEPTH = 24`) with incremental WGL `cas_register` checking, catching an unsafe `ack_before_wal_flush` optimization in five steps while verifying `failover_commits_in_term_2` (`Sometimes`) and `healed_quorum_elects_leader` (`EventuallyFair`); Tier 2 runs 256 `SimChaos` schedules combining staggered `ElleListAppendGen` transactions with a `MajoritiesRing` nemesis (5-node overlapping majority rings, 250 ms clock strobes, and 64-byte torn WAL tails) followed by `HealAndQuiesce` and `ElleChecker::list_append(ConsistencyModel::StrictSerializable)` plus `ObligationLedger` leak checks.

## 25.4 Read the proof assumptions

Two mechanized proof schemas underpin Tempest's reductions: equivariant canonicalization preserves every reachable safety violation in the quotient graph, and any cycle in an Adya Direct Serialization Graph (`DSG`) refutes Strict Serializability.

<!-- technical-detail -->

The Lean 4.35 proof sketches in `content.typ` §25.4 isolate the core mathematical obligations behind symmetry reduction and Elle cycle detection (connecting inferred graph edges to concrete execution requires separate model-specific arguments):

~~~lean
-- illustrative/TempestConsistency.lean (symmetry-quotient violation preservation & Elle DSG acyclicity)
theorem symmetry_quotient_preserves_violation
    {State Perm : Type} (act : Perm → State → State) (canonPerm : State → Perm)
    (safe : State → Prop) (h_inv : ∀ p s, safe (act p s) ↔ safe s)
    (s_bad : State) (h_viol : ¬ safe s_bad) :
    ¬ safe (act (canonPerm s_bad) s_bad) := by
  intro h_canon_safe
  exact h_viol ((h_inv (canonPerm s_bad) s_bad).mp h_canon_safe)

inductive DsgReach (edge : Nat → Nat → Prop) : Nat → Nat → Prop where
  | single {u v : Nat} : edge u v → DsgReach edge u v
  | step   {u w v : Nat} : edge u w → DsgReach edge w v → DsgReach edge u v

theorem strict_serializable_implies_acyclic_dsg
    (edge : Nat → Nat → Prop) (rank : Nat → Nat)
    (h_order : ∀ u v, edge u v → rank u < rank v) (t : Nat) :
    ¬ DsgReach edge t t := by
  intro h_cycle
  exact Nat.lt_irrefl (rank t) (dsg_reach_strictly_monotone edge rank h_order h_cycle)
~~~

## 25.5 Run the Vesper checkers

Import `@vesper-test/tempest::{explore, history, linear, elle, nemesis, nightmare}` directly in Vesper test suites and run `vesper test packages/vesper-tempest` from the repository root to execute the native checkers.

<!-- technical-detail -->

`packages/vesper-tempest` (`@vesper-test/tempest`, `capability_ceiling = ["Fail", "Alloc"]`) ships eight pure-Vesper modules (`lib.ves`, `explore.ves`, `graph.ves`, `history.ves`, `linear.ves`, `elle.ves`, `nemesis.ves`, `nightmare.ves`). Callers pass pure sequential specifications or append-list transaction logs directly:

~~~vesper
use @vesper-test/tempest::linear::{Completion, Operation, LinearVerdict, check};

fn main() -> u64 {
    let mut operations = ChunkSeq::new[Operation[u64, u64]]();
    operations.push(Operation { invoke_ns: 1, op: 0, completion: Completion::Ok(2, 42) });
    let read = |state: u64, ignored: u64| -> (u64, u64) { (state, state) };
    match check(in operations.as_slice(), 42, read, 100) {
        LinearVerdict::Linearizable => 42,
        _ => 0,
    }
}
~~~

## 25.6 Reproduce storage failures in Nightmare Mode

`NightmareFs` (`packages/vesper-tempest/src/nightmare.ves`) models POSIX page-cache and NVMe failure modes that `SIGKILL` tests miss—including Linux `fsyncgate` clean-but-unpersisted pages across warm restarts and evictions, out-of-order 512-byte sector writes, operation-correlated power cuts, and linear `DirtyInodeLease` sync poisoning.

<!-- technical-detail -->

Conventional `SIGKILL` tests leave the host kernel page cache intact, hiding missing `fsync` barriers and Linux `clear_page_dirty_for_io` (`fsyncgate`) bugs where a failed `fsync` marks a dirty page clean in RAM—allowing a warm-restarted database (such as the `etcd`/`bbolt` compound failure) to read uncommitted meta-pages until later memory eviction or power loss reverts the page to stale disk bytes. `NightmareFs` (`packages/vesper-tempest/src/nightmare.ves`) models an inode-addressed directory with separate visible and durable entries, 4 KiB pages, and four fault classes:

| Fault Class | `NightmareFs` Mechanism (`nightmare.ves`) | Storage Bug Class Exposed |
| --- | --- | --- |
| 1. `fsyncgate` & Eviction | `KeepClean` leaves `EIO`-failed pages `PoisonedClean` in cache until eviction or power cut | False-success `fsync` retries; warm-restart meta-page bleed (`bbolt` / PostgreSQL) |
| 2. Parked Sector I/O | `ParkedWrite` applies caller-chosen 512-byte sectors out of order until deadline | Missing `PagePin` latches and `old_prefix ++ new_suffix` torn-read races |
| 3. 3-Point Power Cuts | `PreApply`, `MidApply` (selected sectors + torn prefix), and `PostApplyPreReturn` cuts | Torn WAL/B-tree headers, unsynced `rename` loss, and replay non-idempotency |
| 4. `ENOSPC` Quotas | Deterministic page and inode quotas (reclaimed only after open fd + link counts hit 0) | Compaction deadlocks allocating manifest/WAL frames at 100% occupancy |

To eliminate naive `fsync(&file)` retry bugs statically, `[T-SyncPoison]` consumes each linear `DirtyInodeLease[id]` on `fsync` and returns `Err(PoisonedInodeToken[id])` on `EIO`, forcing callers to quarantine and reopen the inode (`E0302` if ignored):

~~~rule [T-SyncPoison]
Delta ; Sigma ; Phi ; Gamma |- d : DirtyInodeLease[id] @ (1, linear) | empty    quarantine(sink PoisonedInodeToken[id]) : RecoveryEpoch
---
Delta ; Sigma ; Phi ; Gamma |- Storage::fsync(sink d) : Result[SyncedInodeLease[id], PoisonedInodeToken[id]] @ (1, linear) | {Storage}
~~~

# 26 Plan integration and black-box tests with Anvil

Vesper Anvil (`@vesper-std/test`, `@vesper/test-runner`, `packages/vesper-anvil`, and `crates/vesper-test`) unifies in-module unit, property, simulation, budget, and expected-error checks with isolated `tests/*.ves` public-API consumers, linear black-box subprocess harnesses, and digest-pinned OCI container pods in CI.

<!-- technical-detail -->

`Vesper Anvil` connects inline `test { ... }` blocks (`@vesper/test-runner` flip-gated in `//:vesper_shipped` and `crates/vesper-test`) with external consumer suites (`tests/*.ves`), black-box CLI subprocesses, and digest-pinned container topologies (`packages/vesper-anvil`, comprising 55 `.ves` modules across `src/`, `blackbox/`, `artifacts/`, `cache/`, `containers/`, `oci-layout/`, and `runner/`). Live CI workflows run Anvil pods across Apache Kafka KRaft (`crates/vesper-flux/vesper/tests/kafka-anvil`), Mesa Lavapipe Vulkan (`crates/vesper-ignis-vulkan/vesper/anvil`), and headless Xvfb GTK 4 (`crates/vesper-aura-gtk/vesper/anvil`).

## 26.1 Choose a source test tier

Anvil classifies tests into five in-module `@test` tiers (unit, property, `SimPulse` simulation, stack/cycle/zero-alloc budget gates, and `expect_error` negative checks) plus two external `tests/*.ves` scopes (public-API consumer suites and black-box/container integration).

<!-- technical-detail -->

Anvil dispatches five in-module `@test` signature tiers plus two external integration scopes (`content.typ` §26.1):

| Tier / Scope | Trigger & Location | Execution Substrate | Enforced Invariants |
| --- | --- | --- | --- |
| 1. `Unit` | Nullary `test { ... }` in `src/**/*.ves` | Evaluator, Cranelift JIT, and native (`--engines all`) | `ObligationLedger` zero-leak check + verdict cache |
| 2. `Property` | `1+` params or `@case(...)` / `// @case` rows | Crucible `ChoiceTape` + shortlex shrinker | Replays pinned `@case` rows first; archives `.vchrono` on failure |
| 3. `SimPulse` | `eff` includes `Scope`, `Net`, `Storage`, `Clock` | Deterministic virtual clock + DPOR (`explore_dpor`) | Zero ambient OS sockets/timers; reproducible 64-bit seed |
| 4. `BudgetGate` | `ConstTime`, `Realtime`, `max_stack`, `zero_alloc`, `max_cycles` | Stage-5 WCSD stack bound, SSA taint, and `vesper-bench` PMU | Fails closed (`Unsupported` or error, never silent pass) |
| 5. `ExpectError` | `@test(expect_error = E0302, ...)` | Isolated in-memory `World` check (`< 1 ms`) | Verifies exact primary diagnostic code (`E0301` vs `E0302`) |
| 6. API Integration | `tests/*.ves` consumer compilation units | Compiled against `@scope/pkg` `pub` MIF exports | Enforces `E0112` visibility; isolates `[dev-dependencies]` |
| 7. Black-Box & OCI | `BlackBoxProc` and `[test-containers.*]` in `tests/` | Bubblewrap/`umoci` `linux_netns`, Podman, or Aether VM | Linear process/container reaping + `sha256` OCI manifest pins |

## 26.2 Keep production and test authority separate

Keeping `[dev-dependencies]`, `[test-sandbox]`, and `[test-containers]` (or `tests/Anvil.toml` overlays) separate from production manifests lets integration suites spawn processes, mount fixtures, and start containers without inflating the published library's `Loom.lock` capabilities or `mif:blake3` interface digest.

<!-- technical-detail -->

Testing a pure library (`capability_ceiling = ["Fail", "Alloc"]`) against golden files or child processes requires `Ffi[StdFs]` and `Ffi[StdProcess]` without polluting the library's published `Loom.lock` capabilities. Anvil plans from top-level `[dev-dependencies]`, `[test-sandbox]`, `[test-containers]`, and `[test-artifacts]` tables in `Loom.toml` (stripped from production manifests by the Loom decoder) or from `tests/Anvil.toml` overlays on seed compilers:

~~~toml
[package]
name = "@vesper-stream/flux-kafka"
version = "0.6.0"
edition = "2026"
capability_ceiling = ["Net", "Storage", "Clock", "Fail", "Alloc"]
forbid_unsafe_ffi = true

[dev-dependencies]
"@vesper-std/test" = { version = "^1.0.0", path = "../vesper-std/test", effects = ["Fail", "Alloc"] }
"@vesper-std/fs" = { version = "^1.0.0", path = "../vesper-std/fs", effects = ["Ffi[StdFs]", "Fail"] }
"@vesper-std/process" = { version = "^1.0.0", path = "../vesper-std/process", effects = ["Ffi[StdProcess]"] }

[test-sandbox]
test_capability_ceiling = ["Net", "Storage", "Clock", "Scope", "Fail", "Alloc", "Ffi[StdFs]", "Ffi[StdProcess]", "TestEnv", "Container"]
scratch_quota_mib = 512
network_policy = "hermetic_netns"
ci_missing_service = "fail_closed"
~~~

~~~rule [T-LoomTestSplit]
eff_closure(P.src, D_lib) <= Sigma_lib    eff_closure(P.tests, D_lib U D_dev) <= Sigma_test
---
LoomLockCap(P) = eff_closure(P.src, D_lib)    MifDigest(P) _|_ (D_dev, Sigma_test)
~~~

~~~rule [T-IntSuite]
M_pub = pub_exports(P.src/lib.ves)    forall p in imports(T_k, P), p in M_pub    M_pub ; D_lib U D_dev ; Sigma_test |- T_k ok
---
P |- tests/T_k.ves : IntegrationBinary | Sigma_test
~~~

## 26.3 Compare bounded subprocess output

`@vesper-test/blackbox` runs compiled binaries (`bin_artifact("vesper")` or `[test-artifacts]`) inside scrubbed `ScratchDir` sandboxes with bounded stdio capture, CRLF/path-normalized golden diffs, and `linear` `BlackBoxProc` leases for interactive JSON-RPC/LSP daemons.

<!-- technical-detail -->

`packages/vesper-anvil/blackbox` and `packages/vesper-anvil/artifacts` replace brittle shell and Rust `tests/*.rs` CLI scripts with hermetic, bounded Vesper APIs:

- Binary resolution (`@vesper-test/anvil-artifacts`): `bin_artifact(in "vesper")` (reserved for the active compiler) and `[test-artifacts]` entries in `tests/Anvil.toml` (exported as `ANVIL_ARTIFACT_<name>`) resolve canonical binary paths and hash executables with `BLAKE3` into `SuiteIdentity.binary_artifact`.
- Managed scratch workspaces (`@vesper-test/blackbox::scratch`): `with_scratch` allocates a private directory under a writable parent (honoring `scratch_quota_mib` `tmpfs` mounts on Linux), scrubs ambient environment variables (`TMPDIR` pointed locally), normalizes CRLF and `$SCRATCH` prefixes in `GoldenSpec`, rejects truncated streams, and removes the directory on normal or I/O-error exit.
- Linear interactive child leases (`BlackBoxProc`): `start_piped` spawns a child process with bounded stdout/stderr rings, `write_frame` / `read_frame_timeout` for JSON-RPC/LSP `Content-Length` framing, and `write_bytes` / `read_bytes_timeout` for raw wire protocols. Callers must consume the linear lease via `finish` or `stop` (which kills and reaps the process group on timeout).

~~~toml
[test-artifacts]
formatter = "target/test-tools/formatter"
~~~

## 26.4 Plan container resources and CI gates

Container suites pin immutable `sha256` OCI image manifests, positive memory budgets, and TCP readiness probes across unprivileged Linux namespace pods (`umoci` + `Bubblewrap`), rootless Podman sockets, and planned Aether snapshot microVMs—backing CI lanes for Apache Kafka KRaft, Vulkan Lavapipe, and headless GTK 4.

<!-- technical-detail -->

Anvil supports three container backends behind `[test-containers.<name>]` declarations requiring immutable `sha256` OCI digests, positive `memory_limit_mib` budgets, and explicit `readiness_probe` gates (`tcp_banner` on distinct `expose_ports` exposed as `ANVIL_<service>_<port>_PORT`, or `healthcheck`):

1. `linux_netns` (CI default, `packages/vesper-anvil/oci-layout` + `runner/pod`): `@vesper-test/anvil-oci-layout::verify_image` verifies local `ANVIL_OCI_LAYOUT` manifests, configs, and chunked `blobs/sha256` layers; rootless `umoci` unpacks layers/whiteouts inside private staging; and `Bubblewrap` (`bwrap`) + `runner/netns` launch pods inside single-UID user, PID, mount, and loopback-only network namespaces with read-only roots, `NoNewPrivs`, empty Linux capability sets, optional delegated cgroup v2 `memory_limit_mib` / `cpu_millicores` (`ANVIL_CGROUP_ROOT`), and reverse-order teardown (`per_suite_isolated_topic` or `per_test_fresh`).
2. `aether_microvm` (planned snapshot-fork tier): accepted by the Anvil planner (`aether_snapshot_fork`) to clone pre-booted microVM snapshots in `< 1 ms` via KVM `UFFDIO_CONTINUE`; runtime execution falls back to `linux_netns` when listed until the snapshot provider lands.
3. `oci_socket` (workstation fallback): verifies `manifest_file` `sha256` pins before invoking rootless Podman (`ANVIL_PODMAN`), publishes ephemeral loopback ports, and pairs with `packages/vesper-anvil/containers/watchdog` to reap leaked containers and volumes on `SIGKILL`.

Live CI interop lanes built on Anvil run post-merge-gate via `aspect ci interop-affected`: `aspect ci test-kafka-anvil-oci` (digest-pinned Temurin + Kafka KRaft SASL/TLS producer-epoch fencing and 128 read-committed records), `aspect ci test-vulkan-anvil` (Mesa Lavapipe CPU Vulkan buffer fill + Khronos validation), and `xvfb-run -a aspect ci test-gtk-anvil` (GTK 4 accessible checkbox activation + Cairo pixel verification). Nullary fresh tests also support `@test(timeout_ms = N)` (up to `120000` ms), `@test(max_stack = N)` verified against HIR native stack bounds, and scalar `vesper_bench` gates (`zero_alloc = true`, `max_cycles = N` across four unmultiplexed single-call windows).

## 26.5 Read the proof scope

Anvil's formal safety model isolates two properties: published `Loom.lock` capability sets are invariant under arbitrary `[dev-dependencies]` and `test_capability_ceiling` grants, and linear `BlackBoxProc` / `ContainerLease` lifecycles leave zero running orphans across normal and abort exits.

<!-- technical-detail -->

The Lean 4.35 safety model in `content.typ` §26.5 proves capability non-amplification (`publishedEffectiveCaps` ignores `devDepsCaps` and `testCeiling` by `rfl`) and lease termination (`finishLease` never remains `.running` across normal or abort exits):

~~~lean
-- illustrative/AnvilIntegrationSafety.lean
def publishedEffectiveCaps (m : PackageManifest) : List Nat :=
  m.libDepsCaps.filter (fun c => m.libCeiling.contains c)

theorem dev_sandbox_preserves_published_capabilities
    (m : PackageManifest) (extraDevDeps extraTestCaps : List Nat) :
    publishedEffectiveCaps
      { m with devDepsCaps := m.devDepsCaps ++ extraDevDeps
             , testCeiling := m.testCeiling ++ extraTestCaps }
    = publishedEffectiveCaps m := rfl

theorem linear_lease_leaves_zero_running_orphans (aborted : Bool) :
    finishLease aborted ≠ .running := by
  cases aborted <;> decide
~~~

## 26.6 Run the Vesper packages

Build and run the native planner and runner packages (`packages/vesper-anvil`) via `vesper anvil` or `aspect ci {plan,prewarm,test,reclaim}-integration` with `--since` dependency filtering, memory-balanced `--shard INDEX/COUNT`, `--engines all` differential parity, `--mutate` gates, and hermetic verdict caching.

<!-- technical-detail -->

Build and exercise the native Vesper Anvil packages directly from the checkout:

~~~sh
vesper test packages/vesper-anvil
vesper test packages/vesper-anvil/blackbox
vesper build packages/vesper-anvil/runner -o target/vesper-anvil
vesper anvil --plan PROJECT
aspect ci prewarm-integration -- PROJECT...
aspect ci test-integration -- --since origin/main --shard 1/4 --junit-dir /tmp/junit PROJECT...
aspect ci reclaim-integration -- PROJECT...
~~~

Key orchestration, isolation, and caching controls implemented across `packages/vesper-anvil`:

- Memory admission and Bazel scheduling: `--plan` sums the 256 MiB harness reserve, service `memory_limit_mib` budgets, and `scratch_quota_mib` (capped against `ANVIL_MEMORY_BUDGET_MIB`, default 18 GiB in Aspect), emitting Bazel `resources:memory` tags consumed when `--bazel` schedules concurrent tests (`ANVIL_BEP_FILE`, `ANVIL_BEP_LABEL`, and `ANVIL_BEP_INVOCATION_ID` write Build Event Protocol JSON streams).
- Affected selection, sharding, engines, and mutation: `--since REF` traces local `Loom.toml` and `tests/Anvil.toml` dependency graphs (ignoring root `Cargo.lock`-only edits); `--shard INDEX/COUNT` bin-packs larger memory plans first; `--engines all` checks evaluator, JIT, and x86_64/AArch64 object parity; and `--mutate` (`--mutate-dependency`, `--mutant-offset`, `--max-mutants`) runs bounded mutation gates.
- Hardware probes, Bubblewrap overlays, and verdict caching: `[test-sandbox]` supports `require_kvm = true`, `require_pmu = true`, and `hardware_pmu = true` (honoring `ci_missing_service = "skip_local"` locally while failing closed under `ROLE=CI` or `--require-all-capabilities`), read-only `filesystem_read` Bubblewrap mounts with `ANVIL_TRACE_DIR` `.vchrono` failure archiving, and `@vesper-test/anvil-cache` (`ANVIL_VERDICT_CACHE`) reuse for deterministic `hermetic_netns` Linux suites confined to `["Alloc", "Fail"]`.

~~~vesper
use @vesper-test/anvil::{NetworkPolicy};
use @vesper-test/anvil::manifest::{plan_manifest};

fn main() -> u64 {
    let config = "[test-sandbox]
ci_missing_service = 'fail_closed'
";
    match plan_manifest(in config.as_bytes(), NetworkPolicy::HostLoopback, false) {
        Result::Ok(planned) => widen_u64(planned.resources.memory_mib()),
        Result::Err(_) => 0,
    }
}
~~~

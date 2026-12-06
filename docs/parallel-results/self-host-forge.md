# Self-hosting SH1 lane 14: the vesper-forge port, part 1

> The [manuscript](../manuscript/README.md) is the sole specification.
> Confirm live ownership on the issue board before acting.

Claim: #1157 (this PR is part 1, "Part of #1157"). Plan:
`docs/agent-prompts/self-host-sh1/14-forge.md`. Base: `main` at `62b4e34`
(lane 9, PR #1168, merged).

This lane starts the port of `vesper-forge` to Vesper. Part 1 ports the
hygiene core that every macro expansion goes through: the delimiter check,
the parser of the Forge lexical fragment and scope-set resolution, with the
registry's visibility and claim checks. Rust stays the default: the compiler
links the frozen Rust seed copy, the crate builds Rust unless its
`vesper-port` feature is on, and nothing Rust is deleted.

## What the crate is, and what the plan assumed

The lane prompt describes forge as "sugar expansion and macro expansion with
hygiene over the @vesper/ast tree". The crate does not touch the AST. It is
the compiler-independent hygiene and authority core that untrusted macro
output passes through:

| Module | Lines | What it does | Part 1 |
|---|---|---|---|
| `host.rs`, `identity.rs` | 790 | the `HygieneHost`: session-qualified scopes, expansions, splice handles, binders and symbols from checked counters; splice arenas; quotation expansion | stays Rust (host state); its delimiter check is ported |
| `syntax.rs` | 268 | parser of the lexical fragment (`let`, `handle .. with`, calls, blocks, paths) | **ported** |
| `resolve.rs`, `registry.rs` | 770 | scope-set binder and reference resolution, aliases, operation provenance, claim and visibility checks | **ported** |
| `lex.rs` | 66 | fixture lexer over Unicode `char` classes | stays Rust (gap 4) |
| `typed_quote.rs` | 1,927 | sealed typed `Expr` quotations over `vesper-syntax` tokens | stays Rust; its resolution runs on the port |
| `authority.rs` | 839 | transitive authority over the trusted graph | part 2 |
| `transport.rs`, `quote_transport.rs` | 462 | the flat sandbox transport | stays Rust (wasm host boundary) |

Sugar is not in forge: the parser desugars it (`for`, `continue`, `const`
uses, or-patterns), and lane 9 ported that lowering into `@vesper/ast`. So
"byte-identical expansions as canonical AST dumps" does not apply to this
crate. What part 1 makes byte-identical instead is the whole
`ResolvedFragment` (tokens, term, binders with their scope sets, references,
operations with their origin sets) or the exact `ForgeError`, plus the host
state after the call.

## What changed

The crate uses the seed pattern of `vesper-beacon` (Rust by default):

- `crates/vesper-forge/seed/` is the package `vesper-forge-seed` with the
  library name `vesper_forge`, built from the same `src/lib.rs` without a
  build script. The root package and `vesper-hybrid` (which mirrors the
  root's dependencies) depend on it by rename, with `default-features =
  false` as before; that switch is its own commit.
  `vesper-forge-runner`, outside the compiler's closure, keeps depending on
  `vesper-forge`.
- `vesper-forge` gains the features `vesper-port` and
  `vesper-port-divergent`. Its build script always depends on
  `vesper-port-harness` (so the seed-copy guard counts it as port-backed)
  and links the Vesper library `forge` only under `vesper-port`.
  `vesper_forge::IMPLEMENTATION` says which build is linked.
- `vesper/` is the Loom package `@vesper/forge` (1,768 lines):
  - `parse.ves`: `check_delimiters` and the fragment parser. It emits the
    term in post-order and lists every finished path in creation order.
  - `resolve.ves`: the `Resolver` (parameters, `let` scopes with the origin
    ranks of `Ctx`, aliases, maximal-candidate lookup with sorted ambiguous
    candidates, operation origins) and `visible_from` / `validate_claim`.
  - `lib.ves`: the entry points `fg_delimiters`, `fg_parse` and
    `fg_resolve` (export ABI v2: lent `u64` and `u8` slices in, one
    `ChunkSeq[u64]` out).
- `src/port.rs` (cfg `vesper_port`) adapts the host to the kernels. The host
  stays in Rust. The adapter flattens tokens, origins, parameters and the
  term into word tables, and keeps a per-host table of the globals, their
  definitions and the registry's packages, rebuilt only when a global is
  declared. After each kernel call it replays on the host the identities
  the kernel minted, in Rust's order: the joined path symbols the parser
  interns (also those before a parse error), then the scopes and binders the
  resolver minted (also those before an error). So both builds leave the
  host in the same state, on success and on every error, including
  `IdentityExhausted` at any counter.
- `HygieneHost::resolve`, `resolve_preparsed_with_parameters` (which the
  typed quotation host uses) and `check_delimiters` forward to the port
  under `cfg(vesper_port)`; the Rust bodies stay for the seed.

The port keeps Rust's error order: the kernels stop at the first failure
Rust would raise and report it with the same fields. Delimiter failures in
the resolver are reported after the expansion ancestors are collected, which
cannot fail on validated tokens, so the order is unchanged.

## Tests

| Test | What | Result |
|---|---|---|
| the crate's 7 test files (65 tests) | `authority`, `hygiene`, `sandbox_execution`, `transport`, `typed_quote`, `typed_tuple`, `typed_function_parameters` | pass on the Rust build, the seed and `vesper-port` |
| `tests/fragment.rs` (new, both builds) | reserved words, delimiter matching and nesting, a resolved fragment's operations | pass on all three |
| `tests/port_differential.rs` | the random corpus (`tests/corpus`): callers, up to two nested expansions with splices (also inside paths and binders), claims with right and wrong printed names, duplicate globals, mutated texts, and hosts with tight identity and nesting limits. The port and the seed must give the same `{:#?}` result and the same next scope and next symbol afterwards. | 4,000 cases in CI, 0 differences; 100,000 locally, 0 differences |
| `tests/port_memory.rs` | the Vesper runtime's live allocations after 6,000 corpus cases | unchanged |

The corpus reaches success and every error the kernels raise. Over 100,000
cases: `Ok` 13,723, `Unbound` 40,225, `Parse` 20,604, `QuoteLimit` 7,616,
`UnbalancedDelimiters` 6,912, `WrongDefinitionKind` 6,005, `Ambiguous`
2,393, `MixedPath` 985, `PrintedNameMismatch` 665, `NotADependency` 251,
`IdentityExhausted` 192, `PreResolvedBinder` 164, `ExpectedGlobal` 141,
`PrivateDefinition` 124. The test fails if a run misses one of the main
classes. It found one real difference while it was written: the adapter
returned a parser depth error before interning the paths finished before
it, which leaves the host one symbol behind Rust.

Divergence checks (`port/test-port.sh`, `EDITS` in `build.rs`, the same
edits as the Bazel `forge_vesper_divergent_*` objects), one per ported area:

| Area | Edit | Caught by |
|---|---|---|
| delimiters | a closing delimiter closes any opener | `fragment::delimiters_must_match_and_nest` |
| parse | `with` is no longer reserved | `fragment::reserved_words_are_not_identifiers` |
| resolve | a binding scope covers tokens newer than its binder | `hygiene::same_package_caller_locals_cannot_capture_macro_globals` |
| registry | package-private definitions are visible to dependents | `hygiene::forged_def_id_claims_are_rejected` |

The differential test fails on all of them except `parse` (the corpus does
not bind `with`).

## Numbers

`scripts/bench.sh` runs `examples/abba.rs`: vesper-bench ABBA, 30 pairs,
the Rust seed as A and the port as B in one binary, on a 4-core x86-64 cloud
machine, release build. Each operation resolves fresh copies of the same
tokens on one host. Instructions are callgrind's, for 5 batches (a 6-batch
run minus a 1-batch run, so setup is not counted).

| Workload | Tokens | Rust | Vesper | Wall | Instructions |
|---|---|---|---|---|---|
| `chain`: one caller fragment, 40 blocks of 25 nested `let`s | 8,402 | 4.84 ms | 4.83 ms | **0.99x** | 1.13x |
| `macro`: one expansion, a 220-token quotation with `let`s, `handle`s and splices, in a caller | 287 | 59.1 us | 64.8 us | **1.10x** | 1.17x |
| `corpus`: 2,000 resolving corpus cases, 8.6 tokens each | 17,120 | 3.91 ms | 7.47 ms | **1.85x** | 1.64x |

Before the adapter kept the host table and the kernels stopped allocating
per path and per output list, `corpus` was 2.92x and `chain` 0.96x.

Where the `corpus` instructions go (Vesper build, 5 batches, 239.7M Ir;
Rust 146.1M): the two kernels take 75.2M (`fg_resolve` 44.3M, `fg_parse`
30.9M), the adapters 85.3M (building the word tables, copying token texts,
decoding the term and the records), and host work both builds do (token
validation twice per call, collecting expansions, building the result's
names) the rest. The kernels' share is close to what the Rust parser and
resolver cost, so the gap on small fragments is marshaling, which part 2
can remove (see "What is left").

Rust stays the default under the owner's parity rule.

## Stage 1 guard

No file under `src/verified_codegen/**`, `src/ir.rs`, `ir_opt`, `lean/**`,
`bootstrap/**` or `packages/vesper-compiler/**` changed. The
`bootstrap-stage1` workflow run on this branch (`bootstrap/run.sh stage1
--reproduce --outcome`) is linked from the PR, and its verified artifact
digests equal `bootstrap/stage1.lock`.

## Changes outside the lane's paths

- `Cargo.toml`, `Cargo.lock`: the seed joins the workspace, and the root
  depends on it by rename (root patch rule, its own commit).
- `crates/vesper-hybrid/Cargo.toml`: the same rename, since the hybrid build
  mirrors the root's dependencies (as lanes 1 and 11 did).
- `scripts/test-port-harness.sh`: the port's line in Linux shard 7.
- `tests/fixtures/self_host/driver.rs`: the Stage 1 self-host corpus skips
  `crates/vesper-forge/vesper`, which uses `use` (#880), like every port.

## Compiler gaps

1. **`effect` cannot name a local.** `let effect = 1;` fails with E0002
   "expected pattern" and then "expected expression" at each use, which does
   not say that `effect` is reserved. Repro:

   ```text
   fn f() -> u64 {
       let effect = 1;
       effect
   }
   ```

2. **No borrowed views in structs.** A struct cannot hold the kernel's
   borrowed input slices (`copy struct View { w: Slice[u64] }` built from an
   `in s: Slice[u64]` parameter fails with E0305 "cannot move 's' through a
   borrowed parameter"), so `resolve.ves` threads four slices (`w`, `text`,
   `g`, `gt`) through every function. Repro:

   ```text
   copy struct View {
       w: Slice[u64]
   }

   pub fn f(in s: Slice[u64]) -> u64 {
       let v = View {
           w: s
       };
       0
   }
   ```

3. **Empty sequences still allocate** (known since #1005): the resolver's
   state has ten scratch sequences, so every call pays ten `malloc`s before
   it does any work, which shows on 8-token fragments.

4. **No Unicode character classes.** `lex.rs` classifies `char`s with
   `is_alphabetic`, `is_alphanumeric` and `is_whitespace`; Vesper has ASCII
   byte classes only (#987), so the fixture lexer stays Rust.

5. **No resident host state across calls without a handle ABI for reads.**
   The symbol table and the host's tables live in Rust; each call copies the
   token texts it needs. Export ABI v2 handles could own them in Vesper, but
   the host also needs `&str` views of every symbol (`HygieneHost::text`),
   which a handle's view gives only per field, not per symbol range.

## Part 2: `authority` (`#1772`)

Ported `AuthorityGraph::requirements` (`crates/vesper-forge/src/authority.rs`) into `crates/vesper-forge/vesper/src/authority.ves` (`fg_requirements`), wired via `crates/vesper-forge/src/port.rs` under `#[cfg(vesper_port)]`, and blessed `crates/vesper-forge/port/binding.rs`.

- All `vesper-forge` (`vesper_port`) and `vesper-forge-seed` (Rust default) tests pass (`tests/authority.rs` 14/14, `tests/port_differential.rs` 2/2, `tests/hygiene.rs` 17/17, `tests/typed_quote.rs` 10/10, `tests/typed_tuple.rs` 10/10, `tests/typed_function_parameters.rs` 8/8, `tests/transport.rs` 4/4, `tests/fragment.rs` 3/3, `tests/sandbox_execution.rs` 2/2).

## What is left

- Marshaling cuts for `fg_parse`/`fg_resolve`: one call for parse and resolve when every path is a single token, and a Vesper-side mirror of the symbol table appended on `intern`.
- The quotation expansion of `host.rs` (`expand_items`, splice lookup) is host state; it can move once the host's arenas do.
- `typed_quote.rs` parses with `vesper-syntax`'s lexer, so it moves with the parser swap (lane 12) rather than here.
- `src/forge_frontend` (the `vesper forge` command) is compiler code in `src/` and belongs to SH2, not to this crate's lane.

## Part 3: the sugar surface profile in `@vesper/front` (Claude takeover)

The Claude project thread "Port forge macro expansion to Vesper" took this
lane over on 2026-11-25 (the Antigravity and Codex agents are paused). The
plan for the rest of the lane is on #1157: the compiler reaches
`forge_frontend` through `parse_compiler_input`, whose fallback runs
`vesper_syntax::sugar_expand`, and that parses every round in the surface
profile (`parser::parse_expansion_scopes`). `@vesper/front` had no surface
profile, so it comes first.

What changed:

- `packages/vesper-front`: the surface profile of the Rust parser, behind
  the new entry `parse_surface_tables(source, limits, counts)` (the byte
  limit and `include_tests` in `limits`, the token and diagnostic limits in
  `counts`):
  - `lex.ves`: `lex_sugar_with_limits`, where a lone backtick is a
    `Backtick` token (kind 81) instead of an invalid one.
  - `parse.ves`, section "Surface profile": sugar declarations
    (`parser/sugar_decl.rs`: annotations, sorts, `infix` sorts with quoted
    operators, `emits` rows, rules, holes, sequence holes and
    repetitions with separators), sugar phrases at item, statement and
    expression starts with heads, bracketed head words, continuations and
    `ghost` (`parser/sugar_phrase.rs`), pattern phrases, pipelines with
    `_` placeholders, dotted operators and tagged literals
    (`parser/sugar_ops.rs`), and expression macro declarations and calls
    (`parser/surface_macro.rs`), plus `test` blocks parsed as items when
    `include_tests` is set.
  - The core parser's hooks all check `p.surface` first. Two changes touch
    the batch profile, both without changing what it parses: binary
    operator levels are now the Rust parser's (twice the old numbers, which
    leaves level 3 for the pipelines), and call arguments, tuple and array
    elements and index bounds go through `dexpr` (`delimited_expr`), which
    differs from `expr` only in the surface profile.
- `crates/vesper-syntax/src/parser.rs`: a `#[doc(hidden)]` test hook,
  `parse_surface_cst`, which is `parse_expansion_scopes` without the
  expression macro validation (`macro_source::validate_surface`, which is
  part 6). It does not change behaviour.
- `tests/self_host_front_v2.rs`: four surface differentials (CST rows and
  diagnostics) and an ignored speed test.

Nothing calls the surface profile yet. Part 4 (sugar expansion in Vesper)
is its first user.

Tests (release, this 4-core cloud machine):

| Test | Sources | Result |
|---|---|---|
| `surface_profile_matches_on_the_sugar_corpus` | 103 hand-written surface cases plus the string literals of the sugar, macro and recovery test suites, `sugar_expand`, `macro_source`, `forge_frontend/sugar.rs`, `packages/sugar.rs` and the forge, fmt and package CLI tests; each with and without test blocks. Every surface node kind occurs. | 0 differences |
| `surface_profile_matches_on_repository_sources` | every repository `.ves` file | 0 differences |
| `surface_profile_matches_on_the_fuzzed_corpus` | 40,000 rounds (`VESPER_FRONT_FUZZ=40000`; CI runs 3,000) of edited sugar sources and surface token soup | 0 differences |
| `surface_profile_matches_under_explicit_limits` | byte, token, diagnostic and depth limits | 0 differences |
| the 13 existing front end v2 differentials | the batch and editor profiles | pass, unchanged |

Speed (`surface_profile_speed`, ignored; release, `-C target-cpu=native`,
20 alternating rounds over 1,484 sources: the repository `.ves` files and
the hand-written cases): the Vesper tables take **0.35x** the time of the
Rust surface parse and its rows (median; range 0.30x to 0.48x).

A divergence check (changing one surface diagnostic's message) fails
`surface_profile_matches_on_the_sugar_corpus` at the case that reaches it.

## Part 4a: the sugar rule matcher (`@vesper/sugar`)

`packages/vesper-sugar` is the new home of the sugar expansion in Vesper
(`crates/vesper-syntax/src/sugar_expand*`, about 3,800 lines of Rust).
Part 4a ports its rule matcher, `sugar_expand/matcher.rs`
(`match_rule`, `captures_tail`), to `src/matcher.ves`:

- the pattern compiler (literals with their adjacency, typed holes,
  sequence holes, block tails and nested `$( ... ) sep* / +`
  repetitions, with every refusal message),
- the backtracking matcher (states on an explicit stack whose frames
  live in one pool, an event log of values and repetition extents), and
- typed hole validation, which reparses each candidate fragment with
  the surface profile (`@vesper/front`'s new `surface_fragment_status`,
  Rust's `parse_sugar_fragment`).

Work accounting follows Rust exactly: every `spend` happens at the
same point for the same amount, so the remaining budget and the work
limit refusal agree as well as the captures.

Other changes:

- `@vesper/front`: `surface_fragment_status`, `lex_sugar_raw_with_limits`
  (the sugar lexer without symbols) and `core_operator_kind`. Short
  sources start with a 32-slot interner instead of 256; symbol ids do
  not change.
- `crates/vesper-syntax/src/sugar_expand.rs`: a `#[doc(hidden)]` test
  hook, `match_rule_words`, that encodes `match_rule`'s result the way
  the Vesper entry does. It does not change behaviour.
- `tests/self_host_sugar.rs`: the differential.

Tests (release, this 4-core cloud machine):

| Test | Cases | Result |
|---|---|---|
| `matcher_matches_on_the_rule_examples` | 62 hand-written rules and calls (the matcher's own tests, every sort, passing modes, repetitions, adjacency and each refusal), under 4 work budgets, with and without a tail | 0 differences |
| `matcher_matches_on_the_sugar_test_suites` | every rule pattern in the string literals of the sugar test suites, `sugar_expand`, the forge and package CLI tests and the surface corpus, against the sugar uses of its own source and a spread of others (about 800 cases) | 0 differences |
| `matcher_matches_on_the_fuzzed_corpus` | 40,000 rounds (`VESPER_SUGAR_FUZZ=40000`; CI runs 4,000) of edited rules and calls under 4 budgets | 0 differences |
| front end v2 and AST differentials | after the `@vesper/front` changes | pass, unchanged |

Speed (`matcher_speed`, ignored; one host call over all corpus cases):
the Vesper matcher takes **1.5x to 1.7x** the time of Rust's. Its
fragment reparse alone is faster than Rust's (3.0 µs against 4.5 µs per
fragment); the rest is the matcher's fixed cost per call (two lexes and
the tables). The module flip is measured on the whole expansion at the
swap (part 5), where each round's whole-source surface parse
(0.35x) dominates.

## Part 4b-1 to 4b-3: template skeleton, template-scopes parse and AST

`template::render` (crates/vesper-syntax/src/sugar_expand/template.rs)
first builds a skeleton of the rule's template: holes become markers and
repetitions are unrolled. `flow::render` then parses that skeleton with
`parser::rust_parse`, falling back to `parser::parse_template_scopes`, and
walks the AST to rename template binders and evaluate captures once.
These three parts port everything that walk needs, but not the walk
itself (part 4b-4).

- **4b-1, skeleton** (`packages/vesper-sugar/src/template.ves`): ports
  `parse`, `Skeleton::emit` and `operand_span`. It reads the matcher's
  capture words in place, and its step and byte limits refuse at the
  same points as Rust's. The Rust test hook is
  `sugar_expand::template_skeleton_words`.
- **4b-2, template-scopes CST** (`@vesper/front` `parse_template_tables`):
  in this profile, phrase bodies and tagged payloads parse as blocks, and
  raw phrase headers and nested pattern sugar are errors. To the core
  parser, a phrase is a block of its operands, which affects match-arm
  commas and expression heights. The Rust test hook is
  `parser::parse_template_cst`.
- **4b-3, template-scopes AST** (`@vesper/ast` `lower_template_source`,
  `ast_template_dump`):
  - Sugar and macro declarations and item phrases produce no item.
  - A phrase becomes a block of its operands, a tagged literal a tuple of
    its block, a pattern phrase a wildcard, and a sugar operator a binary
    expression.
  - Delimited expressions reopen struct literals.
  - The lowering reads the CST to tell which surface construct it is at.
  - The lowering's binary levels now match Rust's.

| Test | Cases | Result |
|---|---|---|
| `self_host_sugar` `skeleton_matches_on_the_template_examples` | 48 hand-written templates (repetitions, splices, shared holes, grouping, every refusal) × 4 byte limits × tail | 0 differences |
| `self_host_sugar` `skeleton_matches_on_the_sugar_test_suites` | the rules of the sugar test suites against their uses (732 renders) | 0 differences |
| `self_host_sugar` `skeleton_matches_on_the_fuzzed_corpus` | 40,000 rounds locally (CI 4,000) | 0 differences |
| `self_host_front_v2` surface tests with `compare_template` | the sugar corpus, 20,000 fuzzed sources locally, and depth-limit cases, both bare and wrapped as `flow::render` wraps them | 0 differences |
| `self_host_ast` `template_scopes_*` | 899 template sources, every repository `.ves` file, and 60,000 fuzzed sources locally (CI 3,000) | 0 differences |
| core AST and front end differentials | after the changes | pass |

## Part 4b-4 to 4b-6: template flow analysis, scope captures, pattern hygiene

- **4b-4, flow analysis** (`packages/vesper-sugar/src/flow.ves`): ports
  `template/flow.rs` and `Rendered::hole`. It parses the skeleton as
  `flow::render` does: first with the core parser (`@vesper/ast`
  `lower_source`), then with the template-scopes profile, then unwrapped.
  It renames the template's binders to fresh names, plans single
  evaluation of captured expressions, and checks each place capture's
  pass. `emit` then substitutes the captured text and records the holes,
  origins and places. The Rust test hook is
  `sugar_expand::template_render_words`.
- **4b-5, scope captures** (`packages/vesper-sugar/src/scope.ves`): ports
  `scope.rs`. A scope capture checks the `let exit = ..; cleanup;
  exit.resume()` protocol and finds the body's exits in the core AST. It
  reads the caller's effect rows and result type from the surface-profile
  AST of the whole source (`@vesper/ast` `lower_surface_source`, new). It
  then wraps the body in the exit loop and handlers, dispatches at the
  resume, and remaps holes, origins and places through the edits. The
  Rust test hook is `sugar_expand::template_scope_words`.
- **4b-6, pattern hygiene** (`packages/vesper-sugar/src/hygiene.ves`):
  ports `hygiene::pattern`. A binder that a pattern template introduces
  literally gets a fresh name, written `field: fresh` for a shorthand
  field. Binders spliced from holes keep their names, and holes, origins
  and places shift with each edit. The Rust test hook is
  `sugar_expand::template_pattern_words`. `protect`, the caller-side
  renaming, comes with the driver (part 4c).
  - Gap (4b-5 and 4b-6): the surface profile does not yet run Rust's expression macro
    validation (`macro_source::validate_surface`, part 6). A source with
    an invalid expression macro is refused by Rust's scope capture but
    not by the Vesper one.

| Test | Cases | Result |
|---|---|---|
| `self_host_sugar` `render_matches_on_the_template_examples` | the 48 skeleton templates × 4 byte limits × tail | 0 differences |
| `self_host_sugar` `render_matches_on_the_sugar_test_suites` | the 732 suite renders | 0 differences |
| `self_host_sugar` `render_matches_on_the_fuzzed_corpus` | 4,000 fuzzed templates | 0 differences |
| `self_host_sugar` `scope_matches_on_the_scope_examples` | 7 scope rules over 37 callers (315 cases: lowered, lowered with a return effect, and 15 kinds of refusal, under 3 byte budgets) | 0 differences |
| `self_host_sugar` `scope_matches_on_the_fuzzed_corpus` | 500 edited callers (2,123 cases, 1,117 matching) | 0 differences |
| `self_host_sugar` `pattern_hygiene_*` | 15 pattern rules plus every render corpus above (examples, suites, 4,000 fuzzed) | 0 differences |
| `self_host_ast` `template_scopes_*` | now also the surface-profile AST of every case | 0 differences |

## Part 4c: the expansion driver

- **Driver** (`packages/vesper-sugar/src/driver.ves`): a port of the
  `sugar_expand.rs` expansion loop for sources without imports
  (`expand_sugar_for_execution`). It covers the round parse in the surface
  profile, definition reading and binding, the call queue with
  postponement of scope captures (nested reparses join one growing CST
  forest), operator associativity, the recursion rank check, the edits
  and source mappings, and the depth, step and work limits. It also ports
  `hygiene::protect`, the caller-side renaming, which runs after the last
  round. The entry is `@vesper/sugar` `sugar_expand_words`.
- Gap (part 6): as in 4b-5, the surface profile does not yet run
  `macro_source::validate_surface`. Rust refuses 2 suite expansions
  (`E0002` unsupported source macro category or context) that Vesper
  expands. The test counts these and fails on any other difference.

| Test | Cases | Result |
|---|---|---|
| `self_host_sugar` `driver_matches_on_the_scope_examples` | 7 scope rules over 37 callers, with and without tests (518 expansions) | 0 differences |
| `self_host_sugar` `driver_matches_on_the_sugar_test_suites` | the 133 sugar programs of the test suites, with and without tests (266 expansions) | 0 differences, 2 macro-validation gaps |
| `self_host_sugar` `driver_matches_on_the_fuzzed_corpus` | 500 edited programs, with and without tests | 0 differences |
| `self_host_sugar` `driver_speed` (release, ignored) | the 133 suite programs ×5 | Vesper 1.38x Rust (single run) |

## Part 4d: imports and definition scopes in the driver

- The driver now takes the caller's imports as
  `expand_sugar_with_scopes_for_execution` does: each imported
  declaration is read and bound under its alias, and an alias that
  renames a definition rewrites the rule's head word. Definition scopes
  are shared per scope, as Rust shares them per slice. A sugar use inside
  an imported template resolves in its author's scope: the innermost
  region that holds its head, outside the holes. Regions record their
  import, and the recursion rank check compares it. The Vesper entry is
  `@vesper/sugar` `sugar_expand_scoped_words`.

| Test | Cases | Result |
|---|---|---|
| `self_host_sugar` `driver_matches_on_the_import_examples` | the import examples of `crates/vesper-syntax/tests/sugar_expand.rs` and 6 refusals (missing scopes, invalid import, duplicate alias, unknown scope binding, broken and missing declarations) | 0 differences |
| `self_host_sugar` `driver_matches_on_imported_sugar_test_suites` | the suite and scope programs with their declarations moved into imports: visible by name, under aliases, and behind a shared scope (1,035 programs, 2,070 expansions) | 0 differences, 4 macro-validation gaps |

## Part 5: the hybrid swap of sugar expansion

- **Swap-in point** (`crates/vesper-syntax/src/sugar_expand.rs`):
  `SugarExpandTable`, `RUST_SUGAR_EXPAND`, `install_sugar_expand` and
  `rust_expand_sugar`. Every caller (package sugar imports in
  `src/packages/sugar.rs`, the forge front end in `src/forge_frontend`)
  goes through `expand_sugar_with_scopes_for_execution`, so the one table
  covers them all. The default compiler installs nothing.
- **Module** (`crates/vesper-hybrid/modules/sugar`, `@vesper/hybrid-sugar`):
  `expand_words` over `@vesper/sugar` `sugar_expand_scoped_words`.
  `src/sugar_words.rs` writes its input text (scopes that the caller
  passes as one slice become one scope, as the Rust driver binds them
  once) and reads its words back into `ExpandedSugar` or the
  `Diagnostic`. An `emits` row is read with the Rust parser, once per
  distinct row in a call.
- **Swap** (`src/swap/sugar.rs`, row `sugar`, open): a source or import
  that contains `macro` stays on Rust until part 6 ports
  `macro_source::validate_surface`, and so does a length that the
  input's 28-bit numbers cannot hold. Both are counted in the
  `VESPER_HYBRID_STATS` report. The `divergent-sugar` feature reads every
  source back as having no sugar.

| Test | Cases | Result |
|---|---|---|
| `vesper-hybrid` `sugar` `expansion_matches_rust` | every repository `.ves` file and the suite sources without `macro`, plain and with their declarations moved into imports (by name, aliased, behind one shared scope), with and without tests (1,831 programs, 3,662 expansions) | 0 differences |
| `vesper-hybrid check` with `VESPER_HYBRID_STATS=time` (debug build) | `@vesper-std/core`, `@vesper-std/tests` and `@vesper-std/sort` (38 expansions) | 0 differences, 0 kept on Rust |

The release driver measured 1.38x Rust in part 4c. The debug numbers
above are not a speed measurement. The row stays open until a release
ABBA run on a sugar-heavy package and the macro gap close.

## Part 6: the macro check in the driver, and the first release gate

- **Macro check** (`packages/vesper-sugar/src/driver.ves`): each round now
  parses with `@vesper/front` `parse_macro_surface_tokens`, the port of
  `macro_source::validate_surface`, under the limits that
  `parser::parse_expansion_scopes` uses (1 MiB, 65,536 tokens, depth 48).
  The swap no longer keeps sources or imports that contain `macro` on
  Rust; only a length the input's numbers cannot hold stays there.
- **One parse per round**: hygiene protection lowers the parse the round
  already made (`@vesper/ast` `lower_surface_parsed`) instead of lexing,
  parsing and lowering the text again. Range copies in the driver and the
  template renderer copy in bulk.
- **Flip gate** (`scripts/ci/flip-gate/sugar.json`): the differential is
  `self_host_sugar driver_matches`, and the ABBA workload `expand` is
  `self_host_sugar flip_gate` (Rust `rust_expand_sugar` against input,
  JIT call and decode, R V V R over the repository and suite corpus,
  plain and with imports). `tests/common/sugar_words.rs` (moved from the
  hybrid crate) is shared by the swap, the hybrid test and the gate.

| Test | Cases | Result |
|---|---|---|
| `self_host_sugar` `driver_matches_*` (6 tests, now with `macro` sources) | examples, suites, fuzz, scopes, imports | 0 differences |
| flip gate differential | 3,872 cases | 0 differences; tests 1/1 pass |
| flip gate ABBA `expand` (release, `target-cpu=native`, n=12) | the corpus above | 1.60x before this part; 1.49x [1.40x, 1.61x] and 1.53x [1.46x, 1.62x] after, INCONCLUSIVE |

A profile of the driver showed the rest of the gap in calls to tiny
helpers (`b8`, `add`, `inc`, `w64`) that the IR inliner leaves in place:
`ir_inline::Budget::default()` stops inlining once a program has grown by
40,000 instructions, and the sugar driver with the front end and the AST
is past that before it reaches them. With that cap lifted the same run
measured about 1.29x. The row stays open until the inliner change lands
and the gate passes.

## Part 7: the inliner budget scales with the program, and the flip

- **Inliner** (`src/ir_inline.rs`): `Budget::for_program` is
  `Budget::default()` with the program-wide cap raised to three times the
  program's own cost (`PROGRAM_GROWTH_FACTOR`), never below 40,000. The
  JIT, `--lib` exports, sessions and optimized executables use it. The
  sugar driver program costs 46,076 and its inlining wants 107,000; the
  per-caller (2,000), per-callee (4,000) and handle caps are unchanged.
- **Flip**: row `pass("sugar", "sugar", "#1157")`, so `gated` expands sugar
  in Vesper.

| Gate | Result |
|---|---|
| differential (`driver_matches`) | 0 differences on 3,872 cases |
| tests | 1/1 pass |
| ABBA `expand` (release, `target-cpu=native`, n=12) | 1.33x [1.28x, 1.36x]; an ABBA-only run measured 1.25x [1.22x, 1.36x] |
| verdict | PASS |

## Part 8: the authority gate in `@vesper/forge`

Taken over in an issue triage pass on 2026-12-06. Part 2 ported the
transitive closure (`AuthorityGraph::requirements`). This part ports the
rest of `check_authority` (`crates/vesper-forge/src/authority.rs`): the
gate that decides, for every operation an expansion contributed to,
which bound denies each requirement. Rust stays the default: the
compiler links the seed, and the crate builds Rust unless `vesper-port`
is on.

What changed:

- `vesper/src/gate.ves` (new) is the kernel `fg_gate`. For each
  expansion it reports a missing `emits` policy or caller ceiling, or the
  pair of versions the audit depends on. For each operation it computes
  the requirements and walks the chain of enclosing expansions. It checks
  every requirement against each macro's `emits` grants and against the
  root caller's ceiling, and writes each denial. It also writes the
  operation's audit with its authorities sorted. The adapter collects the
  records the way Rust does: violations go into a sorted set and stamps
  are kept by expansion.
- `vesper/src/authority.ves`: `requirements` is split into
  `graph_index`, which indexes the graph table once per gate, and
  `requirements_in`, which reuses one scratch (`Bfs`) across operations.
  `build_path` no longer allocates per step. The result codes, operation
  kinds and edge tags are named (`Req`, `ReqOut`, `Op`, `Edge`).
- `src/port/authority.rs` (new, moved out of `src/port.rs`) holds the
  adapters for `fg_requirements` and `fg_gate`. Authorities and effects
  are numbered in sorted order, so sorting numbers in the kernel sorts
  authorities the way `Requirements` keys sort. A grant of an authority
  or effect that the graph never names gets a number that no requirement
  can have.
- `AuthorityGraph` caches its flattened table (`GraphCache`) in the
  Vesper build. Adding a node or a rule empties the cache. The cache takes
  no part in equality, and `Debug` is now written by hand, so both builds
  print a graph the same way. The compiler gates every body of a source
  against one graph (`forge_frontend::compile_macros`), so it builds the table
  once.
- `PolicySet::raw_tables` gives the adapter the policies and ceilings.

The kernel bounds a chain of enclosing expansions at the number of
recorded expansions. Rust would loop forever on a cyclic chain, but no
host can build one.

Tests (debug unless noted, this 16-core arm64 machine):

| Test | What | Result |
|---|---|---|
| `port_differential` `random_gates_decide_identically` (new) | every resolving corpus fragment under 6 random graphs and policy sets (`tests/corpus/gate.rs`): missing nodes, cycles, handler edges with and without rules, unresolved edges, missing and partial `emits` and ceilings, grants of every kind, policies for macros that never expand | 3,480 gates in CI, 0 differences; 82,338 locally (`VESPER_FORGE_CASES=100000`, release), 0 differences |
| the outcome mix of the 82,338 | `Ok` 61,038, `Exceeds` 3,765 (`MacroEmits` 2,935, `CallerCeiling` 2,529), `MissingMacroPolicy` 7,583, `MissingCeiling` 5,667, faults `MissingNode` 4,166, `UnknownCallee` 2,754, `MissingHandlerRule` 2,165, `Unresolved` 2,041 | the test fails if a class is missing |
| `authority` `a_graph_changed_after_use_is_checked_as_changed` (new) | a graph used, then changed, and a clone changed | passes on both builds; fails on the port when the cache is not emptied |
| `port_memory` | now also gates each corpus case | live allocations unchanged |
| the crate's other tests | Rust build, seed, `vesper-port`, `--no-default-features` | pass |

Divergence check `gate` (`EDITS` in `build.rs`, the Bazel
`forge_vesper_divergent_gate` object and `.aspect/port-checks.axl`): with
only the innermost expansion's `emits` binding an operation,
`authority::nested_expansions_are_bounded_by_every_enclosing_policy` and
the gate differential fail, and
`empty_emits_in_privileged_caller_rejects_and_intersection_accepts`
passes.

Numbers (`examples/abba.rs`, new workload `gate`: the 2,000 resolving
corpus fragments, each gated under its own graph and policies; release,
30 ABBA pairs, this machine, shared with other jobs):

| Workload | Rust | Vesper | Ratio |
|---|---|---|---|
| `gate`, before caching the graph table | 1.90 ms | 12.69 ms | 6.78x |
| `gate`, with the cached table and the kernel scratch | 1.76 ms | 4.90 ms | **2.74x** (a second run: 2.71x) |

Before caching, building the graph table on every call cost about 1.8 us
per gate, against about 0.9 us for Rust's whole gate. Rust only visits the
nodes an operation reaches, while the adapter flattened the whole graph
each time. With the cache, the time goes to building the gate table, the
kernel (about 0.5 us) and decoding. Rust stays the default under the
parity rule.

## What is left after part 8

- In `crates/vesper-forge`: `typed_quote.rs` (sealed typed quotations
  over `vesper-syntax` tokens), the quotation expansion and splice arenas
  of `host.rs` and `identity.rs`, the registry's own table building in
  `registry.rs`, and `quote_transport.rs` and `transport.rs` (the sandbox
  transport). Then the gate's speed (2.7x), the marshaling cuts listed
  under part 2, and a flip gate config for the crate.
- In `src/forge_frontend`: `lower.rs`, `authority.rs` and
  `provenance.rs` (legacy quotation, hygiene and authority checking) and
  the rest of `macro_source::validate_surface`, each behind a hybrid swap
  with a differential.

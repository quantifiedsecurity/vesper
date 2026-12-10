# Vesper website

Source for the public language website at **https://vesper-lang.org/**. The site pairs runnable repository examples and rejected checker fixtures with interactive browser lessons, two-layer companion guides for all 44 chapters and 2 appendices of the specification manuscript, and the complete HTML and PDF editions of the specification.

## Build locally

Use Node.js 22 or newer, Typst 0.15.1, and the repository’s pinned Rust toolchain. Build the shipped hybrid compiler (`vesper` / `vesper-hybrid`) and the Chroma highlighter (`vesper-highlight`) first, and point `VESPER_BIN` at the built compiler binary if it is not at `target/debug/vesper` (set `TYPST_BIN` if `typst` is not on `PATH`).

With Cargo:

```sh
cargo build --locked -p vesper-hybrid --features gated-default -p vesper-tools --bin vesper-hybrid --bin vesper-highlight
rustup target add wasm32-unknown-unknown
cd website
VESPER_BIN=../target/debug/vesper-hybrid npm run build:wasm
VESPER_BIN=../target/debug/vesper-hybrid npm run build
npm run check
```

Or with Bazel and Aspect (matching `.github/workflows/website.yml`, including the Stage 2 tour comparison):

```sh
git lfs pull
bazel build //:vesper_shipped //crates/vesper-tools:bin/vesper-highlight
aspect bootstrap stage2 -- core packages/vesper-tour target/vesper-tour-stage2.wasm
rustup target add wasm32-unknown-unknown
cd website
npm run build:wasm
VESPER_BIN=../bazel-bin/shipped/vesper npm run build
VESPER_TOUR_STAGE2=../target/vesper-tour-stage2.wasm npm run check
```

Serve `website/dist` with any static HTTP server. During `npm run build`, `scripts/build.mjs` copies `examples/{transaction,projections,checked_math}.ves` byte-for-byte, runs `vesper highlight --html` across every `<code data-lang="vesper">` listing, and invokes `vesper check --json` on intentional failure listings annotated with `~~~vesper EXXXX` or `data-error="EXXXX"` to render exact primary and secondary source spans. Tabs and the Dusk/Dawn theme toggle degrade cleanly when JavaScript is disabled.

## Site structure

- `index.html`: Landing page featuring the interactive `Broker` field-projection figure, three-tab Rust comparison, repository source explorer, five-stage hybrid/Stage-2/Lean toolchain overview, and Bazel/Cargo quickstart.
- `language.html`: Standalone single-page language guide covering functions, loops, patterns, modal ownership, parameter projections, lexical effects, closures, generics, Pact traits and named models, test sugar, Forge macros and `sugar`, numeric/string/array/sequence contracts, Strata regions and `@fip`, `ModeVec` axes, `dyn` objects, Loom packages and `.ves` scripts, Bridge `.vsys` FFI, and parallel/SIMD/tensor types.
- `tour.md`: Authoring source for `/tour/`. Each `# Subject` groups `## Step Title` lessons compiled into static pages with progressive Wasm enhancement (`tour-editor.js`) and static fallback listings (`movedLessons` in `scripts/tour.mjs` preserves redirects for retired slugs).
- `docs/part-1.md` .. `docs/part-8.md`: Two-layer companion guides (concise plain-language summary plus expandable `<!-- technical-detail -->` notes) for Parts I–VIII (Chapters 1–44 and Appendices A–B). Every manuscript heading and numbered section in `docs/manuscript/content.typ` must appear in order; `publishedId` in `scripts/docs.mjs` maps Chapters 25 and 26 to `chapter-tempest.html` and `chapter-anvil.html` while keeping existing URLs stable for subsequent chapters.

## Browser tour Wasm (`vesper-tour.wasm`)

`npm run build:wasm` compiles `@vesper/tour` (`packages/vesper-tour`) with the self-hosted Stage 2 compiler (`aspect bootstrap stage2 -- core`) into the import-free core module `target/vesper-tour-stage2.wasm`, which `npm run build` copies to `dist/vesper-tour.wasm` (set `VESPER_TOUR_WASM` to use another module). The browser Web Worker (`tour-worker.js`) runs Vesper’s lossless parser, checker, one-shot evaluator, Stylus formatter, Forge macro/sugar expander, Lean 4 model extractor, test runner and Chroma highlighter with bounded source size, evaluation fuel, and wall-clock timeouts—importing zero host clock, filesystem, or network APIs.

`npm run check` holds the module to the answers of the Rust tour it replaced (recorded in `scripts/tour-goldens.json`) across every tour lesson and probe via `scripts/compare-tour.mjs`. Some modes decline requests the tour does not send (macro and expand on sources without `sugar`, `sugar` sources in the test modes); a decline answers that the mode is not available.

## Deployment and custom domain

`.github/workflows/website.yml` builds the shipped compiler, rebuilds `vesper-specification.pdf` with Typst 0.15.1, verifies the Stage 2 tour module, runs `npm run check`, and deploys `website/dist` to GitHub Pages on pushes to `main` via OIDC.

GitHub Pages serves **https://vesper-lang.org/** (`CNAME`, canonical links, `sitemap.xml`, and Open Graph metadata all target the apex domain). Cloudflare DNS records (DNS-only, proxy disabled):

| Type | Name | Target |
| --- | --- | --- |
| A | @ | 185.199.108.153 |
| A | @ | 185.199.109.153 |
| A | @ | 185.199.110.153 |
| A | @ | 185.199.111.153 |
| AAAA | @ | 2606:50c0:8000::153 |
| AAAA | @ | 2606:50c0:8001::153 |
| AAAA | @ | 2606:50c0:8002::153 |
| AAAA | @ | 2606:50c0:8003::153 |
| CNAME | www | robot-head.github.io |

## Specification manuscript

Navigation links labeled **Specification PDF** and **Read the design** open `/vesper-specification.pdf`, compiled from `docs/manuscript/main.typ` (29 November 2026 edition, 290 pages, Parts I–VIII, Chapters 1–44, Appendices A and B). `scripts/reference.mjs` exports `docs/manuscript/web.typ` to `/docs/reference.html` and verifies listing and inference-rule parity against `docs/manuscript/content.typ`. Run `aspect manuscript test` and `aspect manuscript verify` to execute the full PDF publication gates; never edit `docs/manuscript/` without owner review (`AGENTS.md`).

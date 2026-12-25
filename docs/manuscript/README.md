# Vesper language manuscript

This directory holds the Vesper language and platform manuscript, the sole
language and library specification. It is a design draft under review: it
mixes proposed designs, implemented components and Lean 4 models, and it has
unresolved correctness and security gaps, listed in
[KNOWN-GAPS.md](KNOWN-GAPS.md).

The published manuscript is
[vesper-lang.org/vesper-specification.pdf](https://vesper-lang.org/vesper-specification.pdf).
It is organized into Parts I–VIII (Chapters 1–44 and Appendix A). The
website's **Read the design** actions open this PDF, and the website's
reference pages are rendered from the same source. Visual brand geometry and
OKLCH palette assets are documented separately in
[`website/brand/BRAND.md`](../../website/brand/BRAND.md).

## Editable sources

- `main.typ`: title page, overview note, contents, typography, page layout and
  running matter for the PDF.
- `content.typ`: the full specification across Parts I–VIII, including
  inference rules, tables, code listings, mathematics and internal anchors.
- `web.typ`: the HTML entry point that the website build renders from
  `content.typ`.
- `source-manifest.json`: provenance of the source documents, with SHA-256
  content digests. It records where the text came from; it is not a second
  specification.
- `supplements/continuation-fission.typ`: the original Chapter 6 source, kept
  as provenance. Edit the integrated chapter in `content.typ`.

The published PDF is a generated artifact. Edit `content.typ` and `main.typ`.

Some text in `content.typ` is checked by tools, so edit with care:

- Code listings and Lean blocks must match their source files byte for byte.
- The Appendix A.1 evidence table must keep its two-column cell layout.
- Part, chapter and appendix headings and `<ch-...>` anchors are checked.
- [`website/reference-wording.json`](../../website/reference-wording.json)
  rewrites exact manuscript passages for the website; changing one of those
  passages silently drops its rewrite.
- Some tests and Lean files cite `content.typ` line numbers in comments.

## Rebuild

Use **Typst 0.15.1**. Regular builds need no package downloads, credentials,
Pandoc or system fonts. From the repository root:

```sh
typst compile --ignore-system-fonts --root . docs/manuscript/main.typ website/vesper-specification.pdf
cd website
npm run build
npm run check
```

The website workflow (`.github/workflows/website.yml`) runs the same
typesetting command with the same pinned compiler before it builds the site,
and runs on changes under `docs/manuscript/`. A second job of that workflow runs
the verification below. The site deploys without waiting for it.

The PDF uses PDF 1.7 with embedded Libertinus Serif, DejaVu Sans Mono and New
Computer Modern Math fonts, searchable text, a linked contents page and PDF
bookmarks. The bundled-font flag keeps the layout independent of installed
fonts.

## Verify

Verification needs Aspect, Typst 0.15.1, Lean 4.35.0, a Vesper binary with
`proof-audit`, Poppler utilities, QPDF and ICU's `uconv`. Run the fixture tests,
then verify the compiled PDF:

```sh
aspect manuscript test
aspect manuscript check-layout
aspect manuscript verify -- --typst /path/to/typst --lean /path/to/lean --vesper /path/to/vesper
```

`check-layout` checks the published PDF against the source and reports
page, bookmark, link and listing counts. Only full verification runs the
Lean kernel audit.

The published PDF lives in Git LFS. Run `git lfs install` once per clone before you
commit it, and `git lfs pull` before `check-layout`. CI refuses a PDF that is
committed as a plain file.

Verification compares the rendered Lean blocks with their source fences. It
checks the displayed declaration headers against the cited Lean sources and
kernel-replays the listed theorems under the standard axiom policy. Two
Chapter 9 examples show the proposed prelude and extractor output and have no
module citation. Illustrative module citations fail verification.

In Appendix A.1 each table entry generates both the displayed names and the
qualified theorem references for replay. The check establishes that the
referenced theorems exist and pass the audit. Reviewers still need to compare
the stated claims and their assumptions with the proofs.

The task also checks document structure (Parts I–VIII, Chapters 1–44 and
Appendix A), source-code preservation, font embedding and page geometry.

Further evidence tasks replay specific parts of the manuscript. Run any of
them without arguments to print its usage:

| Task | What it checks |
| --- | --- |
| `aspect manuscript check-draft` | A draft PDF, with standalone Stage 2 extraction and kernel replay |
| `aspect manuscript chapter-one` | Extracts and kernel-replays the Chapter 1 evidence matrix |
| `aspect manuscript grammar-evidence` | Replays the grammar tables and parser traces with a kernel-audited Lean checker |
| `aspect manuscript arena-evidence` | Audits the original and optimized `allocate_once` extractions against both linked Linux symbols |
| `aspect manuscript wal-evidence` | Matches a WAL core Wasm build and replays the corresponding Lean proofs |
| `aspect manuscript wal-native` | Runs every WAL branch and its negative controls on x86-64 and AArch64 Linux |
| `aspect manuscript bootstrap-evidence` | Rebuilds Stage 2 to a fixed point and checks a WAL executable against both generations |

Implementation workflows are documented in [the documentation index](../README.md).

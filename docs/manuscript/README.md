# Vesper language manuscript

This directory contains the Vesper language and platform manuscript. It is an
under-review design draft with unresolved correctness and security issues; see
[REVIEW-STATUS.md](REVIEW-STATUS.md). Edit `content.typ` and `main.typ` here; the published PDF is a
generated artifact. External documents in `source-manifest.json` record provenance,
not an alternative specification to maintain.

The published manuscript is [vesper-lang.org/vesper-specification.pdf](https://vesper-lang.org/vesper-specification.pdf). It presents the Vesper language and platform design organized into Parts I–VIII (Chapters 1–44 and Appendix A). Visual brand geometry and OKLCH palette assets are documented separately in [`website/brand/BRAND.md`](../../website/brand/BRAND.md). The website's three **Read the design** actions open this PDF.

## Editable sources

- `main.typ`: title page, specification overview note, contents, typography, page layout, and running matter.
- `content.typ`: the complete native Typst specification monograph across Parts I–VIII, including inference-rule layouts, tables, code listings, mathematics, and internal anchors.
- `source-manifest.json`: source provenance, taxonomy metadata, transformation summary, and SHA-256 content digests.
- `supplements/continuation-fission.typ`: the uploaded Chapter 6 source retained as provenance; edit the integrated chapter in `content.typ`.
- [Manuscript Aspect tasks](../../.aspect/manuscript.axl) check the compiled document's part, chapter and appendix inventory, bookmarks, code preservation, cited Lean declarations, embedded fonts and page geometry.

Regular builds require only Typst 0.15.1; no package downloads, external credentials, Pandoc, or system fonts are needed.

## Rebuild

Use **Typst 0.15.1**. From the repository root:

```sh
typst compile --ignore-system-fonts --root . docs/manuscript/main.typ website/vesper-specification.pdf
cd website
npm run build
npm run check
```

GitHub Pages runs the same typesetting command with the same pinned compiler before building the website. Changes under `docs/manuscript/` trigger that workflow. The checked-in PDF also supports the existing local Node-only website build.

The publication uses PDF 1.7, embedded Libertinus Serif, DejaVu Sans Mono, and New Computer Modern Math fonts, searchable text, a linked contents page, and PDF bookmarks. The bundled-font flag keeps layout independent of installed fonts.

The current manuscript edition is 17 December 2026. Chapter 2 records the EBNF surface grammar and numeric literal syntax. Chapter 11 covers Loom package management, schema code generation, and the terminal build visualizer (§11.4). Chapters 25 and 26 cover Tempest and Anvil. [VALIDATION.md](VALIDATION.md) records publication checks separately from compiler and model validation.

## Verify

Publication verification requires Aspect, Typst 0.15.1, Lean 4.35.0, a Vesper
binary with `proof-audit`, Poppler utilities, QPDF and ICU's `uconv`.
Run the fixture tests and verify the compiled PDF.

```sh
aspect manuscript test
aspect manuscript verify -- --typst /path/to/typst --lean /path/to/lean --vesper /path/to/vesper
```

Verification compares the rendered Lean blocks with the source fences. It checks the displayed declaration headers against the cited Lean sources and kernel-replays the listed theorems under the standard axiom policy. Two Chapter 9 examples show the proposed prelude and extractor output. They have no module citation. Illustrative module citations fail verification.

In Appendix A.1 each table entry generates both the displayed names and the qualified theorem references for replay. The check establishes that the referenced theorems exist and pass the audit. Reviewers still need to compare the stated claims and their assumptions with the proofs.

The task also checks document structure (Parts I–VIII, Chapters 1–44, and Appendix A), source-code preservation, font embedding, and page geometry. Implementation workflows are documented in [the documentation index](../README.md).

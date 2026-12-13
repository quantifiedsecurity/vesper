// Vesper manuscript. Build with Typst 0.15.1 and bundled fonts only.
#let ink = rgb("#1B2030")
#let muted = rgb("#5B6474")
#let rule = rgb("#D8DCE3")
#let chapter-deck(body) = block(above: 0pt, below: 18pt)[
  #text(size: 11.5pt, fill: muted, body)
]

#set document(
  title: "Vesper: Language Design and Formal Specification",
  author: "Vesper",
  description: "An under-review Vesper language and self-hosted platform design: Parts I–VIII (Chapters 1–44), selected Lean 4 models, and the official brand specification.",
  keywords: ("Vesper", "systems programming", "linear types", "lexical effects", "refinement types", "self-hosting", "Lean 4"),
  date: datetime(year: 2026, month: 12, day: 12),
)
#set text(font: "Libertinus Serif", size: 10.5pt, fill: ink, lang: "en", hyphenate: true)
#set par(justify: true, leading: 0.58em, spacing: 0.7em)
#set page(paper: "a4", margin: (left: 22mm, right: 22mm, top: 23mm, bottom: 21mm), numbering: none)
#set heading(numbering: none)
#show heading: set text(hyphenate: false)
#show heading.where(level: 1): set text(size: 18pt, weight: "bold")
#show heading.where(level: 2): set text(size: 16pt, weight: "bold")
#show heading.where(level: 3): set text(size: 12.5pt, weight: "bold")
#show heading.where(level: 4): set text(size: 11pt, weight: "bold")
#show heading.where(level: 1): it => {
  pagebreak(weak: true)
  block(above: 0pt, below: 12pt, it)
}
#show link: it => text(fill: rgb("#006B80"), it)
#set raw(theme: none)
#show raw: set text(font: ("DejaVu Sans Mono", "New Computer Modern Math"), size: 8.2pt, hyphenate: false)
#show raw.where(block: true): set par(leading: 0.4em, spacing: 0pt, justify: false)
#show raw.where(block: true): it => block(
  width: 100%, breakable: true,
  inset: (x: 9pt, y: 9pt),
  fill: luma(97%),
  stroke: (left: 0.6pt + rule),
  above: 10pt, below: 10pt,
  it,
)
#show math.equation: set text(font: "New Computer Modern Math")
#show table: set text(size: 8.6pt)
#show table: set par(justify: false, leading: 0.45em)
#set table.cell(breakable: false)
#set table(
  inset: (x: 6pt, y: 5pt),
  stroke: 0.3pt + rule,
  fill: (_, row) => if row == 0 { luma(95%) } else { none },
)
#show figure: set block(breakable: true)
#set enum(indent: 1.5em, body-indent: 0.5em)
#set list(indent: 1.2em, body-indent: 0.5em)

// Title page.
#v(17mm)
#image("/website/brand/vesper-mark-dawn.svg", width: 22mm)
#v(13mm)
#text(size: 43pt, weight: "bold")[Vesper]
#v(7mm)
#text(size: 26pt)[Language Design and\ Formal Specification]
#v(10mm)
#line(length: 100%, stroke: 0.6pt + rule)
#v(7mm)
#text(size: 12pt)[Parts I–VIII · Chapters 1–44 · Appendices A and B]
#v(1fr)
#text(size: 10.5pt, fill: muted)[Manuscript edition\ 12 December 2026]
#v(8mm)
#link("https://vesper-lang.org")[vesper-lang.org]

#pagebreak()
#set page(numbering: "i", footer: context align(center, text(size: 9pt, fill: muted, counter(page).display("i"))))
#counter(page).update(1)
#text(size: 18pt, weight: "bold")[About this specification]
#v(8mm)
This manuscript describes the Vesper programming language and its self-hosted platform. It is written for systems programmers, compiler developers, and programming-language researchers who already work with types, ownership, and concurrency. Vesper notation is introduced as it appears, though the formal chapters assume comfort reading typing judgments and operational semantics.

The text mixes design proposals, illustrative listings, implemented components, and Lean 4 models. Each model proves properties of its stated fragment. Because the manuscript is still under technical review, it is neither a conformance standard nor an end-to-end soundness or security proof. Check runtime isolation, cancellation, snapshots, and distributed-memory behavior against the implementation before relying on them.

This edition reflects the self-hosting and Rust-exit plan. The compiler, developer tools, runtime substrates, and domain libraries are written in Vesper and boot from a committed WebAssembly seed with no Rust compiler in the build chain. OS and C libraries are reached directly through `.vsys` bindings. Rust remains only for two narrow classes: thin C-ABI shims over vetted Rust-only libraries with no C equivalent (`vesper-cranelift-sys` until the native Vesper backend reaches parity, `vesper-crypto-sys` and `vesper-warp-tls` unless replaced by C libraries, and an optional shader shim if SPIR-V cannot be precompiled) and intentionally diverse verification and test code (`vesper-codegen-verified` for diverse double-compiling and `crates/vesper-oracles` for differential test oracles). Transitional Rust reference layouts retained from the bootstrap workspace are marked as such where they appear.

The eight parts move from core language theory to platform libraries. Part I covers ownership, borrowing, refinements, effects, traits, and macros. Part II covers the self-hosted compiler pipeline, proof extraction, WebAssembly-seed bootstrap, packages, and interface compatibility. Part III introduces memory regions, vectors, fibers, foreign interfaces, and WebAssembly plugins. Part IV covers developer tools and testing. Parts V through VII describe kernel and security subsystems, data and networking libraries, and interfaces, graphics, simulation, audio, and tensor compute. Part VIII holds the Lean model overview in Appendix A and the visual identity specification in Appendix B.

Begin with the Specification Overview for a map of the platform. Read Chapters 1–5 for the core calculus before the proposed continuation-fission extension in Chapter 6. For proof boundaries, read Appendix A alongside Chapters 9 and 10. Open technical findings live in `docs/manuscript/REVIEW-STATUS.md`; publication checks and earlier validation runs are recorded in `VALIDATION.md`.

#v(5mm)
#text(weight: "bold")[Provenance]

+ #link("https://docs.google.com/document/d/1zO7boUVwNTHRA-1ZNL4bDYi68OjQZBCimLWkETH6bso/edit")[Language design and formal specification], retrieved 14 November 2026.
+ #link("https://drive.google.com/file/d/1td8Tw2W9pU8alI9QtQG6m3dMdzkQsHSU/view")[Unified refinement, modal, destination, and graded type theory].
+ #link("https://drive.google.com/file/d/1QGefoudw60U8k-4xUjNnrRE1L8yplqWp/view")[Official brand identity and geometric specification].

#v(5mm)
#text(weight: "bold")[Typography and navigation]

Linked contents, cross-references, and PDF bookmarks connect the parts, chapters, and appendices. The editable Typst sources contain the inference rules, equations, tables, and code listings. Long listings wrap across pages, and the publication verifier checks that PDF text extraction preserves their source text.

#v(5mm)
#text(size: 9pt, fill: muted)[Typeset with Typst 0.15.1. Libertinus Serif, DejaVu Sans Mono, and New Computer Modern Math are embedded using Typst's bundled fonts.]

#pagebreak()
#{
  show outline.entry: set text(size: 10pt)
  outline(title: [Contents], depth: 2, indent: auto)
}

#pagebreak()
#set page(
  numbering: "1",
  header: context [
    #set text(size: 8.5pt, fill: muted)
    #grid(columns: (1fr, 1fr), [Vesper], align(right)[Language Design and Formal Specification])
    #v(3pt)
    #line(length: 100%, stroke: 0.3pt + rule)
  ],
  footer: context align(center, text(size: 9pt, fill: muted, counter(page).display("1"))),
)
#counter(page).update(1)
#import "content.typ": manuscript
#manuscript(chapter-deck)

import { inline, markdownBlocks, publishedId, renderBlocks } from './docs-markup.mjs';
import { escape } from './highlight.mjs';
import { siteChrome } from './chrome.mjs';
import { insertFigures } from './figures.mjs';
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const parts = [
  'Language foundations', 'Compiler, proofs, and packages', 'Memory and runtime',
  'Developer tools', 'Operating systems and security', 'Data and distributed systems',
  'Interfaces and compute', 'Proof models and visual identity',
];
const filename = id => /^\d+$/.test(id) ? `chapter-${publishedId(id).padStart(2, '0')}.html` : `appendix-${id.toLowerCase()}.html`;
const label = id => /^\d+$/.test(id) ? `Chapter ${id}` : `Appendix ${id}`;
const pdf = anchor => `../vesper-specification.pdf#nameddest=${anchor}`;
const sectionId = id => 'section-' + publishedId(id);

// Printed section numbers and Typst labels are separate. The chapter insertions
// preserved older PDF destinations.
function manuscriptOutline(source) {
  const headings = new Map();
  let part = 0;
  for (const match of source.matchAll(/^(={1,3}) (.+)\r?\n<([^>\r\n]+)>/gm)) {
    const [, level, title, anchor] = match;
    if (level === '=') {
      if (title.startsWith('Part ')) part++;
      continue;
    }
    const id = title.match(/^(?:Appendix )?(\d+(?:\.\d+)?|[AB](?:\.\d+)?)[. ]/)?.[1];
    if (!id || headings.has(id)) throw new Error(`Unexpected manuscript heading: ${title}`);
    headings.set(id, { title: title.trim(), anchor, part });
  }
  return headings;
}

function readLessons(source, part, outline, covered) {
  const chapters = [];
  let chapter, entry;
  for (const block of markdownBlocks(source)) {
    const heading = block.match(/^(#{1,2}) ([\dAB]+(?:\.\d+)?) (.+)$/);
    if (!heading) {
      if (!entry) throw new Error(`Unexpected lesson text: ${block}`);
      entry.blocks.push(block);
      continue;
    }
    const [, level, id, title] = heading;
    const original = outline.get(id);
    if (original?.part !== part || covered.has(id)) throw new Error(`Misplaced or duplicate lesson ${id}`);
    covered.add(id);
    entry = { id, title, original, blocks: [] };
    if (level === '#') {
      chapter = { ...entry, part, sections: [] };
      chapters.push(chapter);
    } else {
      if (chapter?.id !== id.split('.')[0]) throw new Error(`Misplaced section ${id}`);
      chapter.sections.push(entry);
    }
  }
  return chapters;
}

export function page(file, title, description, body, directory = 'docs', canonical = file) {
  const script = directory === 'docs' ? '<script type="module" src="search.js"></script>' : '';
  const canonicalUrl = new URL(canonical === 'index.html' ? '' : canonical, `https://vesper-lang.org/${directory}/`);
  return siteChrome(`<!doctype html>
<html lang="en" data-vesper-theme="dusk">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escape(title)} · Vesper documentation</title>
  <meta name="description" content="${escape(description)}">
  <meta name="theme-color" content="#101111">
  <link rel="canonical" href="${canonicalUrl}">
  <link rel="icon" href="../favicon.svg" type="image/svg+xml">
  <link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Space+Grotesk:wght@400;500;600;700&amp;family=Inter:wght@400;500;600&amp;family=JetBrains+Mono:wght@400;500&amp;display=swap">
  <link rel="stylesheet" href="../site.css">
  <link rel="stylesheet" href="../docs/docs.css">
  <noscript><style>.theme { display: none; }</style></noscript>
  ${script}
</head>
<body>
  <a class="skip" href="#main">Skip to content</a>
  <!-- site-header -->
  ${insertFigures(directory === 'docs' ? body.replace('</h1>', '</h1>' + search) : body, '../')}
  <!-- site-footer -->
  <script type="module" src="../site.js"></script>
</body></html>\n`, '../', directory + '/' + file);
}

const practice = {
  1: ['index.html?example=transaction.ves', 'Run the transaction example'],
  2: ['prove-a-divisor-is-nonzero.html', 'Check arithmetic with a range fact'],
  3: ['index.html', 'Try consuming a linear value'],
  4: ['find-a-conflicting-loan.html', 'Repair a conflicting loan'],
  5: ['use-the-resumed-result.html', 'Inject a clock into a test'],
  7: ['define-a-new-expression-form.html', 'Run and expand a sugar declaration'],
  9: ['extract-a-lean-model.html', 'Extract a Lean model'],
  13: ['allocate-in-a-lexical-region.html', 'Allocate in a region'],
  14: ['check-a-masked-vector-load.html', 'Check a vector load'],
  18: ['find-a-conflicting-loan.html', 'Inspect a field projection diagnostic'],
  19: ['define-a-new-expression-form.html', 'Format a custom syntax form'],
  20: ['isolate-one-failing-row.html', 'Run a table-driven test'],
};

const figures = {
  '6.1': '<!-- diagram:continuation-fission -->',
  '8.1': '<!-- diagram:compiler-pipeline -->',
  '9.2': '<!-- diagram:lean-extraction -->',
  '13.4': '<!-- diagram:aosoa-tile-layout -->',
  '15.4': '<!-- diagram:pulse-nursery-dma -->',
  '16.2': '<!-- diagram:wire-struct-layout -->',
  '18.2': '<!-- diagram:lens-early-cutoff -->',
  '23.2': '<!-- diagram:chrono-flight-recorder -->',
  '27.3': '<!-- diagram:silicon-lifo-mmio -->',
  '31.3': '<!-- diagram:aegis-bounce-grant -->',
  '35.2': '<!-- diagram:warp-umem-rings -->',
  '39.2': '<!-- diagram:flux-dbsp-circuit -->',
  '41.2': '<!-- diagram:ignis-render-graph -->',
  '44.4': '<!-- diagram:tensor-kv-paged -->',
  'A.1': '<!-- diagram:metatheory-map -->',
  'B.2': '<!-- diagram:prism-cad-grid -->',
  '1.4': '<!-- diagram:linear-transaction -->',
  '5.1': '<!-- diagram:effect-resumption -->',
  '7.4': '<!-- diagram:macro-substitution -->',
  '4.3': '<!-- figure:broker -->',
  'B.1': `<figure class="concept-figure prism"><img data-brand-mark src="../brand/vesper-mark-dusk.svg" width="256" height="256" loading="lazy" alt="A V-shaped prism with an upper chevron and open channels between three blades."><figcaption>The three blades represent consumption (sink), exclusive mutation (inout), and shared projection or lexical capability (in / eff), separated by open channels that remain legible in monochrome.</figcaption></figure>`,
};

function renderEntry(blocks, figure = '') {
  const detail = blocks.indexOf('<!-- technical-detail -->');
  if (detail < 0) return renderBlocks(blocks) + figure;
  return renderBlocks(blocks.slice(0, detail)) + figure + `<details class="technical-detail">
    <summary>Technical details</summary>
    <p class="scope-note">These notes follow the 29 November 2026 specification manuscript and repository implementation. Unlinked code listings are design illustrations.</p>
    ${renderBlocks(blocks.slice(detail + 1))}
  </details>`;
}

const search = `<div class="docs-search" hidden>
  <label for="topic-query">Search the docs, guide, and tour</label>
  <input type="search" id="topic-query" placeholder="Try “field loans”, “§4.3”, or “E0301”" autocomplete="off" aria-controls="search-results">
  <div role="status" id="search-status"></div>
  <ul id="search-results" hidden></ul>
</div>`;

const review = 'https://github.com/robot-head/vesper/blob/main/docs/manuscript/REVIEW-STATUS.md';
const chapterStatus = {
  2: ['Shipped parser and proposed EBNF', 'The hybrid and Stage 2 front ends support the surface syntax in the language guide; the short-lookahead EBNF and Section 2.3 revisions remain under grammar review.'],
  3: ['Compiler and mechanized fragments', 'Four-axis ModeVec kinding and field floors run in the checker and Lean 4.35 models; source @0 ghost elaboration remains open.'],
  4: ['Compiler and mechanized fragments', 'Disjoint field and slice projections and flow-sensitive range checks are implemented; full dependent heap typing and unrestricted Horn solving remain open.'],
  5: ['Compiler and mechanized fragments', 'One-shot and stateful lexical handlers are implemented; pomonoid resource grades, guarded clocks, and quotients have separate model premises.'],
  6: ['Design proposal', 'Continuation fission, escrow custody, and reaper clauses are unimplemented specifications; illustrative/ContinuationFission.lean is an exposition sketch.'],
  7: ['Vesper-only Pact and Forge packages', 'Trait coherence, named models, dyn dispatch, sugar enforestation, and WASI macro sandboxes run in Vesper; residual macro-hygiene limits are tracked in review notes.'],
  8: ['Hybrid Vesper/Rust compiler', 'The shipped vesper binary runs its CLI driver and 40 flip-gated passes in Vesper alongside remaining Rust world-collection and lowering modules.'],
  9: ['Extractor, Audit.lean, and Logos replay', 'Lean 4.35 extraction, fresh kernel replay, and Logos external checking run on supported inputs; end-to-end source-to-binary refinement remains open.'],
  10: ['Stage 2 Wasm seed and verified backend', '@vesper/stage2 self-compiles under pinned Wasmtime v51.0.1 and @vesper/verified-codegen runs in Vesper across five targets; full DDC and whole-compiler simulation remain open.'],
  11: ['Loom governance, scripts, and schema design', 'Offline CAS/TUF governance and cross-platform .ves scripting are implemented; declarative [[codegen]] schema mounts in Section 11.10 are proposed specifications.'],
  12: ['Vesper-only SemVer checker', 'Interface subtyping checks run in Vesper over MIF exports; ABI layout stability and automatic proof transport across upgrades require separate checks.'],
  13: ['Strata runtime and 20 @vesper-std packages', 'Lexical regions, @fip reuse, tiled AoSoA layouts, and twenty @vesper-std/* modules are implemented; region handle staleness across explicit rewind is checked dynamically.'],
  15: ['Pulse runtime and Vesper-only SimPulse', 'Scoped nurseries, atomics, and deterministic SimPulse schedules run today; hardware io_uring DMA cancellation boundaries require separate target validation.'],
  16: ['Bridge wire layouts and .vsys FFI', 'Compile-time wire struct layout checks, .vsys bindings, and @export C-ABI libraries are implemented; MPK/POE keys do not by themselves isolate adversarial native code.'],
  17: ['Nexus host runtime and Lean handle models', 'WIT component packaging and fuel-metered Wasmtime execution are implemented; handle proofs model bounded tables rather than full WasmFX isolation.'],
  19: ['Vesper-only Stylus and Lint', 'Lossless CST formatting and static lints have flipped to pure Vesper packages; proof-checked formatter rules cover modeled layout fragments.'],
  22: ['Crucible concolic engine and Sundance solver', 'ChoiceTape fuzzing, shortlex shrinking, C/Rust signature lifting, and @vesper/sundance SMT refutation are implemented for bounded scalar and ADT domains.'],
  23: ['Chrono capsule recorder and replay', '.vchrono bundle integrity and deterministic effect-transcript replay are implemented; unrecorded external OS nondeterminism remains outside the replay boundary.'],
  25: ['Native @vesper-test/tempest package', 'State-space exploration, symmetry reduction, WGL linearizability, Elle DSG cycle checks, and NightmareFs storage faults run in Vesper; live Maelstrom cluster adapters remain proposed.'],
  26: ['Native @vesper-test/anvil packages and CI pods', 'Integration planning, bounded black-box subprocess leases, and rootless Linux OCI pods run in Vesper and CI; inline Loom test tables and Aether microVM forks remain proposed.'],
  29: ['Aether unikernel and KVM snapshot runtime', 'Quiesce active network sessions before snapshot cloning; memory forks reseed entropy but cannot duplicate remote peer protocol state.'],
  30: ['Vault primitives and Stage-5 taint verifier', 'Constant-time SSA taint checks and post-quantum primitives are implemented; microarchitectural hardware flags and cache-line load addresses have separate boundaries.'],
  31: ['Aegis attestation and bounce-buffer runtime', 'Full SHA-384/SHA-256 collateral binding and single-fetch bounce copies are implemented under explicit hardware TCB and firmware assumptions.'],
  37: ['Vesper-only Chorus consensus package', 'Choreographic projection and quorum safety models run in Vesper and Lean; asynchronous partition liveness and physical RDMA rkey completion remain separate obligations.'],
  38: ['Quarry SQL engine and WAL models', 'Buffer-pool pins, WAL recovery lemmas, and vectorized execution cover modeled fragments; runtime page latching and physical device durability require hardware validation.'],
  39: ['Flux DBSP operators and Z-Set models', 'Incremental stream circuits and consolidated Z-Set proofs cover in-memory execution; external spill backends carry separate bounds.'],
  40: ['Vesper-only Aura UI core and GTK host', 'Substructural widget trees and accessibility contracts run in Vesper with a Linux GTK 4 host adapter; WinUI 3 and SwiftUI parity vary by platform.'],
  41: ['Ignis render-graph core and Vulkan lane', 'Render-graph barrier derivation and tri-backend equivalence lemmas cover modeled passes; hardware work-graph support varies across D3D12, Vulkan 1.4, and Metal 4.'],
  42: ['Kinetic deterministic XPBD engine', 'Cross-platform determinism relies on DetFloat software math and canonical coloring order; cross-ISA bit parity requires target validation.'],
  43: ['Resonance realtime audio and control core', 'Zero-allocation Realtime graph checks and SPSC ring proofs are implemented; rational Q-pole stability lemmas do not bound all IEEE-754 limit cycles.'],
  A: ['154 Lean 4.35 modules and Logos external replay', 'Each mechanized calculus states its own fragment and assumptions; unifying all features into one end-to-end compiler refinement proof remains open.'],
};

function article(chapter, previous, next, models) {
  const { id, title, part, sections } = chapter;
  const status = chapterStatus[id] ?? ['Implementation and design notes', 'See the 29 November 2026 manuscript and review notes for the exact boundary between shipped code, illustrations, and Lean 4.35 models.'];
  const neighbor = (other, direction) => other ? `<a href="${filename(other.id)}"><small>${direction} · ${label(other.id)}</small>${escape(other.title)}</a>` : '';
  const body = `<main class="wrap reader docs-reader" id="main">
    <div class="reader-intro">
      <a class="part-link" href="index.html#part-${part}">${parts[part - 1]}</a>
      <p class="chapter-label">${label(id)} · Manuscript guide</p>
      <h1>${escape(title)}</h1>
      <p class="scope-note"><strong>${status[0]}</strong> · ${status[1]} <a href="${review}">Review status</a></p>
      ${renderEntry(chapter.blocks)}
    </div>
    <nav class="contents" aria-label="Chapter contents"><h2>In this chapter</h2>
      ${sections.map(s => `<a href="#${sectionId(s.id)}">${escape(s.title)}</a>`).join('\n')}
    </nav>
    <div class="reader-body">
      ${sections.map(s => `<section id="${sectionId(s.id)}"><h2>${escape(s.title)}</h2>${renderEntry(s.blocks, figures[s.id])}
        <p class="source-ref"><a href="reference.html#${s.original.anchor}">Manuscript §${s.id} (HTML)</a> · <a href="${pdf(s.original.anchor)}" aria-label="Manuscript section ${s.id}, ${escape(s.title)} (PDF)">PDF</a></p></section>`).join('\n')}
      <div class="chapter-sources">
        <a href="${pdf(chapter.original.anchor)}">Read ${label(id).toLowerCase()} in the specification (PDF)</a>
        ${practice[id] ? `<a href="../tour/${practice[id][0]}">${practice[id][1]}</a>` : ''}
      </div>
      ${id === 'A' ? models : ''}
      <nav class="neighbors" aria-label="Adjacent chapters">${neighbor(previous, 'Previous')}${neighbor(next, 'Next')}</nav>
    </div></main>`;
  return page(filename(id), title, chapter.blocks[0], body);
}

async function modelIndex(root) {
  const dir = resolve(root, '../lean');
  const files = (await readdir(dir, { recursive: true, withFileTypes: true }))
    .filter(entry => entry.isFile() && entry.name.endsWith('.lean'))
    .map(entry => resolve(entry.parentPath, entry.name)).sort();
  const list = await Promise.all(files.map(async file => {
    const path = file.slice(dir.length + 1).replaceAll('\\', '/');
    const source = await readFile(file, 'utf8');
    const names = [...source.matchAll(/^(?:(?:private|protected) )?(?:theorem|lemma) ([^\s(:{\[]+)/gm)].map(match => match[1]);
    return `<li><a href="https://github.com/robot-head/vesper/blob/main/lean/${encodeURI(path)}">${escape(path)}</a>${
      names.length ? `<div><code>${escape(names.join(', '))}</code></div>` : ''}</li>`;
  }));
  return `<details class="model-index"><summary>Browse all ${files.length} Lean 4.35 modules and theorems</summary>
    <p>Repository proof files audited against Lean 4.35.0 (with critical closures externally rechecked by Logos). Inspect each theorem’s statement and premises for its exact modeled scope.</p><ul>${list.join('')}</ul></details>`;
}

function chapterTopics(chapters, referenceSections) {
  return chapters.flatMap(ch => ch.sections.map(s => ({
    chapter: ch.title, part: parts[ch.part - 1], title: s.title, id: s.id,
    url: `${filename(ch.id)}#${sectionId(s.id)}`,
    text: [ch.original.title, s.original.title, ...s.blocks, referenceSections.get(s.original.anchor)]
      .join(' ').replaceAll('`', ''),
  })));
}

function homepage(chapters, architecture) {
  const body = `<main class="wrap docs-index" id="main">
    <header class="docs-intro"><h1>Vesper documentation</h1>
      <p class="lead">Companion guides to all eight parts (Chapters 1–44 and Appendices A–B) of the 29 November 2026 Vesper specification. Start with the language guide and interactive tour, read <a href="chapter-01.html">Chapters 1–5</a> for core ownership and effects, and consult <a href="chapter-08.html">Chapters 8–10</a> and <a href="appendix-a.html">Appendix A</a> for the hybrid compiler, Stage 2 Wasm seed, and Lean 4.35 proof boundaries.</p>
      <div class="actions"><a class="button primary" href="../language.html">Start the language guide</a><a class="button" href="../tour/index.html">Take the guided tour</a><a class="button" href="reference.html">Read the specification online</a><a class="button" href="../vesper-specification.pdf">Download PDF</a></div>
    </header>
    <div class="catalog"><nav class="contents" aria-label="Browse by subject"><h2>Browse by subject</h2>
      <a href="#overview">Design overview</a>
      ${parts.map((name, i) => `<a href="#part-${i + 1}">${name}</a>`).join('')}
    </nav><div class="catalog-body">
      <section class="overview" id="overview"><h2>Design overview</h2>
        <p>When a storage engine appends a batch, who closes the write transaction if validation or WAL flushing fails? <a href="chapter-03.html">Four-axis modal ownership</a> makes that obligation explicit on every path. <a href="chapter-04.html">Second-class place projections</a> lend disjoint field trees and slice ranges without lifetime parameters. <a href="chapter-05.html">One-shot lexical effects</a> type failure, state, clocks, and suspension at call boundaries.</p>
        <p>Parts II–VII carry those contracts across the self-hosted hybrid compiler, <a href="chapter-11.html">Loom package and script confinement</a>, lexical regions, colorless fibers, <a href="chapter-tempest.html">Tempest</a> distributed fault injection, <a href="chapter-anvil.html">Anvil</a> hermetic test suites, kernel/enclave substrates, consensus, SQL/DBSP engines, and GPU/tensor compute. <a href="chapter-09.html">Prophecy-free Lean 4 extraction</a> and <a href="appendix-a.html">Appendix A</a> document what is mechanically proved today versus open design goals.</p>
        <p class="scope-note">Each chapter guide pairs a concise walkthrough with expandable technical details. Paths under <code>illustrative/</code> denote specification sketches rather than repository files. <a href="reference.html#overview">Eight-part architecture map</a> · <a href="${pdf('overview')}">Specification overview (PDF)</a> · <a href="${review}">Manuscript review notes</a></p>
        <details><summary>Browse the eight-part architecture map</summary>
          <div class="reference-table">${architecture}</div>
        </details>
      </section>
      ${parts.map((name, i) => `<section id="part-${i + 1}"><h2>${name}</h2><ul>${chapters.filter(c => c.part === i + 1).map(c => `<li><a href="${filename(c.id)}"><small>${label(c.id)}</small><strong>${escape(c.title)}</strong></a><p>${inline(c.blocks[0])}</p></li>`).join('')}</ul></section>`).join('')}
    </div></div>
    </main>`;
  return page('index.html', 'Explore the manuscript', 'Companion guides to all 44 chapters and 2 appendices of the Vesper language and platform specification.', body);
}

export async function buildDocs(root, out, architecture, referenceSections) {
  const source = await readFile(resolve(root, '../docs/manuscript/content.typ'), 'utf8');
  const outline = manuscriptOutline(source);
  const covered = new Set();
  const chapters = [];
  for (let part = 1; part <= parts.length; part++) {
    const lessons = await readFile(resolve(root, 'docs', `part-${part}.md`), 'utf8');
    chapters.push(...readLessons(lessons, part, outline, covered));
  }
  for (const id of outline.keys()) {
    if (!covered.has(id)) throw new Error(`Missing documentation for manuscript ${id}`);
  }
  for (const chapter of chapters) {
    for (const entry of [chapter, ...chapter.sections]) {
      if (!entry.blocks.length) throw new Error(`Empty lesson ${entry.id}`);
    }
  }
  const dir = resolve(out, 'docs');
  const models = await modelIndex(root);
  await mkdir(dir, { recursive: true });
  await writeFile(resolve(dir, 'index.html'), homepage(chapters, architecture));
  for (const [i, chapter] of chapters.entries()) {
    await writeFile(resolve(dir, filename(chapter.id)), article(chapter, chapters[i - 1], chapters[i + 1], models));
  }
  return { pages: chapters.map(chapter => `docs/${filename(chapter.id)}`), topics: chapterTopics(chapters, referenceSections) };
}

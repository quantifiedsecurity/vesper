const broker = prefix => `<figure class="worked-figure broker-figure">
  <figcaption>What can one call change?</figcaption>
  <pre tabindex="0"><code data-lang="vesper">// Callee
fn append(inout broker.{index, metrics}: Broker, in config: u64)</code></pre>
  <pre tabindex="0"><code data-lang="vesper">// Caller
append(inout broker, in broker.config);</code></pre>
  <table aria-label="Broker fields before and after append">
    <thead><tr><th scope="col">Field</th><th scope="col">Loan</th><th scope="col">Before</th><th scope="col">After</th></tr></thead>
    <tbody>
      <tr><th scope="row"><code>index</code></th><td><code>inout</code><small>Read + write</small></td><td>1</td><td><strong data-index>42</strong></td></tr>
      <tr><th scope="row"><code>metrics</code></th><td><code>inout</code><small>Read + write</small></td><td>0</td><td><strong>1</strong></td></tr>
      <tr><th scope="row"><code>config</code></th><td><code>in</code><small>Read only</small></td><td data-config>41</td><td data-config>41</td></tr>
    </tbody>
  </table>
  <p><code>append</code> adds <code>config</code> into <code>index</code> and increments <code>metrics</code> while reading <code>broker.config</code> through a disjoint shared loan.</p>
  <label class="broker-control" hidden>Try a starting <code>config</code>
    <select><option>0</option><option>8</option><option selected>41</option></select>
  </label>
  <span class="sr-only" role="status"></span>
  <label data-overlap-toggle hidden><input type="checkbox"> Show an overlapping loan</label>
  <div data-overlap>
    <pre tabindex="0"><code data-lang="vesper">// Two exclusive parameters
fn transfer(inout broker.{index}: Broker, inout other: u64)
transfer(inout broker, inout broker.index);</code></pre>
    <p><strong>E0301</strong> · Both arguments claim exclusive write authority over <code>broker.index</code>.
    <a href="${prefix}tour/find-a-conflicting-loan.html">Repair the loan in the tour</a>.</p>
  </div>
  <details class="loan-map"><summary>Trace the two field loans</summary><!-- diagram:field-loans --></details>
</figure>`;

function flow(caption, stages) {
  return `<figure class="worked-figure"><figcaption>${caption}</figcaption>
    <ol class="value-flow">${stages.map(([name, value]) =>
      `<li><span>${name}</span><strong>${value}</strong></li>`).join('')}</ol></figure>`;
}

function expansion(macro) {
  return `<figure class="worked-figure"><figcaption>From macro call to evaluated result</figcaption>
    <ol class="value-flow expansion">
      <li><span>Written</span><pre tabindex="0"><code data-lang="vesper">${macro}!(41)</code></pre></li>
      <li><span>Expanded</span><pre tabindex="0"><code data-lang="vesper">wrapping_add(41, 1)</code></pre></li>
      <li><span>Evaluated</span><strong>42</strong></li>
    </ol></figure>`;
}

export const figures = {
  broker,
  'ownership-modes': `<figure class="worked-figure mode-figure">
    <figcaption>What can an owner do?</figcaption>
    <table aria-label="Ownership rules by mode">
      <thead><tr><th scope="col">Mode</th><th scope="col">Copy</th><th scope="col">Move</th><th scope="col">Drop unused</th></tr></thead>
      <tbody>
        <tr><th scope="row"><code>copy</code></th><td>Yes</td><td>Yes</td><td>Yes</td></tr>
        <tr><th scope="row"><code>affine</code></th><td>No</td><td>Yes</td><td>Yes</td></tr>
        <tr><th scope="row"><code>linear</code></th><td>No</td><td>Yes</td><td>No</td></tr>
      </tbody>
    </table>
    <p>Moving a linear binding transfers its exact-once obligation to the new owner, which must consume it or transfer it onward on every path.</p>
  </figure>`,
  ownership: '<!-- diagram:linear-transaction -->',
  exit: flow('One return value across evaluator and OS process exit', [
    ['Vesper i64', '−1'], ['Low eight bits', '1111 1111'], ['POSIX exit status', '255'],
  ]),
  'pulse-guide': '<p><a href="../docs/chapter-15.html#section-15-4">Read how Pulse schedules fibers, worker threads, and structured nurseries</a>.</p>',
  resume: '<!-- diagram:effect-resumption -->',
  'clock-test': flow('Deterministic clock injection via one-shot resumption', [
    ['Callee performs', 'Clock::now()'], ['Handler resumes', '100'], ['Deadline reached', 'true'],
  ]),
  'guide-expansion': expansion('addone'),
  'tour-expansion': expansion('next_seat'),
};

const diagrams = {
  'continuation-fission': ["Proposed continuation fission", "Normal execution preserves linear obligations on the stack, while the proposed abort continuation runs explicit reaper clauses or seals DMA buffers into quarantine escrow.", 324],
  'compiler-pipeline': ["Five-stage hybrid compiler and verification pipeline", "Source lowers through lossless CST parsing, Forge/Pact elaboration, Place IR capability checking, and witness-emitting optimization into native/Wasm codegen and Lean 4.35 extraction.", 372],
  'lean-extraction': ["Prophecy-free Lean 4 model extraction", "Second-class inout projections translate to pure state-returning functions and EffM trees, replayed in a fresh kernel by Audit.lean and externally checked by Logos.", 336],
  'aosoa-tile-layout': ["AoS, SoA, and tiled(N) AoSoA memory layouts", "Contrasts interleaved AoS records, split SoA arrays, and SIMD-aligned hot-field tiles paired with separate cold metadata planes.", 356],
  'pulse-nursery-dma': ["Pulse structured nurseries and DMA buffer custody", "Child fibers join before lexical nursery exit so stack loans stay valid without Pin; kernel DMA buffers stay owned until completion.", 356],
  'wire-struct-layout': ["Padding-free wire struct layout and FFI boundary", "Byte-exact 12-byte wire header with explicit endianness alongside optional MPK/POE protection-domain transitions.", 344],
  'lens-early-cutoff': ["Lens MIF early-cutoff incremental checking", "Body-only edits re-check the local function while unchanged mif:blake3 interface digests prevent downstream package invalidation.", 336],
  'chrono-flight-recorder': ["Chrono effect-boundary flight recording", "Compact .vchrono capsules log non-deterministic effect completions between periodic snapshots for deterministic reverse-step replay.", 340],
  'silicon-lifo-mmio': ["Silicon LIFO interrupt guards and typestate DMA", "Stack-ordered lifo IrqGuard restoration and linear ownership transfer of a DMA buffer across CPU and peripheral states.", 356],
  'aegis-bounce-grant': ["Aegis single-fetch bounce copy across enclave memory", "Host-shared untrusted ring bytes copy once into private encrypted guest pages before validation, eliminating double-fetch TOCTOU windows.", 336],
  'warp-umem-rings': ["Warp AF_XDP UMEM linear frame lifecycle", "A linear UMEM frame token circulates across Fill, Rx, Tx, and Completion rings without drop or double-free.", 348],
  'flux-dbsp-circuit': ["Flux incremental DBSP join and frontier compaction", "Delta Z-Set batches join against indexed state, consolidate canceling weights, and advance compaction frontiers.", 336],
  'ignis-render-graph': ["Ignis substructural render-graph barrier synthesis", "Pass signatures declare in, inout, and out attachment projections from which backend D3D12, Vulkan 1.4, and Metal 4 barriers are derived.", 340],
  'tensor-kv-paged': ["Tensor grouped-query attention and Paged-KV leases", "Symbolic head-group ratios check at compile time while linear KvPageLease tokens govern physical KV-cache blocks.", 352],
  'metatheory-map': ["Lean 4.35 metatheory and codegen proof modules", "Map of mechanized calculi spanning closures, polymorphism, mutable places, ghost erasure, verified codegen flow validation, and Logos external replay.", 368],
  'prism-cad-grid': ["CAD construction geometry of the Vesper prism", "Exact geometric construction grid showing outer rays, three modal blades, and monochrome-safe separation channels.", 356],
  'field-loans': ['Disjoint field-tree loans on one Broker record', 'An exclusive inout projection covers index and metrics while a concurrent shared in loan reads config.', 260],
  'linear-transaction': ['Exact-once exits of a linear WriteTxn', 'Both commit and abort consume sink self; exiting scope with a live transaction fails with E0302.', 296],
  'effect-resumption': ['One-shot lexical effect request and resumption', 'Ask::ask() suspends to the enclosing handler, which resumes once with 20, receives 21 at return, and doubles the final result to 42.', 340],
  'macro-substitution': ['Hygienic Forge macro expansion', 'The call passes 41 into $x:expr, expanding addone!(41) into wrapping_add(41, 1) and evaluating to 42.', 312],
};

export function insertFigures(html, prefix = '') {
  return html.replace(/<!-- figure:([\w-]+) -->/g, (_, name) => {
    if (!Object.hasOwn(figures, name)) throw new Error(`Unknown figure: ${name}`);
    const figure = figures[name];
    return typeof figure === 'function' ? figure(prefix) : figure;
  }).replace(/<!-- diagram:([\w-]+) -->/g, (_, name) => {
    const [title, description, height] = diagrams[name];
    const url = `${prefix}diagrams/${name}.svg`;
    return `<figure class="teaching-diagram"><figcaption>${title}</figcaption>
      <img src="${url}" width="560" height="${height}" loading="lazy" alt="${description}">
      <a href="${url}">Open full-size diagram<span class="sr-only"> · ${title}</span></a></figure>`;
  });
}

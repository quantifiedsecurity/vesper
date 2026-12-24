// Interactive Workbenches: Hygienic Macro Stepper, Multi-Target SIMD Compiler Explorer & Arena/Layout Lab.
import { traceProgram } from './vesper-trace.js';
import { lowerSimdToTargets, simulateSimdKernel, classifyFunctionCapabilities } from './compiler-explorer.js';
import { computeStructLayout, renderArenaByteSlab, renderStructByteBar } from './layout-explorer.js';
import { MACRO_PRESETS, SIMD_PRESET, mountProjectionExplorer, mountEffectRouterExplorer } from './explorers-extra.js';

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function pill(text, tone = 'neutral') {
  return el('span', `dbg-pill dbg-pill-${tone}`, text);
}

function mountMacroExplorer(host, request) {
  let presetIdx = 0;
  let code = MACRO_PRESETS[0].code;
  let trace = traceProgram(code);
  let stepIdx = 0;
  let stage2Out = null;

  const topBar = el('div', 'exp-toolbar');
  const editorDetails = el('details', 'exp-editor-box');
  const editorSum = el('summary', '', 'Edit Vesper sugar source & re-trace');
  const textarea = el('textarea', 'exp-textarea');
  textarea.rows = 12;
  textarea.spellcheck = false;
  textarea.value = code;
  const applyBtn = el('button', 'dbg-ctrl is-selected', 'Re-Trace Program');
  editorDetails.append(editorSum, textarea, applyBtn);

  const transport = el('div', 'dbg-transport');
  const body = el('div', 'exp-body');
  host.append(topBar, editorDetails, transport, body);

  function retrace(newCode) {
    code = newCode;
    textarea.value = code;
    trace = traceProgram(code);
    stage2Out = null;
    const firstMacro = trace.steps?.findIndex(s => s.expansionId);
    stepIdx = firstMacro > 0 ? firstMacro - 1 : 0;
    render();
  }

  applyBtn.onclick = () => retrace(textarea.value);

  function skipCurrentMacro() {
    if (!trace?.steps?.length) return;
    const cur = trace.steps[stepIdx]?.expansionId || trace.steps[stepIdx + 1]?.expansionId;
    if (!cur) {
      stepIdx = Math.min(trace.steps.length - 1, stepIdx + 1);
    } else {
      let i = stepIdx + 1;
      while (i < trace.steps.length - 1 && trace.steps[i].expansionId === cur) i++;
      stepIdx = i;
    }
    render();
  }

  function render() {
    topBar.replaceChildren();
    MACRO_PRESETS.forEach((p, idx) => {
      const b = el('button', `dbg-ctrl ${presetIdx === idx ? 'is-selected' : ''}`, p.label);
      b.onclick = () => { presetIdx = idx; retrace(p.code); };
      topBar.append(b);
    });
    if (request) {
      const vBtn = el('button', 'dbg-ctrl', stage2Out ? 'Stage-2 Verified' : 'Verify Stage-2 Expand');
      vBtn.onclick = async () => {
        stage2Out = 'Running Stage-2 @vesper/sugar expander...';
        render();
        const res = await request(code, 'expand');
        stage2Out = res?.output || '(no output)';
        render();
      };
      topBar.append(vBtn);
    }

    transport.replaceChildren();
    const steps = trace?.steps || [];
    const step = steps[stepIdx];
    const addBtn = (lbl, fn, dis, cls = '') => {
      const b = el('button', `dbg-ctrl ${cls}`.trim(), lbl);
      b.disabled = dis;
      b.onclick = fn;
      transport.append(b);
    };
    addBtn('|<', () => { stepIdx = 0; render(); }, stepIdx <= 0);
    addBtn('< Back', () => { stepIdx = Math.max(0, stepIdx - 1); render(); }, stepIdx <= 0);
    addBtn('Step Into Sugar >', () => { stepIdx = Math.min(steps.length - 1, stepIdx + 1); render(); }, stepIdx >= steps.length - 1, 'dbg-ctrl-macro is-selected');
    addBtn('Skip Macro >>', skipCurrentMacro, stepIdx >= steps.length - 1, 'dbg-ctrl-macro');
    addBtn('>|', () => { stepIdx = Math.max(0, steps.length - 1); render(); }, stepIdx >= steps.length - 1);
    transport.append(pill(`Step ${steps.length ? stepIdx + 1 : 0} / ${steps.length}`, 'neutral'));
    if (step?.expansionId) {
      transport.append(pill(`Inside sugar ${step.sugarName} #${step.expansionId} (from L${step.sugarCallLine})`, 'accent'));
    }

    body.replaceChildren();
    if (!trace.ok) {
      body.append(el('div', 'exp-verdict is-err', trace.error || 'Parse/trace error'));
      return;
    }

    const activeSite = step?.expansionId ? trace.expansionSites?.find(s => s.id === step.expansionId) : trace.expansionSites?.[0];
    const codeGrid = el('div', 'dbg-grid');

    const surfCard = el('div', 'dbg-card');
    surfCard.append(el('div', 'dbg-card-head', 'Surface Vesper Code (Macro Call Site)'));
    const surfBox = el('div', 'dbg-exp-code');
    code.replace(/\n$/, '').split('\n').forEach((lnTxt, idx) => {
      const ln = idx + 1;
      const isCall = trace.expansionSites?.some(s => s.callLine === ln);
      const row = el('div', `dbg-exp-line ${step?.line === ln ? 'is-active' : ''} ${isCall ? 'in-site' : ''}`);
      row.append(el('span', 'dbg-exp-num', String(ln)), el('code', 'dbg-exp-txt', lnTxt || ' '));
      row.onclick = () => {
        const hit = steps.findIndex(s => s.line === ln);
        if (hit >= 0) { stepIdx = hit; render(); }
      };
      surfBox.append(row);
    });
    surfCard.append(surfBox);

    const expCard = el('div', 'dbg-card');
    expCard.append(el('div', 'dbg-card-head', 'Expanded Hygienic Code (Click Any Line to Jump)'));
    const expBox = el('div', 'dbg-exp-code');
    (trace.expandedSource || '').split('\n').forEach((lnTxt, idx) => {
      const ln = idx + 1;
      const inSite = Boolean(activeSite && ln >= activeSite.expStartLine && ln <= activeSite.expEndLine);
      const row = el('div', `dbg-exp-line ${step?.expLine === ln ? 'is-active' : ''} ${inSite ? 'in-site' : ''}`);
      row.append(el('span', 'dbg-exp-num', String(ln)), el('code', 'dbg-exp-txt', lnTxt || ' '));
      row.onclick = () => {
        const hit = steps.findIndex(s => s.expLine === ln);
        if (hit >= 0) { stepIdx = hit; render(); }
      };
      expBox.append(row);
    });
    expCard.append(expBox);
    codeGrid.append(surfCard, expCard);
    body.append(codeGrid);

    const stateGrid = el('div', 'dbg-grid');
    const frameCard = el('div', 'dbg-card');
    frameCard.append(el('div', 'dbg-card-head', `Live Stack & Hygienic Gensym Locals (${step?.event || ''})`));
    const topFrame = step?.frames?.[step.frames.length - 1];
    const varsBox = el('div', 'dbg-fields');
    for (const b of (topFrame?.bindings || [])) {
      const r = el('div', 'dbg-field-row');
      r.append(el('code', 'dbg-field-name', b.name), pill('surface local', 'copy'), el('code', 'dbg-field-val', b.tree.display));
      varsBox.append(r);
    }
    for (const hb of (topFrame?.hygienicBindings || [])) {
      const r = el('div', 'dbg-field-row');
      r.append(el('code', 'dbg-field-name', hb.name), pill(hb.hygieneKind, 'accent'), el('code', 'dbg-field-val', hb.tree.display));
      varsBox.append(r);
    }
    if (!varsBox.childNodes.length) varsBox.append(el('div', 'dbg-subtle', 'No locals bound at this step yet.'));
    frameCard.append(varsBox);

    const metaCard = el('div', 'dbg-card');
    metaCard.append(el('div', 'dbg-card-head', 'Metavariable Captures, Gensyms & Output'));
    const metaBox = el('div', 'dbg-fields');
    if (activeSite) {
      for (const c of (activeSite.captures || [])) {
        const r = el('div', 'dbg-field-row');
        r.append(el('code', 'dbg-field-name', `${c.name}:${c.frag}`), el('code', 'dbg-field-val', c.code));
        metaBox.append(r);
      }
      for (const g of (activeSite.hygiene || [])) {
        const r = el('div', 'dbg-field-row');
        r.append(el('code', 'dbg-field-name', g.orig), pill(g.kind === 'arg_hoist' ? 'hoist ->' : 'gensym ->', 'ghost'), el('code', 'dbg-field-val', g.renamed));
        metaBox.append(r);
      }
    }
    const outRow = el('div', 'dbg-field-row');
    outRow.append(el('code', 'dbg-field-name', 'result'), el('code', 'dbg-field-val', (step?.stdout || '').trim() || trace.output || '(running)'));
    metaBox.append(outRow);
    metaCard.append(metaBox);
    if (stage2Out) metaCard.append(el('pre', 'exp-mini-code', stage2Out));
    stateGrid.append(frameCard, metaCard);
    body.append(stateGrid);
  }

  retrace(code);
}

function mountSimdCompilerExplorer(host, request) {
  let profile = 'Baseline128';
  let opMode = 'eq_count';
  let needle = 36;
  let maskHi = 10;
  let arch = 'avx2';
  let hoverLine = null;
  let code = SIMD_PRESET;
  let wasmOut = { lean: null, check: null };

  const controls = el('div', 'exp-toolbar');
  const body = el('div', 'exp-body');
  host.append(controls, body);

  function render() {
    const width = profile === 'Avx2' ? 32 : 16;
    if (maskHi > width) maskHi = width;
    controls.replaceChildren();

    for (const [p, lbl] of [['Baseline128', 'Baseline128 (128-bit · 16 x u8)'], ['Avx2', 'Avx2 (256-bit · 32 x u8)']]) {
      const b = el('button', `dbg-ctrl ${profile === p ? 'is-selected' : ''}`, lbl);
      b.onclick = () => { profile = p; if (p === 'Avx2' && maskHi === 10) maskHi = 22; render(); };
      controls.append(b);
    }

    const modeSel = el('select', 'dbg-select');
    for (const [v, lbl] of [['eq_count', 'simd_eq + active_mask + count_ones'], ['add_clamp', 'Masked Saturating Add'], ['xor_reduce', 'Masked bit_xor + reduce_xor']]) {
      const o = el('option', '', lbl);
      o.value = v;
      if (v === opMode) o.selected = true;
      modeSel.append(o);
    }
    modeSel.onchange = () => { opMode = modeSel.value; render(); };
    controls.append(modeSel);

    const mkSlider = (labelTxt, min, max, val, onVal) => {
      const wrap = el('label', 'exp-ctrl-group', `${labelTxt}: ${val} `);
      const inp = el('input');
      inp.type = 'range';
      inp.min = String(min);
      inp.max = String(max);
      inp.value = String(val);
      inp.oninput = () => onVal(Number(inp.value));
      wrap.append(inp);
      return wrap;
    };
    controls.append(
      mkSlider('Needle', 0, 127, needle, v => { needle = v; render(); }),
      mkSlider('Active Mask hi', 0, width, maskHi, v => { maskHi = v; render(); }),
    );

    body.replaceChildren();
    const sim = simulateSimdKernel({ profile, needle, maskLo: 0, maskHi, opMode });
    const regCard = el('div', 'dbg-card');
    const rHead = el('div', 'dbg-card-head');
    rHead.append(
      el('code', 'dbg-fn-name', `${sim.profile} Register File (${sim.bits}-bit · ${sim.width} lanes)`),
      pill('eff [Isa[P]] discharged', 'accent'),
      pill('0 heap allocs', 'copy'),
    );
    regCard.append(rHead);
    const laneGrid = el('div', 'ce-lane-grid');
    for (let i = 0; i < sim.width; i++) {
      const cell = el('div', `ce-lane ${sim.hitMask[i] ? 'is-active' : 'is-masked'}`);
      cell.append(
        el('span', 'ce-lane-idx', `L${i}`),
        el('code', 'ce-lane-val', String(sim.data[i])),
        el('span', 'ce-lane-bit', sim.activeMask[i] ? `->${sim.outLanes[i]}` : 'off'),
      );
      laneGrid.append(cell);
    }
    regCard.append(laneGrid, el('div', 'ce-simd-summary', sim.scalarSummary));
    body.append(regCard);

    const tileCard = el('div', 'dbg-card');
    tileCard.append(el('div', 'dbg-card-head', '64-Byte L1 Cache-Line Utilization: AoS struct vs tiled(16) AoSoA'));
    const tileRows = el('div', 'dbg-fields');
    const aosBar = el('div', 'le-byte-bar');
    for (let k = 0; k < 4; k++) {
      const hot = el('div', 'le-byte-seg tone-teal', `x${k},vx${k} (8B)`);
      hot.style.flex = '8';
      const cold = el('div', 'le-byte-seg is-pad', `cold tag${k} (8B)`);
      cold.style.flex = '8';
      aosBar.append(hot, cold);
    }
    const tiledBar = el('div', 'le-byte-bar');
    const pureHot = el('div', 'le-byte-seg tone-teal', '16 contiguous hot x: f32 lanes in one 64B cache line (100% SIMD density, 0 gather)');
    pureHot.style.flex = '64';
    tiledBar.append(pureHot);
    tileRows.append(el('div', 'dbg-subtle', 'Standard AoS Particle (50% L1 bandwidth wasted on cold `tag: u64`, requires gather):'), aosBar);
    tileRows.append(el('div', 'dbg-subtle', 'Vesper `tiled(16) struct Particle` (hot `x`/`vx` tiled contiguously; cold `tag` out-of-band):'), tiledBar);
    tileCard.append(tileRows);
    body.append(tileCard);

    const lowered = lowerSimdToTargets(code);
    const trace = traceProgram(code);
    const archTabs = el('div', 'ce-subtabs');
    for (const [id, lbl] of [
      ['avx2', 'x86_64 AVX2'],
      ['neon', 'AArch64 NEON'],
      ['sve2', 'Arm SVE2 (Scalable)'],
      ['rvv1', 'RISC-V RVV 1.0 (Scalable)'],
      ['wasm', 'Wasm SIMD128'],
      ['audit', 'Codex Zero-Heap Audit'],
      ['lean', 'Stage-2 Lean 4'],
    ]) {
      const b = el('button', `dbg-tab ${arch === id ? 'active' : ''}`, lbl);
      b.onclick = async () => {
        arch = id;
        if (id === 'lean' && !wasmOut.lean && request) {
          wasmOut.lean = 'Extracting Lean 4 proof model from Stage-2 WASM...';
          render();
          const res = await request(code, 'lean');
          wasmOut.lean = res?.output || '(unavailable)';
        }
        render();
      };
      archTabs.append(b);
    }
    body.append(archTabs);

    const split = el('div', 'dbg-grid');
    const srcCard = el('div', 'dbg-card');
    srcCard.append(el('div', 'dbg-card-head', 'Vesper Portable SIMD Source'));
    const srcBox = el('div', 'dbg-exp-code');
    const srcLines = code.replace(/\n$/, '').split('\n');
    srcLines.forEach((txt, i) => {
      const ln = i + 1;
      const row = el('div', `dbg-exp-line ${hoverLine === ln ? 'is-active' : ''}`);
      row.append(el('span', 'dbg-exp-num', String(ln)), el('code', 'dbg-exp-txt', txt || ' '));
      row.onmouseenter = () => { hoverLine = ln; render(); };
      srcBox.append(row);
    });
    srcCard.append(srcBox);

    const outCard = el('div', 'dbg-card');
    if (arch === 'audit') {
      outCard.append(el('div', 'dbg-card-head', 'Function Capability & Zero-Heap Classification'));
      for (const fn of (trace.declarations?.functions || [])) {
        const brow = el('div', 'ce-badge-row');
        brow.append(el('code', 'dbg-fn-name', `fn ${fn.name} `));
        for (const b of classifyFunctionCapabilities(fn, srcLines)) brow.append(pill(b.label, b.tone));
        outCard.append(brow);
      }
    } else if (arch === 'lean') {
      outCard.append(el('div', 'dbg-card-head', 'Stage-2 Compiler Lean 4 Verification Output'));
      outCard.append(el('pre', 'exp-mini-code', wasmOut.lean || 'Click tab with active WASM worker to extract Lean 4 output.'));
    } else {
      outCard.append(el('div', 'dbg-card-head', `Lowered ${arch.toUpperCase()} Vector Instructions (Hover to Cross-Highlight)`));
      const list = el('div', 'ce-asm-list');
      for (const ins of lowered[arch]) {
        const r = el('div', `ce-asm-row ${hoverLine === ins.srcLine ? 'is-hovered' : ''}`);
        r.append(pill(`L${ins.srcLine}`, 'accent'), el('code', 'ce-asm-op', ins.op), el('code', 'ce-asm-args', ins.args), el('span', 'ce-asm-cmt', `// ${ins.comment}`));
        r.onmouseenter = () => { hoverLine = ins.srcLine; render(); };
        list.append(r);
      }
      outCard.append(list);
    }
    split.append(srcCard, outCard);
    body.append(split);
  }

  render();
}

function mountMemoryArenaExplorer(host) {
  let state = { capacity: 256, used: 0, peak: 0, nextSlot: 1, nextCp: 1, slots: [], checkpoints: [], diag: null, log: ['region r: 256 {'] };
  let layoutIdx = 0;

  const LAYOUT_PRESETS = [
    {
      label: '1. Standard Aligned Struct (24 B, 9 B pad)',
      source: 'struct PacketMeta { flag: u8, seq: u64, tag: u8, crc: u32 }',
      st: { name: 'PacketMeta', mode: 'copy', tiled: null, fields: [
        { name: 'flag', ty: 'u8' }, { name: 'seq', ty: 'u64' }, { name: 'tag', ty: 'u8' }, { name: 'crc', ty: 'u32' },
      ] },
      note: 'Natural alignment inserts 7 B before `seq: u64`, 3 B before `crc: u32`, and 0/2 B tail stride -> 24 B total (2 structs per 64B L1 line).',
    },
    {
      label: '2. Reordered / Packed Fields (16 B, 2 B pad)',
      source: 'struct PacketDense { seq: u64, crc: u32, flag: u8, tag: u8 }',
      st: { name: 'PacketDense', mode: 'copy', tiled: null, fields: [
        { name: 'seq', ty: 'u64' }, { name: 'crc', ty: 'u32' }, { name: 'flag', ty: 'u8' }, { name: 'tag', ty: 'u8' },
      ] },
      note: 'Ordering 8B -> 4B -> 1B -> 1B shrinks the exact same fields from 24 B to 16 B (4 structs per 64B L1 line, +100% cache density).',
    },
    {
      label: '3. wire copy struct Header (14 B, 0 pad / E0810 verified)',
      source: 'wire copy struct WireFrame { flag: u8, seq: u64be, tag: u8, crc: u32be }',
      st: { name: 'WireFrame', mode: 'copy', tiled: null, fields: [
        { name: 'flag', ty: 'u8' }, { name: 'seq', ty: 'u64be' }, { name: 'tag', ty: 'u8' }, { name: 'crc', ty: 'u32be' },
      ] },
      note: '`wire struct` uses explicit endianness (`u64be`, `u32be`) and alignment 1 with zero implicit padding (`E0810` rejects implicit pad bytes).',
    },
    {
      label: '4. @sentinel_packed Niche Option (8 B vs 16 B)',
      source: 'struct NicheOption { raw_nonzero_or_zero_none: u64, proof: ghost Unit }',
      st: { name: 'NicheOption', mode: 'copy', tiled: null, fields: [
        { name: 'nonzero_or_sentinel_0', ty: 'u64' }, { name: 'erased_invariant', ty: 'ghost Unit', isGhost: true },
      ] },
      note: '`@sentinel_packed` stores `None` inside the uninhabited `0` bit-pattern of `NonZeroU64` (8 B total instead of 16 B tagged Option; `ghost` fields occupy 0 B).',
    },
  ];

  const bar = el('div', 'exp-toolbar');
  const body = el('div', 'exp-body');
  host.append(bar, body);

  function alloc(kind, size, align, exprText) {
    state.diag = null;
    const aligned = Math.ceil(state.used / align) * align;
    if (aligned + size > state.capacity) {
      state.diag = { ok: false, code: 'ArenaFull', text: `Allocation of ${size} B at +0x${aligned.toString(16).toUpperCase()} exceeds 256 B arena capacity.` };
      render();
      return;
    }
    const id = state.nextSlot++;
    state.slots.push({ slotId: id, kind, offset: aligned, size, status: 'live', value: exprText });
    state.used = aligned + size;
    state.peak = Math.max(state.peak, state.used);
    state.log.push(`    let s${id} = ${exprText}; // +0x${aligned.toString(16).toUpperCase()} (${size} B)`);
    render();
  }

  function pinCp() {
    state.diag = null;
    const id = state.nextCp++;
    state.checkpoints.push({ cpId: id, offset: state.used, status: 'active' });
    state.log.push(`    let wm${id} = r.checkpoint(); // pinned @ ${state.used} B`);
    render();
  }

  function rewindTop() {
    const active = state.checkpoints.filter(c => c.status === 'active');
    if (!active.length) {
      state.diag = { ok: false, code: 'NoWatermark', text: 'Pin a watermark with r.checkpoint() before calling r.rewind(wm).' };
      render();
      return;
    }
    const top = active[active.length - 1];
    top.status = 'rewound';
    state.used = top.offset;
    for (const s of state.slots) {
      if (s.status === 'live' && s.offset >= top.offset) s.status = 'rewound';
    }
    state.diag = { ok: true, code: 'O(1) Rewind', text: `Rewound bump cursor to Watermark #${top.cpId} (+0x${top.offset.toString(16).toUpperCase()}) in a single pointer store; zero destructors or free-list walks.` };
    state.log.push(`    r.rewind(sink wm${top.cpId}); // cursor -> ${top.offset} B`);
    render();
  }

  function triggerE0315() {
    const active = state.checkpoints.filter(c => c.status === 'active');
    if (active.length < 2) {
      pinCp();
      alloc('box', 8, 8, 'r.box(42_i64)');
      pinCp();
    }
    const curActive = state.checkpoints.filter(c => c.status === 'active');
    const older = curActive[0];
    const newer = curActive[curActive.length - 1];
    state.diag = {
      ok: false,
      code: 'E0315',
      text: `LIFO Watermark Violation: rewinding older wm${older.cpId} (@ ${older.offset} B) while newer linear wm${newer.cpId} (@ ${newer.offset} B) is still live is statically rejected with E0315.`,
    };
    render();
  }

  function triggerE0324() {
    state.diag = {
      ok: false,
      code: 'E0324',
      text: 'Region Escape Refusal: `RegionRef[r, T]` / `RegionBox[r, T]` carries phantom brand `r` and cannot be returned from `region r { ... }` or stored into an outer heap container (`E0324`).',
    };
    render();
  }

  function resetArena() {
    state = { capacity: 256, used: 0, peak: 0, nextSlot: 1, nextCp: 1, slots: [], checkpoints: [], diag: null, log: ['region r: 256 {'] };
    render();
  }

  function render() {
    bar.replaceChildren();
    const btns = [
      ['+ r.box(i64) (8B)', () => alloc('box', 8, 8, 'r.box(99_i64)'), 'is-selected'],
      ['+ r.slice(u32, 6) (24B)', () => alloc('slice', 24, 4, 'r.slice_fill(6, 7_u32)'), ''],
      ['+ r.box([u8; 32]) (32B)', () => alloc('buf', 32, 8, 'r.box([0_u8; 32])'), ''],
      ['Pin r.checkpoint()', pinCp, ''],
      ['Rewind Top (O(1))', rewindTop, ''],
      ['Demo E0315 (Out-of-Order)', triggerE0315, ''],
      ['Demo E0324 (Escape)', triggerE0324, ''],
      ['Reset Arena', resetArena, ''],
    ];
    for (const [lbl, fn, cls] of btns) {
      const b = el('button', `dbg-ctrl ${cls}`.trim(), lbl);
      b.onclick = fn;
      bar.append(b);
    }

    body.replaceChildren();
    if (state.diag) {
      const v = el('div', `exp-verdict ${state.diag.ok ? 'is-ok' : 'is-err'}`);
      v.append(pill(state.diag.code, state.diag.ok ? 'copy' : 'linear'), el('span', '', state.diag.text));
      body.append(v);
    }

    const arenaCard = el('div', 'dbg-card');
    const head = el('div', 'dbg-card-head');
    head.append(
      el('code', 'dbg-fn-name', 'Scoped Bump Arena `region r: 256` (64B L1 cache-line ticks)'),
      pill(`live slots: ${state.slots.filter(s => s.status === 'live').length}`, 'copy'),
      pill(`active LIFO watermarks: ${state.checkpoints.filter(c => c.status === 'active').length}`, 'amber'),
    );
    arenaCard.append(head, renderArenaByteSlab(state));
    arenaCard.append(el('pre', 'exp-mini-code', [...state.log.slice(-7), '} // O(1) lexical bulk release on scope exit'].join('\n')));
    body.append(arenaCard);

    const layCard = el('div', 'dbg-card');
    layCard.append(el('div', 'dbg-card-head', 'Static Struct, Wire Packet & Niche Byte-Layout Explorer'));
    const lTabs = el('div', 'ce-subtabs');
    LAYOUT_PRESETS.forEach((p, idx) => {
      const b = el('button', `dbg-tab ${layoutIdx === idx ? 'active' : ''}`, p.label);
      b.onclick = () => { layoutIdx = idx; render(); };
      lTabs.append(b);
    });
    const curL = LAYOUT_PRESETS[layoutIdx];
    const computed = computeStructLayout(curL.st, curL.source);
    layCard.append(
      lTabs,
      el('code', 'dbg-fn-name', `${curL.source}  // total=${computed.totalSize} B, align=${computed.align} B, pad=${computed.totalPadding} B, ${computed.perCacheLine}/64B L1`),
      renderStructByteBar(computed),
      el('div', 'dbg-subtle', curL.note),
    );
    body.append(layCard);
  }

  // Seed initial demo state so readers immediately see live & checkpointed blocks
  alloc('box', 8, 8, 'r.box(108_i64)');
  pinCp();
  alloc('slice', 24, 4, 'r.slice_fill(6, 1_u32)');
}

export function mountExplorers(doc, request) {
  const macroHost = doc.querySelector('[data-explorer="macro"]');
  if (macroHost) mountMacroExplorer(macroHost, request);
  const simdHost = doc.querySelector('[data-explorer="simd"]');
  if (simdHost) mountSimdCompilerExplorer(simdHost, request);
  const arenaHost = doc.querySelector('[data-explorer="arena"]');
  if (arenaHost) mountMemoryArenaExplorer(arenaHost);
  const projHost = doc.querySelector('[data-explorer="projection"]');
  if (projHost) mountProjectionExplorer(projHost);
  const effHost = doc.querySelector('[data-explorer="effects"]');
  if (effHost) mountEffectRouterExplorer(effHost);
}

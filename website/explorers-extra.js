// Presets and Interactive Language Explorers (Disjoint FieldTree Projections & Algebraic Effect Routing).

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function rich(tag, className, text) {
  const node = el(tag, className);
  const parts = String(text || '').split(/`([^`]+)`/g);
  parts.forEach((part, idx) => {
    if (!part) return;
    if (idx % 2 === 1) node.append(el('code', 'dbg-inline-code', part));
    else node.append(document.createTextNode(part));
  });
  return node;
}

function pill(text, tone = 'neutral') {
  return el('span', `dbg-pill dbg-pill-${tone}`, text);
}

function meta(text) {
  return el('span', 'dbg-meta', text);
}

export const MACRO_PRESETS = [
  {
    id: 'hygiene',
    label: '1. Hygienic gensym (no caller shadowing)',
    summary: 'Macro-introduced `total` becomes `total (hyg#1)` so caller `total = 1000` is never clobbered.',
    code: `sugar accumulate: call {
    rule (accumulate!($init:expr, $($x:expr),+)) => {
        {
            let mut total: i64 = $init;
            $(total = total +% $x;)+
            total
        }
    }
}

fn main() -> i64 {
    let total: i64 = 1000;
    let added: i64 = accumulate!(total -% 990, 20, 12);
    added
}
`,
  },
  {
    id: 'cbv',
    label: '2. Call-by-value hoisting and hygiene',
    summary: '`$val:expr` is hoisted into `$val (arg#1)` and template `cached` becomes `cached (hyg#1)` so side effects run once.',
    code: `sugar clamp_nonneg: call {
    rule (clamp_nonneg!($val:expr)) => {
        {
            let cached: i64 = $val;
            if cached < 0 { 0 } else { cached }
        }
    }
}

fn bump(inout counter: i64, delta: i64) -> i64 {
    counter = counter +% 1;
    delta *% 15
}

fn main() -> i64 {
    let mut calls: i64 = 0;
    let res: i64 = clamp_nonneg!(bump(inout calls, 3));
    res +% calls
}
`,
  },
  {
    id: 'multi',
    label: '3. Multi-site expansion and skip macro',
    summary: 'Step into `#1` or select `Skip macro` to jump across distinct hygienic expansion blocks.',
    code: `sugar weighted_pair: call {
    rule (weighted_pair!($a:expr, $b:expr, $w:expr)) => {
        {
            let scaled_a: i64 = $a *% $w;
            let scaled_b: i64 = $b *% $w;
            scaled_a +% scaled_b
        }
    }
}

fn main() -> i64 {
    let first: i64 = weighted_pair!(3, 4, 10);
    let second: i64 = weighted_pair!(1, 2, 5);
    first +% second
}
`,
  },
];

export const SIMD_PRESET = `tiled(16) struct Particle {
    hot x: f32,
    hot vx: f32,
    cold tag: u64,
}

fn count_matches[P: IsaProfile](needle: u8, hi: usize) -> u64 eff [Isa[P]] {
    let active: VMask[P, u8] = P::active_mask[u8](0, hi);
    let v_needle = VVec::splat[P, u8](needle);
    let sample = VVec::splat[P, u8](36_u8);
    let hits = sample.simd_eq(v_needle).and(active);
    widen_u64(sample.bit_xor(v_needle).reduce_xor()) +% hits.count_ones()
}

fn scan_dispatch(needle: u8, hi: usize) -> u64 eff [] {
    if Isa::supported[Avx2]() {
        count_matches[Avx2](needle, hi)
    } else if Isa::supported[Baseline128]() {
        count_matches[Baseline128](needle, hi)
    } else {
        0
    }
}
`;

const BROKER_PATHS = [
  { path: 'b', label: 'b (whole Broker)', mode: 'linear' },
  { path: 'b.net', label: 'b.net (NetState)', mode: 'linear' },
  { path: 'b.net.rx', label: 'b.net.rx (linear Socket)', mode: 'linear' },
  { path: 'b.net.tx', label: 'b.net.tx (linear Socket)', mode: 'linear' },
  { path: 'b.metrics', label: 'b.metrics (copy Metrics)', mode: 'copy' },
  { path: 'b.metrics.rx_packets', label: 'b.metrics.rx_packets (i64)', mode: 'copy' },
  { path: 'b.metrics.drops', label: 'b.metrics.drops (i64)', mode: 'copy' },
  { path: 'b.audit_tok', label: 'b.audit_tok (linear AuditToken)', mode: 'linear' },
];

function pathsOverlap(p1, p2) {
  return p1 === p2 || p1.startsWith(p2 + '.') || p2.startsWith(p1 + '.');
}

export function evaluateProjectionRule(slotA, slotB, crossAbort) {
  const overlap = pathsOverlap(slotA.path, slotB.path);
  const bothReadOnly = slotA.pass === 'in' && slotB.pass === 'in';
  if (overlap && !bothReadOnly) {
    return {
      ok: false,
      code: 'E0301',
      rule: '[T-CallProj] Disjoint place-tree rejection',
      detail: `Path \`${slotA.pass} ${slotA.path}\` overlaps \`${slotB.pass} ${slotB.path}\` along a root-to-leaf ancestor chain, and at least one projection mutates or consumes.`,
    };
  }
  const tokConsumedBeforeAbort = (slotA.path === 'b.audit_tok' || slotA.path === 'b') && slotA.pass === 'sink'
    || (slotB.path === 'b.audit_tok' || slotB.path === 'b') && slotB.pass === 'sink';
  if (crossAbort && !tokConsumedBeforeAbort) {
    return {
      ok: false,
      code: 'E0402',
      rule: '[T-AbortLinear] Linear obligation across abortable checkpoint',
      detail: `Unconsumed linear fields on \`b\` (including \`b.audit_tok\` and \`b.net.*\`) remain live across an abortable \`?\` or \`eff [Fail]\` checkpoint without an enclosing discharge handler.`,
    };
  }
  return {
    ok: true,
    code: 'OK',
    rule: '[T-CallProj] Disjoint sibling proof discharged',
    detail: overlap
      ? `Shared read-only \`in\` projections on \`${slotA.path}\` and \`${slotB.path}\` may alias safely with zero clones.`
      : `\`${slotA.pass} ${slotA.path}\` and \`${slotB.pass} ${slotB.path}\` occupy disjoint subtrees of \`FieldTree(b)\`; single-pointer call runs with zero defensive copies.`,
  };
}

export function mountProjectionExplorer(host) {
  let slotA = { path: 'b.net.rx', pass: 'inout' };
  let slotB = { path: 'b.metrics.rx_packets', pass: 'inout' };
  let crossAbort = false;

  const controls = el('div', 'exp-toolbar');
  const out = el('div', 'exp-body');
  host.append(controls, out);

  function makeSelect(options, current, onChange) {
    const sel = el('select', 'dbg-select');
    for (const opt of options) {
      const o = el('option', '', opt.label);
      o.value = opt.value;
      if (opt.value === current) o.selected = true;
      sel.append(o);
    }
    sel.onchange = () => onChange(sel.value);
    return sel;
  }

  function render() {
    controls.replaceChildren();
    const passOpts = ['in', 'inout', 'out', 'sink'].map(v => ({ value: v, label: v }));
    const pathOpts = BROKER_PATHS.map(p => ({ value: p.path, label: p.label }));

    const gA = el('label', 'exp-ctrl-group', 'Arg 1 ');
    gA.append(
      makeSelect(passOpts, slotA.pass, v => { slotA.pass = v; render(); }),
      makeSelect(pathOpts, slotA.path, v => { slotA.path = v; render(); }),
    );
    const gB = el('label', 'exp-ctrl-group', 'Arg 2 ');
    gB.append(
      makeSelect(passOpts, slotB.pass, v => { slotB.pass = v; render(); }),
      makeSelect(pathOpts, slotB.path, v => { slotB.path = v; render(); }),
    );
    const chkWrap = el('label', 'exp-ctrl-group');
    const chk = el('input');
    chk.type = 'checkbox';
    chk.checked = crossAbort;
    chk.onchange = () => { crossAbort = chk.checked; render(); };
    chkWrap.append(chk, rich('span', '', 'Follow with abortable `parse_header()?` (`eff [Fail]`)'));

    controls.append(gA, gB, chkWrap);

    out.replaceChildren();
    const verdict = evaluateProjectionRule(slotA, slotB, crossAbort);
    const banner = el('div', `exp-verdict ${verdict.ok ? 'is-ok' : 'is-err'}`);
    const bodyText = el('div', 'exp-verdict-body');
    bodyText.append(el('strong', '', `${verdict.rule} \u2014 `), rich('span', '', verdict.detail));
    banner.append(pill(verdict.code, verdict.ok ? 'copy' : 'linear'), bodyText);
    out.append(banner);

    const grid = el('div', 'dbg-grid');
    const treeCard = el('div', 'dbg-card');
    treeCard.append(rich('div', 'dbg-card-title', 'Borrow state across `FieldTree(b: linear Broker)`'));
    const treeList = el('div', 'exp-ftree');

    for (const node of BROKER_PATHS) {
      const hitA = pathsOverlap(node.path, slotA.path);
      const hitB = pathsOverlap(node.path, slotB.path);
      const conflict = hitA && hitB && !(slotA.pass === 'in' && slotB.pass === 'in');
      const depth = node.path.split('.').length - 1;
      const row = el('div', `exp-fnode ${conflict ? 'is-conflict' : hitA || hitB ? 'is-locked' : ''}`);
      row.style.paddingLeft = `${12 + depth * 16}px`;
      row.append(
        el('code', 'dbg-field-name', node.path),
        node.mode === 'linear' ? pill('linear', 'linear') : meta('copy'),
      );
      if (conflict) {
        row.append(pill(`conflict (${slotA.pass} vs ${slotB.pass})`, 'linear'));
      } else {
        if (node.path === slotA.path) row.append(pill(`arg 1: ${slotA.pass}`, slotA.pass === 'in' ? 'copy' : 'amber'));
        else if (hitA) row.append(meta(`via arg 1 (${slotA.pass})`));
        if (node.path === slotB.path) row.append(pill(`arg 2: ${slotB.pass}`, slotB.pass === 'in' ? 'copy' : 'amber'));
        else if (hitB) row.append(meta(`via arg 2 (${slotB.pass})`));
        if (!hitA && !hitB) row.append(meta('disjoint'));
      }
      treeList.append(row);
    }
    treeCard.append(treeList);

    const codeCard = el('div', 'dbg-card');
    codeCard.append(el('div', 'dbg-card-title', 'Synthesized call site and static proof'));
    const callCode = el('pre', 'exp-mini-code');
    const aSyntax = slotA.pass === 'in' ? slotA.path : `${slotA.pass} ${slotA.path}`;
    const bSyntax = slotB.pass === 'in' ? slotB.path : `${slotB.pass} ${slotB.path}`;
    callCode.textContent =
`fn step_broker(inout b: Broker) -> Result[Unit, Err] eff [Fail] {
    // Simultaneous projection check under [T-CallProj]:
    dispatch_pair(${aSyntax}, ${bSyntax});${crossAbort ? '\n    // Abortable checkpoint while remaining linear fields of b are live:\n    validate_frame()?;' : ''}
    Ok(())
}`;
    codeCard.append(callCode);
    grid.append(treeCard, codeCard);
    out.append(grid);
  }

  render();
}

export function mountEffectRouterExplorer(host) {
  let scenario = 'prod';
  const bar = el('div', 'exp-toolbar');
  const body = el('div', 'exp-body');
  host.append(bar, body);

  const SCENARIOS = [
    {
      id: 'prod',
      label: '1. Stored closure to prod handler (0-alloc tail resume)',
      ok: true,
      badge: '0 heap allocs',
      evReg: 'r15 / x28 -> EvidenceFrame(Audit -> prod_handler @ [rsp-0x28])',
      summary: 'A struct field `hook: fn(i64) -> i64 eff [Audit]` constructed outside any handler dynamically resolves `Audit::record` to the active call-site `handle` frame via the pinned evidence register (`r15` on x86_64, `x28` on AArch64). Because `resume(x + 100)` is in tail position, it compiles to a direct C-ABI function pointer call with zero continuation heap allocation.',
      output: 'invoke_plugin(p, 7) under prod Audit handler => 107',
      code: `effect Audit { fn record(code: i64) -> i64; }
struct Plugin { hook: fn(i64) -> i64 eff [Audit] }

// Constructed with NO handler in scope:
let p = Plugin { hook: fn(x: i64) -> i64 eff [Audit] { perform Audit::record(x) } };

// Dynamically routed at call site via pinned EvidenceVector register:
let out = handle (p.hook)(7) with Audit {
    record(code) => resume(code + 100) // tail-resumptive -> direct call
};`,
    },
    {
      id: 'mock',
      label: '2. Same stored closure to mock handler swap',
      ok: true,
      badge: 'Dynamic evidence swap',
      evReg: 'r15 / x28 -> EvidenceFrame(Audit -> mock_handler @ [rsp-0x28])',
      summary: 'Re-invoking the exact same `Plugin` instance inside a test `handle` swaps only the thread-local `EvidenceVector` entry for `Audit`. No closure reallocation, vtable indirection, or struct mutation occurs.',
      output: 'invoke_plugin(p, 7) under mock Audit handler => 70',
      code: `// Exact same p.hook binary closure pointer, new lexical handler frame:
let mocked = handle (p.hook)(7) with Audit {
    record(code) => resume(code * 10)
};`,
    },
    {
      id: 'e0403',
      label: '3. Escaping handler capture refusal (E0403)',
      ok: false,
      badge: 'E0403',
      evReg: 'Static refusal: stack prompt frame cannot outlive handle scope',
      summary: 'If a closure captures a scoped handler capability bound by an enclosing `handle` and attempts to escape inside a returned struct or heap `Box`, Vesper rejects it statically with `E0403` rather than risking a dangling stack prompt pointer. Declare `eff [Audit]` on the stored function type instead so callers supply the handler at invocation time.',
      output: 'error[E0403]: closure capturing scoped handler frame for Audit cannot escape handle block',
      code: `let leaked = handle {
    // Attempt to freeze inner stack handler frame & return it outward:
    Plugin { hook: fn(x: i64) -> i64 eff [Audit] { perform Audit::record(x) } }
} with Audit {
    record(c) => resume(c)
}; // <-- E0403 if closure captures a local scoped prompt token`,
    },
  ];

  function render() {
    bar.replaceChildren();
    for (const s of SCENARIOS) {
      const b = el('button', `dbg-ctrl ${scenario === s.id ? 'is-selected' : ''}`, s.label);
      b.onclick = () => { scenario = s.id; render(); };
      bar.append(b);
    }
    const cur = SCENARIOS.find(s => s.id === scenario);
    body.replaceChildren();

    const banner = el('div', `exp-verdict ${cur.ok ? 'is-ok' : 'is-err'}`);
    banner.append(pill(cur.badge, cur.ok ? 'copy' : 'linear'), rich('div', 'exp-verdict-body', cur.summary));
    body.append(banner);

    const grid = el('div', 'dbg-grid');
    const stackCard = el('div', 'dbg-card');
    stackCard.append(el('div', 'dbg-card-title', 'Runtime evidence vector and stack frame topology'));
    const frames = el('div', 'dbg-fields');
    for (const [k, v] of [
      ['Evidence register', cur.evReg],
      ['Closure representation', '{ code_ptr: fn_ptr, env_ptr: 0x0 } (16 B, handler-agnostic)'],
      ['Continuation cost', cur.ok ? '0 B heap (tail-resumptive direct call)' : 'Blocked at compile time (E0403)'],
      ['Observed result', cur.output],
    ]) {
      const r = el('div', 'dbg-field-row');
      r.append(el('code', 'dbg-field-name', k), el('code', 'dbg-field-val', v));
      frames.append(r);
    }
    stackCard.append(frames);

    const codeCard = el('div', 'dbg-card');
    codeCard.append(el('div', 'dbg-card-title', 'Vesper source pattern'));
    codeCard.append(el('pre', 'exp-mini-code', cur.code));
    grid.append(stackCard, codeCard);
    body.append(grid);
  }

  render();
}

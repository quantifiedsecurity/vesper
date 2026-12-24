// Interactive Vesper Step-Debugger & Memory/Ownership Inspector UI component.
import { traceProgram } from './vesper-trace.js';

const KIND_LABELS = {
  call: 'call',
  let: 'bind',
  assign: 'mutate',
  branch: 'branch',
  lazy: 'lazy WHNF',
  region: 'region',
  effect: 'effect',
  return: 'return',
  done: 'return',
  stmt: 'step',
};

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function pill(text, tone = 'neutral') {
  return el('span', `dbg-pill dbg-pill-${tone}`, text);
}

function modeTone(mode) {
  if (mode === 'linear') return 'linear';
  if (mode === 'copy') return 'copy';
  if (mode === 'affine') return 'affine';
  if (mode === 'ghost') return 'ghost';
  return 'neutral';
}

function passTone(pm) {
  if (pm === 'inout' || pm === 'out') return 'amber';
  if (pm === 'sink') return 'linear';
  if (pm === 'in') return 'copy';
  if (pm === 'proj') return 'accent';
  return 'neutral';
}

export function attachDebugger({ block, pre, controls, runButton, copyButton, source, file, expected, editable, editorView, refreshPre, request, icon }) {
  const hasExpected = expected !== undefined;
  const trigger = el('button', 'debug-btn');
  const setTriggerLabel = open => {
    const label = open ? 'Close' : (hasExpected ? 'Debug' : 'Inspect');
    if (icon) trigger.replaceChildren(icon(open ? 'close' : 'debug'), label);
    else trigger.textContent = label;
    trigger.title = `${open ? 'Close debugger for' : label} ${file}`;
    trigger.setAttribute('aria-label', trigger.title);
    trigger.setAttribute('aria-expanded', String(open));
    trigger.classList.toggle('active', open);
  };
  setTriggerLabel(false);

  if (runButton) controls.insertBefore(trigger, runButton);
  else if (copyButton) controls.insertBefore(trigger, copyButton);
  else controls.append(trigger);

  const panel = el('section', 'ves-debugger');
  panel.hidden = true;
  panel.tabIndex = -1;
  panel.setAttribute('aria-label', `Vesper debugger and memory inspector for ${file}`);
  block.insertBefore(panel, block.querySelector('output'));

  let isOpen = false;
  let wasEditingBeforeDebug = false;
  let trace = null;
  let stepIdx = 0;
  let activeTab = 'runtime';
  let selectedEntry = null;
  let playTimer = null;
  let compilerDiag = '';
  let lastTracedSource = '';
  const breakpoints = new Set();

  function stopPlay() {
    if (playTimer) {
      clearInterval(playTimer);
      playTimer = null;
    }
  }

  function clearLineHighlights() {
    for (const lineEl of pre.querySelectorAll('.line')) {
      lineEl.classList.remove('debug-active', 'debug-caller', 'debug-bp');
    }
    pre.classList.remove('debugging');
  }

  function syncLineHighlights() {
    const lines = [...pre.querySelectorAll('.line')];
    if (!isOpen || !lines.length) {
      clearLineHighlights();
      return;
    }
    pre.classList.add('debugging');
    const step = trace?.steps?.[stepIdx];
    const activeLine = activeTab === 'runtime' ? step?.line : null;
    const callerLines = new Set(
      activeTab === 'runtime' && step?.frames
        ? step.frames.slice(0, -1).map(f => f.line).filter(Boolean)
        : [],
    );

    for (const lineEl of lines) {
      const num = Number(lineEl.dataset.number);
      lineEl.classList.toggle('debug-bp', breakpoints.has(num));
      lineEl.classList.toggle('debug-active', num === activeLine);
      lineEl.classList.toggle('debug-caller', num !== activeLine && callerLines.has(num));
    }

    if (activeLine) {
      const activeEl = lines[activeLine - 1];
      if (activeEl && pre.scrollHeight > pre.clientHeight) {
        const top = activeEl.offsetTop - pre.scrollTop;
        if (top < 16 || top > pre.clientHeight - 40) {
          pre.scrollTop = Math.max(0, activeEl.offsetTop - pre.clientHeight / 2);
        }
      }
    }
  }

  // Click on any code line gutter (left 48px) while debugging to toggle breakpoint
  pre.addEventListener('click', event => {
    if (!isOpen) return;
    const lineEl = event.target.closest('.line');
    if (!lineEl) return;
    const rect = lineEl.getBoundingClientRect();
    if (event.clientX - rect.left > 52) return;
    const num = Number(lineEl.dataset.number);
    if (!num) return;
    if (breakpoints.has(num)) breakpoints.delete(num);
    else breakpoints.add(num);
    syncLineHighlights();
    render();
  });

  function recomputeTrace(entryOverride = selectedEntry) {
    const code = source();
    lastTracedSource = code;
    compilerDiag = '';
    trace = traceProgram(code, entryOverride ? { entry: entryOverride } : {});
    if (trace.ok && trace.mode === 'trace' && trace.steps.length > 0) {
      selectedEntry = trace.entry;
      activeTab = 'runtime';
      stepIdx = 0;
    } else if (trace.ok) {
      activeTab = 'types';
      stepIdx = 0;
    } else {
      activeTab = 'runtime';
      stepIdx = 0;
    }

    // Cross-check modified editable programs with the Stage-2 WASM compiler asynchronously
    if (editable && request) {
      const checkedSource = code;
      request(code, trace?.mode === 'trace' ? 'run' : 'check').then(res => {
        if (!res || lastTracedSource !== checkedSource) return;
        if (!res.ok && res.output) {
          compilerDiag = res.output;
          if (isOpen) render();
        }
      }).catch(() => {});
    }
  }

  function goToStep(idx) {
    if (!trace?.steps?.length) return;
    stepIdx = Math.max(0, Math.min(trace.steps.length - 1, idx));
    render();
  }

  function stepOver() {
    if (!trace?.steps?.length || stepIdx >= trace.steps.length - 1) return;
    const curDepth = trace.steps[stepIdx].depth;
    let i = stepIdx + 1;
    while (i < trace.steps.length - 1 && trace.steps[i].depth > curDepth) {
      if (breakpoints.has(trace.steps[i].line)) break;
      i++;
    }
    goToStep(i);
  }

  function stepOut() {
    if (!trace?.steps?.length || stepIdx >= trace.steps.length - 1) return;
    const curDepth = trace.steps[stepIdx].depth;
    let i = stepIdx + 1;
    while (i < trace.steps.length - 1 && trace.steps[i].depth >= curDepth) {
      if (breakpoints.has(trace.steps[i].line)) break;
      i++;
    }
    goToStep(i);
  }

  function togglePlay() {
    if (playTimer) {
      stopPlay();
      render();
      return;
    }
    if (!trace?.steps?.length) return;
    if (stepIdx >= trace.steps.length - 1) stepIdx = 0;
    playTimer = setInterval(() => {
      if (!trace?.steps?.length || stepIdx >= trace.steps.length - 1) {
        stopPlay();
        render();
        return;
      }
      stepIdx++;
      if (breakpoints.has(trace.steps[stepIdx].line) || stepIdx >= trace.steps.length - 1) {
        stopPlay();
      }
      render();
    }, 280);
    render();
  }

  panel.addEventListener('keydown', event => {
    if (event.target.tagName === 'INPUT' || event.target.tagName === 'SELECT') return;
    if (event.key === 'ArrowLeft') { event.preventDefault(); stopPlay(); goToStep(stepIdx - 1); }
    else if (event.key === 'ArrowRight' && event.shiftKey) { event.preventDefault(); stopPlay(); stepOver(); }
    else if (event.key === 'ArrowRight') { event.preventDefault(); stopPlay(); goToStep(stepIdx + 1); }
    else if (event.key === 'ArrowUp' && event.shiftKey) { event.preventDefault(); stopPlay(); stepOut(); }
    else if (event.key === ' ') { event.preventDefault(); togglePlay(); }
    else if (event.key === 'Home') { event.preventDefault(); stopPlay(); goToStep(0); }
    else if (event.key === 'End' && trace?.steps?.length) { event.preventDefault(); stopPlay(); goToStep(trace.steps.length - 1); }
  });

  function renderBindingRow(b) {
    const row = el('div', `dbg-var ${b.status === 'moved' ? 'is-moved' : ''} ${b.status === 'uninit' ? 'is-uninit' : ''}`);
    const head = el('div', 'dbg-var-head');
    head.append(el('code', 'dbg-var-name', b.name));
    head.append(pill(b.ownership === 'ghost' ? 'ghost @0' : b.ownership, modeTone(b.ownership)));
    if (b.passMode && b.passMode !== 'val') head.append(pill(b.passMode, passTone(b.passMode)));
    if (b.status === 'moved') head.append(pill('moved', 'linear'));
    else if (b.status === 'uninit') head.append(pill('uninit', 'amber'));
    else if (b.locks) head.append(pill('borrowed', 'accent'));

    const valSpan = el('code', 'dbg-var-val', b.status === 'moved' ? '<consumed>' : b.tree.display);
    if (b.tree.ptr && b.status !== 'moved') valSpan.classList.add('is-ptr');
    head.append(valSpan);
    row.append(head);

    if (b.status !== 'moved' && b.tree.children?.length) {
      const fieldsBox = el('div', 'dbg-fields');
      const anyLock = Boolean(b.locks && Object.keys(b.locks).length);
      for (const ch of b.tree.children) {
        const fRow = el('div', 'dbg-field-row');
        if (ch.lock) fRow.classList.add(ch.lock === 'inout' || ch.lock === 'out' ? 'lock-write' : 'lock-read');
        fRow.append(el('code', 'dbg-field-name', `.${ch.name}`));
        if (ch.hidden) {
          fRow.append(pill('repr hidden', 'ghost'));
        } else if (ch.lock) {
          fRow.append(pill(`locked ${ch.lock}`, passTone(ch.lock)));
        } else if (anyLock) {
          fRow.append(pill('free', 'neutral'));
        }
        if (ch.children?.length) {
          const subText = ch.children.map(sc => {
            const lk = b.locks?.[`${ch.name}.${sc.name}`];
            return `${sc.name}: ${sc.display}${lk ? ` [${lk}]` : ''}`;
          }).join(', ');
          fRow.append(el('code', 'dbg-field-val', `{ ${subText} }`));
        } else {
          fRow.append(el('code', 'dbg-field-val', ch.display));
        }
        fieldsBox.append(fRow);
      }
      row.append(fieldsBox);
    }
    return row;
  }

  function renderRuntimePane() {
    const body = el('div', 'dbg-body');
    if (!trace?.ok) {
      const errBox = el('div', 'dbg-banner is-error');
      errBox.append(pill('error', 'linear'), el('span', 'dbg-summary', compilerDiag || trace?.error || 'Could not trace program.'));
      body.append(errBox);
      return body;
    }

    if (compilerDiag) {
      const diagBox = el('div', 'dbg-banner is-error');
      diagBox.append(pill('vesper check', 'linear'), el('code', 'dbg-diag-text', compilerDiag));
      body.append(diagBox);
    }

    const step = trace.steps[stepIdx];
    if (!step) return body;

    // Step event banner
    const banner = el('div', 'dbg-banner');
    banner.append(
      pill(`L${step.line}`, 'accent'),
      pill(KIND_LABELS[step.kind] || step.kind, step.kind === 'effect' ? 'ghost' : step.kind === 'region' ? 'amber' : 'copy'),
      el('code', 'dbg-crumb', step.frames.map(f => f.name).join(' → ')),
      el('span', 'dbg-summary', step.summary),
    );
    body.append(banner);

    const grid = el('div', 'dbg-grid');

    // LEFT COLUMN: Call Stack, Modal Ownership & Disjoint Borrows
    const leftCol = el('div', 'dbg-col');
    leftCol.append(el('h4', 'dbg-col-title', `Call Stack & Ownership (${step.frames.length})`));
    const framesStack = [...step.frames].reverse();
    framesStack.forEach((fr, idx) => {
      const card = el('div', `dbg-card dbg-frame ${idx === 0 ? 'is-top' : ''}`);
      const fHead = el('div', 'dbg-card-head');
      fHead.append(el('code', 'dbg-fn-name', `${fr.name}()`));
      if (fr.isFip) fHead.append(pill('@fip', 'copy'));
      if (fr.isRealtime) fHead.append(pill('@realtime', 'amber'));
      if (fr.isGhost) fHead.append(pill('ghost @0', 'ghost'));
      fHead.append(el('span', 'dbg-meta-right', idx === 0 ? `active · L${fr.line}` : `caller · L${fr.line}`));
      card.append(fHead);

      if (!fr.bindings.length) {
        card.append(el('div', 'dbg-empty', 'No local bindings in scope yet'));
      } else {
        const list = el('div', 'dbg-vars');
        for (const b of fr.bindings) list.append(renderBindingRow(b));
        card.append(list);
      }
      leftCol.append(card);
    });

    // RIGHT COLUMN: Heap, Scoped Regions & Algebraic Effect Handlers
    const rightCol = el('div', 'dbg-col');
    const memCount = step.heap.length + step.regions.length + step.handlers.length;
    rightCol.append(el('h4', 'dbg-col-title', `Heap, Regions & Effects (${memCount})`));

    if (!memCount) {
      rightCol.append(el('div', 'dbg-card dbg-empty', 'Zero heap allocations, active regions, or effect handlers — all values live directly on the stack.'));
    }

    // Scoped Regions
    for (const r of step.regions) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `region ${r.name}`), pill('arena', 'amber'));
      const pct = r.capacity > 0 ? Math.min(100, Math.round((r.used / r.capacity) * 100)) : 0;
      head.append(el('span', 'dbg-meta-right', `${r.used} / ${r.capacity} B (${pct}%)`));
      card.append(head);

      const barTrack = el('div', 'dbg-meter');
      const barFill = el('div', 'dbg-meter-fill');
      barFill.style.width = `${pct}%`;
      barTrack.append(barFill);
      for (const cp of r.checkpoints) {
        const pin = el('span', `dbg-cp-pin is-${cp.status}`);
        pin.style.left = `${Math.min(98, Math.round((cp.offset / Math.max(1, r.capacity)) * 100))}%`;
        pin.title = `checkpoint #${cp.cpId} @ ${cp.offset} B (${cp.status})`;
        barTrack.append(pin);
      }
      card.append(barTrack);

      if (r.slots.length) {
        const slotsWrap = el('div', 'dbg-region-slots');
        for (const s of r.slots) {
          const sc = el('div', `dbg-slot is-${s.status}`);
          sc.append(
            el('code', 'dbg-slot-off', `+0x${s.offset.toString(16)} (${s.size}B)`),
            pill(s.status === 'live' ? s.kind : s.status, s.status === 'rewound' ? 'ghost' : s.status === 'taken' ? 'linear' : 'copy'),
            el('code', 'dbg-slot-val', s.value),
          );
          slotsWrap.append(sc);
        }
        card.append(slotsWrap);
      }
      rightCol.append(card);
    }

    // Algebraic Effect Handlers
    for (const h of step.handlers) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(
        el('code', 'dbg-fn-name', `handle ${h.label ? h.label + ': ' : ''}${h.effect}`),
        pill('lexical handler', 'ghost'),
        el('span', 'dbg-meta-right', `${h.opsHandled} op${h.opsHandled === 1 ? '' : 's'}`),
      );
      card.append(head);
      if (h.hasState) {
        const stRow = el('div', 'dbg-handler-state');
        stRow.append(el('span', 'dbg-subtle', `state ${h.stateVar}:`), el('code', 'dbg-var-val', h.stateValue));
        card.append(stRow);
      }
      rightCol.append(card);
    }

    // Heap Objects (`Box#k`, `Seq#k`, `Atomic#k`, `Hole#k`)
    for (const cell of step.heap) {
      const card = el('div', `dbg-card ${cell.alive ? '' : 'is-freed'}`);
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', cell.label), el('code', 'dbg-addr', cell.addr));
      if (!cell.alive) head.append(pill('freed', 'neutral'));
      if (cell.reusedCount > 0) head.append(pill(`@fip reuse ×${cell.reusedCount}`, 'copy'));
      if (cell.lazyState) head.append(pill(cell.lazyState, cell.lazyState.startsWith('WHNF') ? 'copy' : 'amber'));
      if (cell.kind === 'ChunkSeq') {
        head.append(el('span', 'dbg-meta-right', `len ${cell.len} / cap ${cell.cap}`));
        card.append(head);
        const strip = el('div', 'dbg-seq-strip');
        cell.items.forEach((itemText, idx) => {
          const activeSlice = cell.slices.find(sl => idx >= sl.start && idx < sl.end);
          const slot = el('div', 'dbg-seq-cell');
          if (activeSlice) slot.classList.add(activeSlice.mode === 'inout' ? 'slice-write' : 'slice-read');
          slot.append(el('span', 'dbg-seq-idx', String(idx)), el('code', '', itemText));
          strip.append(slot);
        });
        if (cell.truncated) strip.append(el('span', 'dbg-subtle', '…'));
        card.append(strip);
        if (cell.slices.length) {
          const slBar = el('div', 'dbg-slice-tags');
          for (const sl of cell.slices) {
            slBar.append(pill(`${sl.mode} ${sl.label} [${sl.start}..${sl.end})`, passTone(sl.mode)));
          }
          card.append(slBar);
        }
      } else {
        card.append(head);
        card.append(el('code', 'dbg-heap-val', cell.value));
      }
      rightCol.append(card);
    }

    grid.append(leftCol, rightCol);
    body.append(grid);
    return body;
  }

  function renderTypesPane() {
    const body = el('div', 'dbg-body');
    const d = trace?.declarations;
    if (!d) {
      body.append(el('div', 'dbg-empty', 'No declarations parsed.'));
      return body;
    }
    const grid = el('div', 'dbg-grid');
    const left = el('div', 'dbg-col');
    left.append(el('h4', 'dbg-col-title', 'Data Layouts & Modal Ownership'));

    for (const s of d.structs) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `struct ${s.name}${s.generics ? '[' + s.generics + ']' : ''}`), pill(s.mode, modeTone(s.mode)));
      if (s.tiled) head.append(pill(`tiled(${s.tiled}) SoA`, 'amber'));
      head.append(el('span', 'dbg-meta-right', `L${s.line}`));
      card.append(head);
      const list = el('div', 'dbg-fields');
      for (const f of s.fields) {
        const r = el('div', 'dbg-field-row');
        r.append(el('code', 'dbg-field-name', f.name));
        if (f.lane) r.append(pill(f.lane, f.lane === 'hot' ? 'amber' : 'neutral'));
        if (f.isGhost) r.append(pill('ghost @0', 'ghost'));
        r.append(el('code', 'dbg-field-val', f.ty));
        list.append(r);
      }
      card.append(list);
      left.append(card);
    }

    for (const e of d.enums) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `enum ${e.name}${e.generics ? '[' + e.generics + ']' : ''}`), pill(e.mode, modeTone(e.mode)));
      if (e.reprType) head.append(pill(e.isRepr ? `repr ${e.reprType}` : `: ${e.reprType}`, 'amber'));
      head.append(el('span', 'dbg-meta-right', `L${e.line}`));
      card.append(head);
      const list = el('div', 'dbg-fields');
      for (const v of e.variants) {
        const r = el('div', 'dbg-field-row');
        r.append(el('code', 'dbg-field-name', v.name));
        if (v.isLazy) r.append(pill('lazy WHNF', 'amber'));
        const sig = v.fields.length ? `(${v.fields.map(f => `${f.strict ? '!' : ''}${f.ty}`).join(', ')})` : 'unit';
        r.append(el('code', 'dbg-field-val', sig));
        list.append(r);
      }
      card.append(list);
      left.append(card);
    }

    for (const q of d.quotients) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `quotient ${q.name}`), pill(q.mode, modeTone(q.mode)), pill(`modulo ${q.eqFn}`, 'ghost'));
      card.append(head);
      card.append(el('code', 'dbg-heap-val', `repr ${q.reprType} · @respects [${q.methods.join(', ')}]`));
      left.append(card);
    }

    if (!d.structs.length && !d.enums.length && !d.quotients.length) {
      left.append(el('div', 'dbg-card dbg-empty', 'Primitive & standard-library types only.'));
    }

    const right = el('div', 'dbg-col');
    right.append(el('h4', 'dbg-col-title', 'Signatures, Effects & Contracts'));

    for (const fn of d.functions) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `fn ${fn.name}()`));
      if (fn.isFip) head.append(pill('@fip', 'copy'));
      if (fn.isRealtime) head.append(pill('@realtime', 'amber'));
      if (fn.isGhost) head.append(pill('ghost @0', 'ghost'));
      if (fn.isGen) head.append(pill('gen fn', 'accent'));
      if (fn.isTest) head.append(pill('@test', 'copy'));
      if (fn.eff) head.append(pill(`eff [${fn.eff}]`, 'ghost'));
      else head.append(pill('pure / ambient', 'copy'));
      head.append(el('span', 'dbg-meta-right', `→ ${fn.retType}`));
      card.append(head);
      if (fn.params.length) {
        const list = el('div', 'dbg-fields');
        for (const p of fn.params) {
          const r = el('div', 'dbg-field-row');
          r.append(el('code', 'dbg-field-name', p.name));
          r.append(pill(p.isGhost ? 'ghost @0' : p.passMode, p.isGhost ? 'ghost' : passTone(p.passMode)));
          const projNote = p.projections ? `.{${p.projections.map(x => `${x.mode} ${x.field}`).join(', ')}} : ` : '';
          r.append(el('code', 'dbg-field-val', projNote + (p.ty || '_')));
          list.append(r);
        }
        card.append(list);
      }
      right.append(card);
    }

    for (const ef of d.effects) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `effect ${ef.name}`), pill(ef.mode, modeTone(ef.mode)));
      card.append(head);
      card.append(el('code', 'dbg-heap-val', ef.alias ? `= ${ef.alias}` : ef.ops.join('; ')));
      right.append(card);
    }

    for (const sg of d.sugars) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', `sugar ${sg.name}`), pill(sg.kind + (sg.infixOp ? ` ${sg.infixOp}` : ''), 'accent'));
      card.append(head);
      right.append(card);
    }

    for (const vn of d.verifyNotes) {
      const card = el('div', 'dbg-card');
      card.append(pill(`L${vn.line}`, 'copy'), el('code', 'dbg-heap-val', vn.text));
      right.append(card);
    }

    grid.append(left, right);
    body.append(grid);
    return body;
  }

  function render() {
    if (!isOpen) return;
    const toolbar = el('div', 'dbg-toolbar');
    const hasSteps = Boolean(trace?.ok && trace.steps?.length);

    if (hasSteps && activeTab === 'runtime') {
      const mkBtn = (label, title, onClick, disabled = false) => {
        const b = el('button', 'dbg-ctrl', label);
        b.title = title;
        b.disabled = disabled;
        b.onclick = onClick;
        return b;
      };
      toolbar.append(
        mkBtn('⏮', 'Reset to start (Home)', () => { stopPlay(); goToStep(0); }, stepIdx === 0),
        mkBtn('←', 'Step back — time-travel reverse (←)', () => { stopPlay(); goToStep(stepIdx - 1); }, stepIdx === 0),
        mkBtn(playTimer ? '⏸' : '▶', playTimer ? 'Pause (Space)' : 'Play / continue to breakpoint (Space)', togglePlay),
        mkBtn('↓ Into', 'Step into (→)', () => { stopPlay(); goToStep(stepIdx + 1); }, stepIdx >= trace.steps.length - 1),
        mkBtn('↷ Over', 'Step over call (Shift+→)', () => { stopPlay(); stepOver(); }, stepIdx >= trace.steps.length - 1),
        mkBtn('↑ Out', 'Step out of frame (Shift+↑)', () => { stopPlay(); stepOut(); }, stepIdx >= trace.steps.length - 1),
      );

      const scrubWrap = el('div', 'dbg-scrub');
      const slider = el('input', 'dbg-slider');
      slider.type = 'range';
      slider.min = '0';
      slider.max = String(trace.steps.length - 1);
      slider.value = String(stepIdx);
      slider.setAttribute('aria-label', 'Execution step timeline');
      slider.oninput = () => { stopPlay(); goToStep(Number(slider.value)); };
      const counter = el('span', 'dbg-step-count', `Step ${stepIdx + 1} / ${trace.steps.length}`);
      scrubWrap.append(slider, counter);
      toolbar.append(scrubWrap);
    } else {
      toolbar.append(el('span', 'dbg-subtle', hasSteps ? 'Static layout & modal signature view' : 'Declaration & ownership layout inspector (click line numbers for focus)'));
    }

    if (trace?.entries?.length > 1) {
      const sel = el('select', 'dbg-entry-select');
      sel.setAttribute('aria-label', 'Select entry function');
      for (const ent of trace.entries) {
        const opt = el('option', '', ent.label);
        opt.value = ent.name;
        opt.selected = ent.name === selectedEntry;
        sel.append(opt);
      }
      sel.onchange = () => {
        stopPlay();
        selectedEntry = sel.value;
        recomputeTrace(selectedEntry);
        render();
      };
      toolbar.append(sel);
    }

    const tabs = el('div', 'dbg-tabs');
    if (hasSteps || !trace?.ok) {
      const runTab = el('button', `dbg-tab ${activeTab === 'runtime' ? 'active' : ''}`, hasSteps ? `Debugger (${trace.steps.length})` : 'Diagnostics');
      runTab.onclick = () => { activeTab = 'runtime'; render(); };
      tabs.append(runTab);
    }
    if (trace?.declarations) {
      const tyTab = el('button', `dbg-tab ${activeTab === 'types' ? 'active' : ''}`, 'Types & Modes');
      tyTab.onclick = () => { stopPlay(); activeTab = 'types'; render(); };
      tabs.append(tyTab);
    }
    toolbar.append(tabs);

    const hint = breakpoints.size
      ? `${breakpoints.size} breakpoint${breakpoints.size === 1 ? '' : 's'} active (click line numbers to toggle)`
      : 'Tip: click any line number in the gutter to set a breakpoint, or use ← / → keys to time-travel.';
    const foot = el('div', 'dbg-foot');
    foot.append(el('span', 'dbg-hint', hint));
    if (trace?.ok && trace.mode === 'trace') {
      foot.append(el('code', 'dbg-final-out', `Result: ${trace.output}`));
    }

    panel.replaceChildren(
      toolbar,
      activeTab === 'types' ? renderTypesPane() : renderRuntimePane(),
      foot,
    );
    syncLineHighlights();
  }

  function openDebugger() {
    isOpen = true;
    panel.hidden = false;
    setTriggerLabel(true);
    if (editable && editorView && !editorView.hidden) {
      wasEditingBeforeDebug = true;
      refreshPre?.();
      editorView.hidden = true;
      pre.hidden = false;
    } else {
      wasEditingBeforeDebug = false;
      if (editable) refreshPre?.();
    }
    recomputeTrace();
    render();
    panel.focus({ preventScroll: true });
  }

  function closeDebugger() {
    stopPlay();
    isOpen = false;
    panel.hidden = true;
    setTriggerLabel(false);
    clearLineHighlights();
    if (wasEditingBeforeDebug && editorView) {
      editorView.hidden = false;
      pre.hidden = true;
      wasEditingBeforeDebug = false;
    }
  }

  trigger.onclick = () => {
    if (isOpen) closeDebugger();
    else openDebugger();
  };

  return {
    notifySourceChanged() {
      if (!isOpen) return;
      stopPlay();
      refreshPre?.();
      recomputeTrace();
      render();
    },
    closeDebugger,
  };
}

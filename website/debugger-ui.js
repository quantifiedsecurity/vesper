// Interactive Vesper Step-Debugger, Hygienic Macro-Expansion Stepper,
// Scoped Arena / Memory Inspector & Multi-Target Compiler/SIMD UI.
import { traceProgram } from './vesper-trace.js';
import { renderInlineCompilerPane, hasSimdConstructs } from './compiler-explorer.js';
import { renderArenaByteSlab, renderInlineLayoutsPane } from './layout-explorer.js';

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

const TRANSPORT_PATHS = {
  first: 'M6 6v12M18 6l-8 6 8 6V6Z',
  prev: 'M19 12H5m6 6-6-6 6-6',
  play: 'M7 5v14l12-7-12-7Z',
  pause: 'M8 5v14M16 5v14',
  into: 'M12 4v13m-5-5 5 5 5-5M5 20h14',
  over: 'M4 16c2-6 12-6 15-1m0-5v5h-5M4 20h16',
  out: 'M12 19V6m-5 5 5-5 5 5M5 20h14',
};

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function transportIcon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const path = document.createElementNS(svg.namespaceURI, 'path');
  svg.setAttribute('class', 'dbg-ico');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  path.setAttribute('d', TRANSPORT_PATHS[name]);
  path.setAttribute('fill', 'none');
  path.setAttribute('stroke', 'currentColor');
  path.setAttribute('stroke-width', '1.5');
  path.setAttribute('stroke-linecap', 'round');
  path.setAttribute('stroke-linejoin', 'round');
  svg.append(path);
  return svg;
}

function pill(text, tone = 'neutral') {
  return el('span', `dbg-pill dbg-pill-${tone}`, text);
}

function meta(text) {
  return el('span', 'dbg-meta', text);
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
  let showExpandedView = false;
  let hoveredCompilerLine = null;
  let stage2ExpandedCache = null;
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
    const activeLine = hoveredCompilerLine || (activeTab === 'runtime' ? step?.line : null);
    const callerLines = new Set(
      !hoveredCompilerLine && activeTab === 'runtime' && step?.frames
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
    stage2ExpandedCache = null;
    hoveredCompilerLine = null;
    trace = traceProgram(code, entryOverride ? { entry: entryOverride } : {});
    if (!trace?.expansionSites?.length) showExpandedView = false;

    if (trace.ok && trace.mode === 'trace' && trace.steps.length > 0) {
      selectedEntry = trace.entry;
      activeTab = 'runtime';
      stepIdx = 0;
    } else if (trace.ok) {
      activeTab = hasSimdConstructs(code) ? 'compiler' : 'types';
      stepIdx = 0;
    } else {
      activeTab = 'runtime';
      stepIdx = 0;
    }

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

  function stepNextSurfaceOrInto() {
    if (!trace?.steps?.length || stepIdx >= trace.steps.length - 1) return;
    if (showExpandedView) {
      goToStep(stepIdx + 1);
      return;
    }
    let i = stepIdx + 1;
    while (i < trace.steps.length - 1 && trace.steps[i].isMacroStep) {
      if (breakpoints.has(trace.steps[i].line)) break;
      i++;
    }
    goToStep(i);
  }

  function stepPrevSurfaceOrInto() {
    if (!trace?.steps?.length || stepIdx <= 0) return;
    if (showExpandedView) {
      goToStep(stepIdx - 1);
      return;
    }
    let i = stepIdx - 1;
    while (i > 0 && trace.steps[i].isMacroStep) i--;
    goToStep(i);
  }

  function stepIntoMacro() {
    if (!trace?.steps?.length) return;
    if (!showExpandedView) {
      showExpandedView = true;
      if (stepIdx < trace.steps.length - 1 && trace.steps[stepIdx + 1].expansionId && !trace.steps[stepIdx].expansionId) {
        stepIdx++;
      }
      render();
      return;
    }
    if (stepIdx < trace.steps.length - 1) goToStep(stepIdx + 1);
  }

  function stepOverMacro() {
    if (!trace?.steps?.length || stepIdx >= trace.steps.length - 1) return;
    const curExp = trace.steps[stepIdx].expansionId || trace.steps[stepIdx + 1]?.expansionId;
    if (!curExp) {
      stepOver();
      return;
    }
    let i = stepIdx + 1;
    while (i < trace.steps.length - 1 && trace.steps[i].expansionId === curExp) {
      if (breakpoints.has(trace.steps[i].line)) break;
      i++;
    }
    goToStep(i);
  }

  function stepOver() {
    if (!trace?.steps?.length || stepIdx >= trace.steps.length - 1) return;
    const curDepth = trace.steps[stepIdx].depth;
    let i = stepIdx + 1;
    while (i < trace.steps.length - 1 && (trace.steps[i].depth > curDepth || (!showExpandedView && trace.steps[i].isMacroStep))) {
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
      if (showExpandedView) stepIdx++;
      else {
        let next = stepIdx + 1;
        while (next < trace.steps.length - 1 && trace.steps[next].isMacroStep) next++;
        stepIdx = next;
      }
      if (breakpoints.has(trace.steps[stepIdx].line) || stepIdx >= trace.steps.length - 1) {
        stopPlay();
      }
      render();
    }, 280);
    render();
  }

  panel.addEventListener('keydown', event => {
    if (event.target.tagName === 'INPUT' || event.target.tagName === 'SELECT') return;
    if (event.key === 'ArrowLeft') { event.preventDefault(); stopPlay(); stepPrevSurfaceOrInto(); }
    else if (event.key === 'ArrowRight' && event.shiftKey) { event.preventDefault(); stopPlay(); stepOver(); }
    else if (event.key === 'ArrowRight') { event.preventDefault(); stopPlay(); stepNextSurfaceOrInto(); }
    else if (event.key === 'ArrowUp' && event.shiftKey) { event.preventDefault(); stopPlay(); stepOut(); }
    else if (event.key === ' ') { event.preventDefault(); togglePlay(); }
    else if (event.key === 'Home') { event.preventDefault(); stopPlay(); goToStep(0); }
    else if (event.key === 'End' && trace?.steps?.length) { event.preventDefault(); stopPlay(); goToStep(trace.steps.length - 1); }
  });

  function renderBindingRow(b, isHygienic = false) {
    const row = el('div', `dbg-var ${b.status === 'moved' ? 'is-moved' : ''} ${b.status === 'uninit' ? 'is-uninit' : ''} ${isHygienic ? 'is-hygienic' : ''}`);
    const head = el('div', 'dbg-var-head');
    head.append(el('code', 'dbg-var-name', b.name));

    if (b.status === 'moved') {
      head.append(pill('consumed', 'linear'));
    } else if (isHygienic) {
      const m = meta(b.hygieneKind || 'gensym');
      m.title = `Compiler gensym identifier: ${b.rawName}`;
      head.append(m);
    } else if (b.ownership === 'linear') {
      head.append(pill('linear', 'linear'));
    } else if (b.ownership === 'ghost') {
      head.append(pill('ghost @0', 'ghost'));
    } else if (b.ownership && b.ownership !== 'copy') {
      head.append(meta(b.ownership));
    }

    if (b.status !== 'moved' && b.passMode && b.passMode !== 'val') {
      if (b.passMode === 'inout' || b.passMode === 'out' || b.passMode === 'sink') {
        head.append(pill(b.passMode, passTone(b.passMode)));
      } else {
        head.append(meta(b.passMode));
      }
    }
    if (b.status === 'uninit') head.append(pill('uninit', 'amber'));
    else if (b.status !== 'moved' && b.locks && (!b.passMode || b.passMode === 'val')) {
      head.append(meta('borrowed'));
    }

    const valSpan = el('code', 'dbg-var-val', b.status === 'moved' ? '\u2014' : b.tree.display);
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
          fRow.append(meta('repr hidden'));
        } else if (ch.lock) {
          fRow.append(pill(`locked ${ch.lock}`, passTone(ch.lock)));
        } else if (anyLock) {
          fRow.append(meta('free'));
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

  function renderExpandedCodeBox(step) {
    const expWrap = el('div', 'dbg-exp-view');
    const expHead = el('div', 'dbg-exp-head');
    const activeSite = step?.expansionId
      ? trace.expansionSites?.find(s => s.id === step.expansionId)
      : null;

    expHead.append(
      el('span', 'dbg-col-title', 'Expanded hygienic code'),
      meta(activeSite ? `${activeSite.sugarName}#${activeSite.id} from L${activeSite.callLine}` : 'unexpanded frame'),
    );
    const hideBtn = el('button', 'dbg-ctrl', 'Hide');
    hideBtn.onclick = () => { showExpandedView = false; render(); };
    expHead.append(hideBtn);
    expWrap.append(expHead);

    const codePre = el('div', 'dbg-exp-code');
    const expLines = (trace.expandedSource || '').split('\n');
    expLines.forEach((txt, i) => {
      const ln = i + 1;
      const inActiveSite = Boolean(activeSite && ln >= activeSite.expStartLine && ln <= activeSite.expEndLine);
      const isCur = step?.expLine === ln;
      const row = el('div', `dbg-exp-line ${isCur ? 'is-active' : ''} ${inActiveSite ? 'in-site' : ''}`);
      row.append(el('span', 'dbg-exp-num', String(ln)), el('code', 'dbg-exp-txt', txt || ' '));
      row.title = 'Jump debugger to this expanded line';
      row.onclick = () => {
        const idx = trace.steps.findIndex(s => s.expLine === ln);
        if (idx >= 0) goToStep(idx);
      };
      codePre.append(row);
    });
    expWrap.append(codePre);
    return expWrap;
  }

  function renderMacrosPane() {
    const body = el('div', 'dbg-body');
    const sites = trace?.expansionSites || [];
    if (!sites.length) {
      body.append(el('div', 'dbg-card dbg-empty', 'No sugar macro expansions in this program'));
      return body;
    }

    for (const site of sites) {
      const card = el('div', 'dbg-card dbg-macro-card');
      const head = el('div', 'dbg-card-head');
      const kindInfo = site.kind + (site.infixOp ? ` (${site.infixOp})` : '');
      head.append(
        el('code', 'dbg-fn-name', `sugar ${site.sugarName} #${site.id}`),
        meta(`${kindInfo} \u00b7 L${site.callLine} \u2192 L${site.expStartLine}..${site.expEndLine}`),
      );
      const jumpBtn = el('button', 'dbg-ctrl is-selected dbg-push-right', 'Step into expansion');
      jumpBtn.onclick = () => {
        const firstIdx = trace.steps.findIndex(s => s.expansionId === site.id);
        showExpandedView = true;
        activeTab = 'runtime';
        if (firstIdx >= 0) stepIdx = firstIdx;
        render();
      };
      head.append(jumpBtn);
      card.append(head);

      const cols = el('div', 'dbg-grid');
      const cLeft = el('div', 'dbg-col');
      cLeft.append(el('div', 'dbg-card-title', 'Surface invocation and pattern captures'));
      const surfBox = el('pre', 'ce-code-out');
      surfBox.textContent = site.surfaceText;
      cLeft.append(surfBox);

      if (site.captures.length) {
        const capList = el('div', 'dbg-fields');
        for (const c of site.captures) {
          const r = el('div', 'dbg-field-row');
          r.append(el('code', 'dbg-field-name', c.name), meta(`:${c.frag}`), el('code', 'dbg-field-val', c.code));
          capList.append(r);
        }
        cLeft.append(capList);
      }
      if (site.hygiene.length) {
        cLeft.append(el('div', 'dbg-card-title', 'Hygienic gensyms and eager argument hoists'));
        const hList = el('div', 'dbg-fields');
        for (const h of site.hygiene) {
          const r = el('div', 'dbg-field-row');
          r.append(
            el('code', 'dbg-field-name', h.orig),
            meta(h.kind === 'local' ? 'gensym' : 'once-eval hoist'),
            el('code', 'dbg-field-val', `\u2192 ${h.renamed}${h.code ? ' = ' + h.code : ''}`),
          );
          hList.append(r);
        }
        cLeft.append(hList);
      }

      const cRight = el('div', 'dbg-col');
      cRight.append(el('div', 'dbg-card-title', `Generated Vesper code (L${site.expStartLine}..${site.expEndLine})`));
      const expBox = el('pre', 'ce-code-out');
      expBox.textContent = site.expandedText || '(inline expression)';
      cRight.append(expBox);

      cols.append(cLeft, cRight);
      card.append(cols);
      body.append(card);
    }

    if (request) {
      const wasmCard = el('div', 'dbg-card');
      const wHead = el('div', 'dbg-card-head');
      wHead.append(el('code', 'dbg-fn-name', 'Stage-2 compiler expansion'), meta('vesper-tour.wasm'));
      if (!stage2ExpandedCache) {
        const loadBtn = el('button', 'dbg-ctrl dbg-push-right', 'Verify with Stage-2 compiler');
        loadBtn.onclick = () => {
          loadBtn.disabled = true;
          loadBtn.textContent = 'Expanding\u2026';
          request(lastTracedSource, 'expand').then(res => {
            stage2ExpandedCache = res || { ok: false, output: 'Unavailable' };
            render();
          }).catch(err => {
            stage2ExpandedCache = { ok: false, output: String(err) };
            render();
          });
        };
        wHead.append(loadBtn);
        wasmCard.append(wHead);
      } else {
        wHead.append(pill(stage2ExpandedCache.ok ? 'verified' : 'diagnostic', stage2ExpandedCache.ok ? 'copy' : 'amber'));
        wasmCard.append(wHead);
        const preOut = el('pre', 'ce-code-out');
        preOut.textContent = (stage2ExpandedCache.output || '').trim();
        wasmCard.append(preOut);
      }
      body.append(wasmCard);
    }

    return body;
  }

  function renderRuntimePane() {
    const body = el('div', 'dbg-body');
    if (!trace?.ok) {
      const errBox = el('div', 'dbg-banner is-error');
      errBox.append(pill('error', 'linear'), el('span', 'dbg-summary', compilerDiag || trace?.error || 'Could not trace program'));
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

    const banner = el('div', 'dbg-banner');
    const locLabel = showExpandedView && step.expLine ? `L${step.line} \u00b7 exp L${step.expLine}` : `L${step.line}`;
    const kindLabel = KIND_LABELS[step.kind] || step.kind;
    banner.append(
      pill(locLabel, 'accent'),
      meta(step.sugarName ? `${kindLabel} \u00b7 sugar ${step.sugarName}#${step.expansionId}` : kindLabel),
      el('code', 'dbg-crumb', step.frames.map(f => f.name).join(' \u2192 ')),
      el('span', 'dbg-summary', step.summary),
    );
    if (trace.expansionSites?.length && !showExpandedView) {
      const peekBtn = el('button', 'dbg-ctrl dbg-push-right', 'Step into sugar');
      peekBtn.onclick = () => { stopPlay(); stepIntoMacro(); };
      banner.append(peekBtn);
    }
    body.append(banner);

    if (showExpandedView && trace.expandedSource) {
      body.append(renderExpandedCodeBox(step));
    }

    const grid = el('div', 'dbg-grid');

    const leftCol = el('div', 'dbg-col');
    leftCol.append(el('h4', 'dbg-col-title', `Call stack and ownership (${step.frames.length})`));
    const framesStack = [...step.frames].reverse();
    framesStack.forEach((fr, idx) => {
      const card = el('div', `dbg-card dbg-frame ${idx === 0 ? 'is-top' : ''}`);
      const fHead = el('div', 'dbg-card-head');
      fHead.append(el('code', 'dbg-fn-name', `${fr.name}()`));
      if (fr.isFip) fHead.append(pill('@fip', 'copy'));
      if (fr.isRealtime) fHead.append(pill('@realtime', 'amber'));
      if (fr.isGhost) fHead.append(pill('ghost @0', 'ghost'));
      fHead.append(el('span', 'dbg-meta-right', idx === 0 ? `active \u00b7 L${fr.line}` : `caller \u00b7 L${fr.line}`));
      card.append(fHead);

      const showHyg = Boolean((showExpandedView || step.expansionId) && fr.hygienicBindings?.length);
      if (!fr.bindings.length && !showHyg) {
        card.append(el('div', 'dbg-empty', 'No local bindings in scope yet'));
      } else {
        const list = el('div', 'dbg-vars');
        for (const b of fr.bindings) list.append(renderBindingRow(b, false));
        if (showHyg) {
          for (const hb of fr.hygienicBindings) list.append(renderBindingRow(hb, true));
        }
        card.append(list);
      }
      leftCol.append(card);
    });

    const rightCol = el('div', 'dbg-col');
    const memCount = step.heap.length + step.regions.length + step.handlers.length;
    rightCol.append(el('h4', 'dbg-col-title', `Heap, arenas, and effects (${memCount})`));

    if (!memCount) {
      rightCol.append(el('div', 'dbg-card dbg-empty', 'Zero heap allocations, active regions, or effect handlers \u2014 all values live on the stack'));
    }

    for (const r of step.regions) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      const pct = r.capacity > 0 ? Math.min(100, Math.round((r.used / r.capacity) * 100)) : 0;
      head.append(
        el('code', 'dbg-fn-name', `region ${r.name}`),
        meta('arena'),
        el('span', 'dbg-meta-right', `${r.used} / ${r.capacity} B (${pct}%)`),
      );
      card.append(head, renderArenaByteSlab(r));

      if (r.slots.length) {
        const slotsWrap = el('div', 'dbg-region-slots');
        for (const s of r.slots) {
          const sc = el('div', `dbg-slot is-${s.status}`);
          sc.append(
            el('code', 'dbg-slot-off', `+0x${s.offset.toString(16)} (${s.size} B)`),
            s.status === 'live' ? meta(s.kind) : pill(s.status, s.status === 'rewound' ? 'ghost' : 'linear'),
            el('code', 'dbg-slot-val', s.value),
          );
          slotsWrap.append(sc);
        }
        card.append(slotsWrap);
      }
      rightCol.append(card);
    }

    for (const h of step.handlers) {
      const card = el('div', 'dbg-card');
      const head = el('div', 'dbg-card-head');
      head.append(
        el('code', 'dbg-fn-name', `handle ${h.label ? h.label + ': ' : ''}${h.effect}`),
        meta('handler'),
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

    for (const cell of step.heap) {
      const card = el('div', `dbg-card ${cell.alive ? '' : 'is-freed'}`);
      const head = el('div', 'dbg-card-head');
      head.append(el('code', 'dbg-fn-name', cell.label), el('code', 'dbg-addr', cell.addr));
      if (!cell.alive) head.append(meta('freed'));
      if (cell.reusedCount > 0) head.append(pill(`@fip \u00d7${cell.reusedCount}`, 'copy'));
      if (cell.lazyState) head.append(pill(cell.lazyState, cell.lazyState.startsWith('WHNF') ? 'copy' : 'amber'));
      if (cell.note && !cell.reusedCount) head.append(meta(cell.note));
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
        if (cell.truncated) strip.append(el('span', 'dbg-subtle', '\u2026'));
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

  function render() {
    if (!isOpen) return;
    const hasSteps = Boolean(trace?.ok && trace.steps?.length);
    const hasMacros = Boolean(trace?.expansionSites?.length);

    const topbar = el('div', 'dbg-topbar');
    const tabs = el('div', 'dbg-tabs');
    const makeTab = (id, label, countVal = null) => {
      const btn = el('button', `dbg-tab ${activeTab === id ? 'active' : ''}`);
      btn.append(document.createTextNode(label));
      if (countVal !== null) btn.append(el('span', 'dbg-tab-count', String(countVal)));
      return btn;
    };

    if (hasSteps || !trace?.ok) {
      const runTab = makeTab('runtime', hasSteps ? 'Debugger' : 'Diagnostics', hasSteps ? trace.steps.length : null);
      runTab.onclick = () => { hoveredCompilerLine = null; activeTab = 'runtime'; render(); };
      tabs.append(runTab);
    }
    if (hasMacros) {
      const macTab = makeTab('macros', 'Macros', trace.expansionSites.length);
      macTab.onclick = () => { stopPlay(); hoveredCompilerLine = null; activeTab = 'macros'; render(); };
      tabs.append(macTab);
    }
    if (trace?.declarations) {
      const tyTab = makeTab('types', 'Layouts');
      tyTab.onclick = () => { stopPlay(); hoveredCompilerLine = null; activeTab = 'types'; render(); };
      tabs.append(tyTab);

      const ceTab = makeTab('compiler', hasSimdConstructs(lastTracedSource) ? 'SIMD & compiler' : 'Compiler');
      ceTab.onclick = () => { stopPlay(); hoveredCompilerLine = null; activeTab = 'compiler'; render(); };
      tabs.append(ceTab);
    }
    topbar.append(tabs);

    const topRight = el('div', 'dbg-topbar-right');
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
      topRight.append(sel);
    }
    if (trace?.ok && trace.mode === 'trace') {
      topRight.append(el('code', 'dbg-final-out', `Result: ${trace.output}`));
    }
    if (topRight.childNodes.length) topbar.append(topRight);

    let toolbar = null;
    if (hasSteps && activeTab === 'runtime') {
      toolbar = el('div', 'dbg-toolbar');
      const mkBtn = (icoName, label, title, onClick, disabled = false, extraCls = '') => {
        const b = el('button', `dbg-ctrl ${label ? '' : 'is-icon'} ${extraCls}`.trim());
        if (icoName) b.append(transportIcon(icoName));
        if (label) b.append(document.createTextNode(label));
        b.title = title;
        b.setAttribute('aria-label', title);
        b.disabled = disabled;
        b.onclick = onClick;
        return b;
      };
      const playGroup = el('div', 'dbg-btn-group');
      playGroup.append(
        mkBtn('first', '', 'Reset to start (Home)', () => { stopPlay(); goToStep(0); }, stepIdx === 0),
        mkBtn('prev', '', 'Step back (\u2190)', () => { stopPlay(); stepPrevSurfaceOrInto(); }, stepIdx === 0),
        mkBtn(playTimer ? 'pause' : 'play', '', playTimer ? 'Pause (Space)' : 'Play to breakpoint (Space)', togglePlay),
      );
      const stepGroup = el('div', 'dbg-btn-group');
      stepGroup.append(
        mkBtn('into', 'Into', 'Step into call (\u2192)', () => { stopPlay(); stepNextSurfaceOrInto(); }, stepIdx >= trace.steps.length - 1),
        mkBtn('over', 'Over', 'Step over call (Shift+\u2192)', () => { stopPlay(); stepOver(); }, stepIdx >= trace.steps.length - 1),
        mkBtn('out', 'Out', 'Step out of frame (Shift+\u2191)', () => { stopPlay(); stepOut(); }, stepIdx >= trace.steps.length - 1),
      );
      toolbar.append(playGroup, stepGroup);

      if (hasMacros) {
        toolbar.append(
          mkBtn(
            null,
            showExpandedView ? 'Expanded' : 'Step macro',
            'Toggle expanded hygienic macro statements',
            () => { stopPlay(); showExpandedView = !showExpandedView; render(); },
            false,
            showExpandedView ? 'is-selected' : '',
          ),
        );
        if (showExpandedView && trace.steps[stepIdx]?.expansionId) {
          toolbar.append(
            mkBtn(null, 'Skip macro', 'Finish current macro expansion site', () => { stopPlay(); stepOverMacro(); }, stepIdx >= trace.steps.length - 1),
          );
        }
      }

      const scrubWrap = el('div', 'dbg-scrub');
      const slider = el('input', 'dbg-slider');
      slider.type = 'range';
      slider.min = '0';
      slider.max = String(trace.steps.length - 1);
      slider.value = String(stepIdx);
      slider.setAttribute('aria-label', 'Execution step timeline');
      slider.oninput = () => { stopPlay(); goToStep(Number(slider.value)); };
      const counter = el('span', 'dbg-step-count', `${stepIdx + 1} / ${trace.steps.length}`);
      scrubWrap.append(slider, counter);
      toolbar.append(scrubWrap);
    }

    const foot = el('div', 'dbg-foot');
    const hint = el('span', 'dbg-hint');
    if (breakpoints.size) {
      hint.textContent = `${breakpoints.size} breakpoint${breakpoints.size === 1 ? '' : 's'} active \u00b7 click gutter line numbers to toggle`;
    } else {
      hint.append(
        document.createTextNode('Click gutter numbers for breakpoints \u00b7 '),
        el('kbd', 'dbg-kbd', '\u2190'),
        el('kbd', 'dbg-kbd', '\u2192'),
        document.createTextNode(' step \u00b7 '),
        el('kbd', 'dbg-kbd', 'Space'),
        document.createTextNode(' play'),
      );
    }
    foot.append(hint);

    let paneNode;
    if (activeTab === 'macros') paneNode = renderMacrosPane();
    else if (activeTab === 'types') paneNode = renderInlineLayoutsPane({ trace, source: lastTracedSource });
    else if (activeTab === 'compiler') {
      paneNode = renderInlineCompilerPane({
        source: lastTracedSource,
        trace,
        request,
        onHighlightLine: ln => { hoveredCompilerLine = ln; syncLineHighlights(); },
      });
    } else {
      paneNode = renderRuntimePane();
    }

    panel.replaceChildren(topbar, ...(toolbar ? [toolbar] : []), paneNode, foot);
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
    hoveredCompilerLine = null;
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

// Step-by-step Vesper evaluator, modal ownership & disjoint borrow tracker,
// algebraic effect handler engine, and static layout analyzer.
import { parseVesper } from './vesper-parse.js';
import {
  INT_SPECS, wrapInt, mkInt, mkFloat, mkBool, mkUnit, mkChar, mkStr,
  EffectSignal, evalIntBinOp, evalFloatBinOp, evalCast,
  someVal, noneVal, okVal, errVal, deepCloneValue, valuesEqual, formatOutput,
} from './vesper-runtime.js';
import {
  indexProgram, inferOwnershipMode, consumeBox, captureSnapshot, formatMacroVarName,
} from './vesper-heap.js';
import { tryCallBuiltinPath, tryCallBuiltinMethod } from './vesper-builtins.js';

export function extractDeclarations(ast) {
  const decls = {
    structs: [], enums: [], quotients: [], traits: [], effects: [],
    functions: [], sugars: ast.sugarDecls || [], verifyNotes: ast.verifyNotes || [],
  };
  for (const it of ast.items) {
    if (it.kind === 'struct') {
      decls.structs.push({
        name: it.name, generics: it.generics, mode: it.mode, tiled: it.tiled,
        fields: it.fields.map(f => ({ name: f.name, ty: f.ty, isGhost: f.isGhost, lane: f.lane })),
        line: it.line,
      });
    } else if (it.kind === 'enum') {
      decls.enums.push({
        name: it.name, generics: it.generics, mode: it.mode, reprType: it.reprType, isRepr: it.isRepr,
        variants: it.variants.map(v => ({ name: v.name, shape: v.shape, isLazy: v.isLazy, fields: v.fields })),
        line: it.line,
      });
    } else if (it.kind === 'quotient') {
      decls.quotients.push({
        name: it.name, mode: it.mode, reprType: it.reprType, eqFn: it.eqFn,
        methods: it.methods.map(m => m.name), line: it.line,
      });
    } else if (it.kind === 'trait' || it.kind === 'model') {
      decls.traits.push({
        kind: it.kind, name: it.name, traitName: it.traitName || null, targetType: it.targetType || null,
        methods: it.methods.map(m => m.name), line: it.line,
      });
    } else if (it.kind === 'effect') {
      decls.effects.push({
        name: it.name, mode: it.mode, alias: it.alias,
        ops: it.ops.map(o => `${o.name}(${o.params.map(p => `${p.name}: ${p.ty}`).join(', ')}) -> ${o.retType}`),
        line: it.line,
      });
    } else if (it.kind === 'fn') {
      decls.functions.push({
        name: it.name, generics: it.generics, retType: it.retType, eff: it.eff,
        isFip: it.isFip, isRealtime: it.isRealtime, isGhost: it.isGhost, isGen: it.isGen, isTest: it.isTest,
        params: it.params.map(p => ({
          name: p.name, passMode: p.passMode, ty: p.ty, isGhost: p.isGhost, projections: p.projections,
        })),
        hasBody: Boolean(it.body), line: it.line,
      });
    }
  }
  return decls;
}

export function discoverEntries(ast) {
  const fns = ast.items.filter(it => it.kind === 'fn' && it.body && !it.isGen);
  const entries = [];
  const mainFn = fns.find(f => f.name === 'main');
  if (mainFn) entries.push({ name: 'main', label: 'fn main()', fn: mainFn, kind: 'main' });
  for (const f of fns) {
    if (f.name === 'main') continue;
    if (f.isTest && f.params.length === 0) {
      entries.push({ name: f.name, label: `@test fn ${f.name}()`, fn: f, kind: 'test' });
    } else if (f.params.length === 0 && !f.eff) {
      entries.push({ name: f.name, label: `fn ${f.name}()`, fn: f, kind: 'zero_arg' });
    }
  }
  return entries;
}

class ReturnSignal { constructor(value) { this.value = value; } }
class BreakSignal { constructor(value = mkUnit()) { this.value = value; } }
class ContinueSignal {}
class HandlerAbort { constructor(handlerId, value) { this.handlerId = handlerId; this.value = value; } }
class NonTailResumeSuspend { constructor(replyVal, newState, hasNewState) { this.replyVal = replyVal; this.newState = newState; this.hasNewState = hasNewState; } }

export class Tracer {
  constructor(ast, { maxSteps = 1500, maxFuel = 80000 } = {}) {
    this.ast = ast;
    this.maxSteps = maxSteps;
    this.maxFuel = maxFuel;
    this.fuel = 0;
    this.recording = true;
    this.lastHeapNote = '';
    this.currentMeta = null;
    this.currentIsMacroStep = false;

    this.structs = new Map();
    this.enums = new Map();
    this.quotients = new Map();
    this.methods = new Map();
    this.traits = new Map();
    this.models = new Map();
    this.defaultModels = [];
    this.activeModels = [];
    this.effects = new Map();
    this.effectOps = new Map();
    this.consts = new Map();
    this.fns = new Map();

    this.heap = new Map();
    this.nextHeapId = 0;
    this.regions = [];
    this.nextRegionId = 0;
    this.handlers = [];
    this.nextHandlerId = 0;
    this.frames = [];
    this.steps = [];
    indexProgram(this, ast);
  }

  baseTypeName(ty) {
    return (ty || '').replace(/\[.*$/, '').replace(/^Self\b.*/, 'Self').trim();
  }

  tick() {
    if (++this.fuel > this.maxFuel) throw new Error('Execution fuel budget exceeded (80,000 steps).');
  }

  record(line, kind, summary) {
    if (!this.recording || this.steps.length >= this.maxSteps) {
      this.lastHeapNote = '';
      return;
    }
    const top = this.frames[this.frames.length - 1];
    if (top && line) top.line = line;
    this.steps.push(captureSnapshot(this, line || top?.line || 1, kind, summary));
    this.lastHeapNote = '';
  }

  evalConstExpr(expr, ty = null) {
    const dummy = this.createFrame('<const>', 1);
    const val = this.evalExpr(expr, dummy);
    if (ty && INT_SPECS[ty] && val.tag === 'int') return mkInt(wrapInt(val.val, ty), ty);
    return val;
  }

  createFrame(name, line, opts = {}) {
    return {
      name,
      line,
      bindings: new Map(),
      parentFrame: opts.parentFrame || null,
      isFip: Boolean(opts.isFip),
      isRealtime: Boolean(opts.isRealtime),
      isGhost: Boolean(opts.isGhost),
      fipFreeList: [],
      defers: [],
    };
  }

  findBinding(frame, name) {
    let cur = frame;
    while (cur) {
      if (cur.bindings.has(name)) return { binding: cur.bindings.get(name), ownerFrame: cur };
      cur = cur.parentFrame;
    }
    return null;
  }

  defineBinding(frame, name, value, opts = {}) {
    if (name === '_') return;
    const isGhost = Boolean(opts.isGhost || frame.isGhost);
    const ownership = isGhost ? 'ghost' : (opts.ownership || inferOwnershipMode(this, opts.ty || '', value));
    const status = value?.tag === 'uninit' ? 'uninit' : isGhost ? 'erased @0' : 'live';
    frame.bindings.set(name, {
      name,
      value: isGhost && value?.tag !== 'ghost' ? { tag: 'ghost', inner: value } : value,
      ty: opts.ty || '',
      ownership,
      passMode: opts.passMode || 'val',
      status,
      isMut: Boolean(opts.isMut),
      placeRef: opts.placeRef || null,
      locks: null,
    });
  }

  resolvePlace(rawExpr, frame) {
    let expr = rawExpr;
    let explicitMode = null;
    while (expr.kind === 'mode') {
      explicitMode = expr.mode;
      expr = expr.expr;
    }
    if (expr.kind === 'group_proj') {
      const inner = this.resolvePlace(expr.expr, frame);
      return { ...inner, projections: expr.projections, mode: explicitMode || 'proj' };
    }
    if (expr.kind === 'path' && expr.segs.length === 1) {
      const name = expr.segs[0];
      const found = this.findBinding(frame, name);
      if (found) {
        const { binding } = found;
        if (binding.placeRef) {
          return {
            ...binding.placeRef,
            mode: explicitMode,
            localBinding: binding,
          };
        }
        return {
          rootBinding: binding,
          path: [],
          mode: explicitMode,
          get: () => binding.value?.tag === 'ghost' ? binding.value.inner : binding.value,
          set: v => {
            binding.value = binding.ownership === 'ghost' ? { tag: 'ghost', inner: v } : v;
            if (binding.status === 'uninit' && v?.tag !== 'uninit') binding.status = 'live';
          },
          markMoved: () => {
            if (binding.ownership === 'affine' || binding.ownership === 'linear') {
              binding.status = 'moved';
            }
          },
        };
      }
    }
    if (expr.kind === 'field') {
      const base = this.resolvePlace(expr.expr, frame);
      const field = expr.field;
      return {
        rootBinding: base.rootBinding,
        path: [...(base.path || []), field],
        mode: explicitMode,
        get: () => {
          const cur = base.get();
          if (cur?.tag === 'tuple') return cur.items[Number(field)];
          if (cur?.tag === 'struct') return cur.fields[field];
          if (cur?.tag === 'box') return this.heap.get(cur.heapId)?.value?.fields?.[field];
          return undefined;
        },
        set: v => {
          let cur = base.get();
          if (!cur || cur.tag === 'uninit') {
            const structName = this.baseTypeName(base.rootBinding?.ty) || 'Struct';
            cur = { tag: 'struct', name: structName, fields: {} };
          } else {
            cur = { ...cur };
          }
          if (cur.tag === 'tuple') {
            const items = [...cur.items];
            items[Number(field)] = v;
            base.set({ ...cur, items });
          } else if (cur.tag === 'struct') {
            base.set({ ...cur, fields: { ...cur.fields, [field]: v } });
          }
        },
        markMoved: () => {},
      };
    }
    if (expr.kind === 'index') {
      const base = this.resolvePlace(expr.expr, frame);
      const idxVal = this.evalExpr(expr.index, frame);
      if (idxVal?.tag === 'range') {
        const sliceVal = this.evalExpr(expr, frame);
        const rangeLabel = `[${idxVal.lo?.val ?? 0}..${idxVal.inclusive ? '=' : ''}${idxVal.hi?.val ?? ''}]`;
        return {
          rootBinding: base.rootBinding,
          path: [...(base.path || []), rangeLabel],
          mode: explicitMode,
          get: () => sliceVal,
          set: () => {},
          markMoved: () => {},
        };
      }
      const idx = Number(idxVal.val);
      return {
        rootBinding: base.rootBinding,
        path: [...(base.path || []), `[${idx}]`],
        mode: explicitMode,
        get: () => {
          const cur = base.get();
          if (cur?.tag === 'seq') return this.heap.get(cur.heapId).items[idx];
          if (cur?.tag === 'slice') return (cur.getItems ? cur.getItems() : cur.items)[cur.start + idx];
          if (cur?.tag === 'array') return cur.items[idx];
          return undefined;
        },
        set: v => {
          const cur = base.get();
          if (cur?.tag === 'seq') this.heap.get(cur.heapId).items[idx] = v;
          else if (cur?.tag === 'slice') cur.setItem?.(idx, v);
          else if (cur?.tag === 'array') {
            const items = [...cur.items];
            items[idx] = v;
            base.set({ ...cur, items });
          }
        },
        markMoved: () => {},
      };
    }
    if (expr.kind === 'unary' && expr.op === '*') {
      const innerVal = this.evalExpr(expr.expr, frame);
      if (innerVal?.tag === 'region_handle') {
        const reg = this.regions.find(r => r.id === innerVal.regionId);
        const slot = reg?.slots[innerVal.slotId - 1];
        return {
          rootBinding: null, path: [], mode: explicitMode,
          get: () => innerVal.kind === 'elem_ref' ? slot.items[innerVal.elemIndex] : slot.value,
          set: v => { if (innerVal.kind === 'elem_ref') slot.items[innerVal.elemIndex] = v; else slot.value = v; },
          markMoved: () => {},
        };
      }
    }
    const evaluated = this.evalExpr(rawExpr, frame);
    let temp = evaluated;
    return {
      rootBinding: null, path: [], mode: explicitMode,
      get: () => temp, set: v => { temp = v; }, markMoved: () => {},
    };
  }

  evalArgValue(argExpr, frame, defaultMode = 'val') {
    let e = argExpr;
    let mode = defaultMode;
    while (e?.kind === 'mode') { mode = e.mode; e = e.expr; }
    if ((mode === 'sink' || mode === 'val') && e?.kind === 'path' && e.segs.length === 1) {
      const found = this.findBinding(frame, e.segs[0]);
      if (found) {
        const rawVal = found.binding.placeRef ? found.binding.placeRef.get() : found.binding.value;
        const val = rawVal?.tag === 'ghost' ? rawVal.inner : rawVal;
        if (found.binding.ownership === 'affine' || found.binding.ownership === 'linear' || mode === 'sink') {
          if (found.binding.ownership !== 'copy') found.binding.status = 'moved';
        }
        return found.binding.ownership === 'copy' ? deepCloneValue(val) : val;
      }
    }
    const v = this.evalExpr(e, frame);
    return mode === 'in' ? v : deepCloneValue(v);
  }

  forceLazyIfNeeded(val, boxHeapId = null) {
    let cur = val;
    while (cur?.tag === 'enum' && cur.isLazy && !cur.forced) {
      const enumDecl = this.enums.get(cur.enumName);
      const vDecl = enumDecl?.variants.find(v => v.name === cur.variant);
      if (!vDecl?.lazyBody) break;
      this.record(vDecl.line, 'lazy', `Forcing lazy ${cur.enumName}::${cur.variant} thunk to WHNF in place`);
      const lazyFrame = this.createFrame(`${cur.enumName}::${cur.variant} (lazy)`, vDecl.line);
      vDecl.fields.forEach((f, idx) => {
        const fv = cur.fields[f.name] ?? cur.fields[String(idx)];
        this.defineBinding(lazyFrame, f.name, fv, { ty: f.ty });
      });
      this.frames.push(lazyFrame);
      try {
        cur = this.evalExpr(vDecl.lazyBody, lazyFrame);
      } finally {
        this.frames.pop();
      }
      if (cur && typeof cur === 'object') cur = { ...cur, forced: true };
      if (boxHeapId !== null) {
        const cell = this.heap.get(boxHeapId);
        if (cell) {
          cell.value = cur;
          cell.note = 'WHNF forced in place';
        }
      }
    }
    return cur;
  }

  matchPattern(pat, val, bindingsOut, { isBorrow = false, place = null } = {}) {
    if (val?.tag === 'enum' && val.isLazy && !val.forced) {
      val = this.forceLazyIfNeeded(val);
      if (place) place.set(val);
    }
    if (pat.kind === 'wild' || pat.kind === 'rest') return true;
    if (pat.kind === 'or') {
      for (const alt of pat.alts) {
        const sub = new Map();
        if (this.matchPattern(alt, val, sub, { isBorrow, place })) {
          for (const [k, v] of sub) bindingsOut.set(k, v);
          return true;
        }
      }
      return false;
    }
    if (pat.kind === 'lit') {
      if (pat.litKind === 'unit') return val?.tag === 'unit';
      if (pat.litKind === 'int') return val?.tag === 'int' && BigInt(val.val) === BigInt(pat.value);
      if (pat.litKind === 'bool') return val?.tag === 'bool' && val.val === pat.value;
      if (pat.litKind === 'char') return (val?.tag === 'char' || val?.tag === 'int') && Number(val.val) === Number(pat.value);
      if (pat.litKind === 'str' || pat.litKind === 'bstr') return val?.val === pat.value;
      return false;
    }
    if (pat.kind === 'range') {
      const n = val?.tag === 'int' ? BigInt(val.val) : BigInt(val?.val ?? -1);
      const lo = BigInt(pat.lo.value);
      const hi = BigInt(pat.hi.value);
      return pat.inclusive ? (n >= lo && n <= hi) : (n >= lo && n < hi);
    }
    if (pat.kind === 'box') {
      if (val?.tag !== 'box') return false;
      const cell = this.heap.get(val.heapId);
      if (!cell) return false;
      let inner = cell.value;
      if (inner?.tag === 'enum' && inner.isLazy && !inner.forced) {
        inner = this.forceLazyIfNeeded(inner, val.heapId);
      }
      const sub = new Map();
      const innerPlace = isBorrow ? {
        rootBinding: place?.rootBinding || null,
        path: [...(place?.path || []), 'deref'],
        get: () => cell.value,
        set: nv => { cell.value = nv; },
        markMoved: () => {},
      } : null;
      if (!this.matchPattern(pat.inner, inner, sub, { isBorrow, place: innerPlace })) return false;
      if (!isBorrow) consumeBox(this, val.heapId);
      for (const [k, v] of sub) bindingsOut.set(k, v);
      return true;
    }
    if (pat.kind === 'tuple') {
      if ((val?.tag !== 'tuple' && val?.tag !== 'array') || val.items.length !== pat.items.length) return false;
      for (let i = 0; i < pat.items.length; i++) {
        const elemPlace = place ? {
          rootBinding: place.rootBinding, path: [...(place.path || []), String(i)],
          get: () => place.get().items[i],
          set: nv => { const cur = place.get(); const items = [...cur.items]; items[i] = nv; place.set({ ...cur, items }); },
          markMoved: () => {},
        } : null;
        if (!this.matchPattern(pat.items[i], val.items[i], bindingsOut, { isBorrow, place: elemPlace })) return false;
      }
      return true;
    }
    if (pat.kind === 'variant_unit') {
      const vName = pat.path.split('::').pop();
      if (val?.tag === 'enum') return val.variant === vName;
      if (this.consts.has(pat.path)) return valuesEqual(val, this.consts.get(pat.path));
      // Value enum discriminant check
      const [eName, varName] = pat.path.split('::');
      const eDecl = this.enums.get(eName);
      if (eDecl?.discMap?.has(varName) && val?.tag === 'int') return BigInt(val.val) === eDecl.discMap.get(varName);
      return false;
    }
    if (pat.kind === 'variant_tuple') {
      const vName = pat.path.split('::').pop();
      if (val?.tag !== 'enum' || val.variant !== vName) return false;
      const keys = Object.keys(val.fields || {});
      for (let i = 0; i < pat.args.length; i++) {
        if (pat.args[i].kind === 'rest') break;
        const fk = val.fields[String(i)] !== undefined ? String(i) : keys[i];
        const fPlace = (isBorrow && place) ? {
          rootBinding: place.rootBinding, path: [...(place.path || []), fk],
          get: () => place.get().fields[fk],
          set: nv => { const cur = place.get(); place.set({ ...cur, fields: { ...cur.fields, [fk]: nv } }); },
          markMoved: () => {},
        } : null;
        if (!this.matchPattern(pat.args[i], val.fields[fk], bindingsOut, { isBorrow, place: fPlace })) return false;
      }
      return true;
    }
    if (pat.kind === 'struct_pat') {
      const lastSeg = pat.path.split('::').pop();
      if (val?.tag === 'enum' && val.variant !== lastSeg) return false;
      if (val?.tag !== 'struct' && val?.tag !== 'enum') return false;
      for (const f of pat.fields) {
        const fPlace = (isBorrow && place) ? {
          rootBinding: place.rootBinding, path: [...(place.path || []), f.name],
          get: () => place.get().fields[f.name],
          set: nv => { const cur = place.get(); place.set({ ...cur, fields: { ...cur.fields, [f.name]: nv } }); },
          markMoved: () => {},
        } : null;
        if (!this.matchPattern(f.pat, val.fields[f.name], bindingsOut, { isBorrow, place: fPlace })) return false;
      }
      return true;
    }
    if (pat.kind === 'ident') {
      if (this.consts.has(pat.name)) return valuesEqual(val, this.consts.get(pat.name));
      // Check if uppercase bare identifier is a unit enum variant
      if (/^[A-Z]/.test(pat.name)) {
        for (const eDecl of this.enums.values()) {
          const vd = eDecl.variants.find(v => v.name === pat.name && v.shape === 'unit');
          if (vd) return val?.tag === 'enum' && val.variant === pat.name;
        }
      }
      bindingsOut.set(pat.name, {
        value: isBorrow ? val : deepCloneValue(val),
        isMut: pat.isMut,
        placeRef: (isBorrow && place) ? place : null,
        passMode: pat.mode || (isBorrow ? 'inout' : 'val'),
      });
      return true;
    }
    return false;
  }

  execBlock(block, parentFrame, label = null) {
    const scopeFrame = parentFrame;
    const savedKeys = new Set(scopeFrame.bindings.keys());
    const shadowed = new Map();
    for (const [k, v] of scopeFrame.bindings) shadowed.set(k, { ...v });

    try {
      let val = mkUnit();
      for (const st of block.stmts) {
        val = this.execStmt(st, scopeFrame);
      }
      if (block.tail) {
        val = this.evalExpr(block.tail, scopeFrame);
      }
      return val;
    } finally {
      // Drop block-local bindings (preserving mutations to outer bindings!)
      for (const k of [...scopeFrame.bindings.keys()]) {
        if (!savedKeys.has(k)) scopeFrame.bindings.delete(k);
      }
    }
  }

  execStmt(st, frame) {
    const prevMeta = this.currentMeta;
    if (st?.expLine || st?.expansionId) {
      this.currentMeta = { expLine: st.expLine || st.line, expansionId: st.expansionId || prevMeta?.expansionId || null, sugarName: st.sugarName || prevMeta?.sugarName || null, sugarCallLine: st.sugarCallLine || prevMeta?.sugarCallLine || null };
    }
    try {
      return this._execStmtInner(st, frame);
    } finally {
      this.currentMeta = prevMeta;
    }
  }

  _execStmtInner(st, frame) {
    this.tick();
    if (st.kind === 'let') {
      if (st.isUninit) {
        const bName = st.pat.kind === 'ident' ? st.pat.name : '_uninit';
        this.defineBinding(frame, bName, { tag: 'uninit' }, { ty: st.ty, isMut: st.isMut });
        this.record(st.line, 'stmt', `Declared uninitialized destination slot '${bName}: ${st.ty || '_'}'`);
        return mkUnit();
      }
      const prevRec = this.recording;
      if (st.isGhost) this.recording = true;
      const rhs = this.evalArgValue(st.init, frame, 'sink');
      this.recording = prevRec;
      const matched = new Map();
      if (!this.matchPattern(st.pat, rhs, matched)) {
        if (st.elseBlock) return this.execBlock(st.elseBlock, frame);
        throw new Error(`Line ${st.line}: refutable let pattern did not match`);
      }
      const names = [];
      let allHygienic = true;
      for (const [name, info] of matched) {
        this.defineBinding(frame, name, info.value, {
          ty: st.ty, isMut: st.isMut || info.isMut, isGhost: st.isGhost,
        });
        names.push(name);
        if (!name.startsWith("__hyg_") && !name.startsWith("__arg_")) allHygienic = false;
      }
      if (names.length) {
        const summary = names.map(n => {
          const b = frame.bindings.get(n);
          const disp = formatMacroVarName(n);
          const badge = b.ownership === "ghost" ? " [ghost @0]" : b.ownership === "linear" ? " [linear]" : "";
          return `${disp}${badge} = ${formatOutput(b.value, this.heap)}`;
        }).join(", ");
        this.currentIsMacroStep = allHygienic;
        this.record(st.line, "let", `Bound ${summary}`);
        this.currentIsMacroStep = false;
      }
      return mkUnit();
    }
    if (st.kind === 'defer') {
      frame.defers.push(st.expr);
      return mkUnit();
    }
    if (st.kind === 'expr') {
      const v = this.evalExpr(st.expr, frame);
      return st.semi ? mkUnit() : v;
    }
    if (st.kind === 'fn') {
      this.fns.set(st.name, st);
      return mkUnit();
    }
    if (st.kind === 'const') {
      this.consts.set(st.name, this.evalExpr(st.expr, frame));
      return mkUnit();
    }
    return mkUnit();
  }

  evalExpr(expr, frame) {
    this.tick();
    if (!expr) return mkUnit();
    const prevMeta = this.currentMeta;
    if (expr.expLine || expr.expansionId) {
      this.currentMeta = { expLine: expr.expLine || expr.line, expansionId: expr.expansionId || prevMeta?.expansionId || null, sugarName: expr.sugarName || prevMeta?.sugarName || null, sugarCallLine: expr.sugarCallLine || prevMeta?.sugarCallLine || null };
    }
    try {
      return this._evalExprInner(expr, frame);
    } finally {
      this.currentMeta = prevMeta;
    }
  }

  _evalExprInner(expr, frame) {

    switch (expr.kind) {
      case 'int': return mkInt(expr.value, expr.intType);
      case 'float': return mkFloat(expr.value, expr.floatType);
      case 'str': return mkStr(expr.value);
      case 'bstr': return { tag: 'bstr', val: expr.value };
      case 'char': return mkChar(expr.value);
      case 'bool': return mkBool(expr.value);
      case 'unit': return mkUnit();
      case 'uninit': return { tag: 'uninit' };
      case 'mode': return this.evalArgValue(expr, frame, expr.mode);
      case 'block': return this.execBlock(expr, frame);

      case 'with_model': {
        this.activeModels.push(expr.modelName);
        this.record(expr.line, 'stmt', `Activated scoped model '${expr.modelName}'`);
        try {
          return this.execBlock(expr.body, frame);
        } finally {
          this.activeModels.pop();
        }
      }

      case 'return': {
        const v = expr.expr ? this.evalArgValue(expr.expr, frame, 'sink') : mkUnit();
        this.record(expr.line, 'return', `Return ${formatOutput(v, this.heap)}`);
        throw new ReturnSignal(v);
      }
      case 'break': {
        const v = expr.expr ? this.evalExpr(expr.expr, frame) : mkUnit();
        throw new BreakSignal(v);
      }
      case 'continue': throw new ContinueSignal();

      case 'if': {
        const c = this.evalExpr(expr.cond, frame);
        this.record(expr.line, 'branch', `Condition -> ${c.val ? 'true (then)' : 'false (else)'}`);
        if (c.val) return this.execBlock(expr.thenBranch, frame);
        if (expr.elseBranch) return this.evalExpr(expr.elseBranch, frame);
        return mkUnit();
      }

      case 'if_let': {
        const scrut = this.evalExpr(expr.scrut, frame);
        const matched = new Map();
        if (this.matchPattern(expr.pat, scrut, matched)) {
          const saved = new Map(frame.bindings);
          for (const [k, info] of matched) this.defineBinding(frame, k, info.value, { isMut: info.isMut });
          this.record(expr.line, 'branch', `if let matched ${formatOutput(scrut, this.heap)}`);
          try {
            return this.execBlock(expr.thenBranch, frame);
          } finally {
            for (const k of [...frame.bindings.keys()]) if (!saved.has(k)) frame.bindings.delete(k);
          }
        }
        if (expr.elseBranch) return this.evalExpr(expr.elseBranch, frame);
        return mkUnit();
      }

      case 'match': {
        const isScrutBorrow = expr.isInout || (
          expr.scrut.kind === 'path' && expr.scrut.segs.length === 1 &&
          ['in', 'inout'].includes(this.findBinding(frame, expr.scrut.segs[0])?.binding.passMode)
        );
        const place = isScrutBorrow ? this.resolvePlace(expr.scrut, frame) : null;
        const scrut = place ? place.get() : this.evalArgValue(expr.scrut, frame, 'sink');
        for (const arm of expr.arms) {
          const matched = new Map();
          if (this.matchPattern(arm.pat, scrut, matched, { isBorrow: isScrutBorrow, place })) {
            const saved = new Set(frame.bindings.keys());
            const shadowed = new Map();
            for (const [k, info] of matched) {
              if (frame.bindings.has(k)) shadowed.set(k, frame.bindings.get(k));
              this.defineBinding(frame, k, info.value, {
                isMut: info.isMut || expr.isInout,
                placeRef: info.placeRef,
                passMode: info.passMode,
              });
            }
            let guardOk = true;
            if (arm.guard) guardOk = Boolean(this.evalExpr(arm.guard, frame).val);
            if (!guardOk) {
              for (const k of matched.keys()) {
                if (shadowed.has(k)) frame.bindings.set(k, shadowed.get(k));
                else frame.bindings.delete(k);
              }
              continue;
            }
            this.record(arm.line, 'branch', `Matched arm at L${arm.line}`);
            try {
              return this.evalExpr(arm.body, frame);
            } finally {
              for (const k of [...frame.bindings.keys()]) {
                if (shadowed.has(k)) frame.bindings.set(k, shadowed.get(k));
                else if (!saved.has(k)) frame.bindings.delete(k);
              }
            }
          }
        }
        throw new Error(`Line ${expr.line}: non-exhaustive match on ${formatOutput(scrut, this.heap)}`);
      }

      case 'while': {
        while (this.evalExpr(expr.cond, frame).val) {
          this.tick();
          try {
            this.execBlock(expr.body, frame);
          } catch (sig) {
            if (sig instanceof ContinueSignal) continue;
            if (sig instanceof BreakSignal) return sig.value;
            throw sig;
          }
        }
        return mkUnit();
      }

      case 'while_let': {
        while (true) {
          this.tick();
          const scrut = this.evalExpr(expr.scrut, frame);
          const matched = new Map();
          if (!this.matchPattern(expr.pat, scrut, matched)) break;
          const saved = new Set(frame.bindings.keys());
          for (const [k, info] of matched) this.defineBinding(frame, k, info.value, { isMut: info.isMut });
          try {
            this.execBlock(expr.body, frame);
          } catch (sig) {
            if (sig instanceof ContinueSignal) continue;
            if (sig instanceof BreakSignal) return sig.value;
            throw sig;
          } finally {
            for (const k of [...frame.bindings.keys()]) if (!saved.has(k)) frame.bindings.delete(k);
          }
        }
        return mkUnit();
      }

      case 'loop': {
        while (true) {
          this.tick();
          try {
            this.execBlock(expr.body, frame);
          } catch (sig) {
            if (sig instanceof ContinueSignal) continue;
            if (sig instanceof BreakSignal) return sig.value;
            throw sig;
          }
        }
      }

      case 'for': {
        const iterVal = this.evalExpr(expr.iter, frame);
        let elements = [];
        if (iterVal.tag === 'range') {
          const lo = BigInt(iterVal.lo.val);
          const hi = BigInt(iterVal.hi.val);
          const ty = iterVal.lo.ty || iterVal.hi.ty || 'u64';
          for (let cur = lo; iterVal.inclusive ? cur <= hi : cur < hi; cur += 1n) {
            elements.push(mkInt(cur, ty));
          }
        } else if (iterVal.tag === 'array' || iterVal.tag === 'tuple') {
          elements = iterVal.items;
        } else if (iterVal.tag === 'seq') {
          elements = [...this.heap.get(iterVal.heapId).items];
        } else if (iterVal.tag === 'slice') {
          const arr = iterVal.getItems ? iterVal.getItems() : iterVal.items;
          elements = arr.slice(iterVal.start, iterVal.end);
        }
        for (const elem of elements) {
          this.tick();
          const matched = new Map();
          this.matchPattern(expr.pat, elem, matched);
          const saved = new Set(frame.bindings.keys());
          const shadowed = new Map();
          for (const [k, info] of matched) {
            if (frame.bindings.has(k)) shadowed.set(k, frame.bindings.get(k));
            this.defineBinding(frame, k, info.value, { isMut: info.isMut });
          }
          try {
            this.execBlock(expr.body, frame);
          } catch (sig) {
            if (sig instanceof ContinueSignal) continue;
            if (sig instanceof BreakSignal) return sig.value;
            throw sig;
          } finally {
            for (const k of [...frame.bindings.keys()]) {
              if (shadowed.has(k)) frame.bindings.set(k, shadowed.get(k));
              else if (!saved.has(k)) frame.bindings.delete(k);
            }
          }
        }
        return mkUnit();
      }

      case 'region': {
        const capVal = Number(this.evalExpr(expr.cap, frame).val);
        const reg = {
          id: ++this.nextRegionId, name: expr.name, capacity: capVal,
          used: 0, peak: 0, slots: [], checkpoints: [],
        };
        this.regions.push(reg);
        const saved = frame.bindings.get(expr.name);
        this.defineBinding(frame, expr.name, { tag: 'region_token', regionId: reg.id, regionName: reg.name }, { ownership: 'linear', ty: `Region[${capVal}]` });
        this.record(expr.line, 'region', `Entered scoped region '${expr.name}' (${capVal} B arena)`);
        try {
          const res = this.execBlock(expr.body, frame);
          this.record(expr.line, 'region', `Exited region '${expr.name}' (reclaimed ${reg.used} B in O(1))`);
          return res;
        } finally {
          this.regions.pop();
          if (saved) frame.bindings.set(expr.name, saved);
          else frame.bindings.delete(expr.name);
        }
      }

      case 'handle': return this.evalHandle(expr, frame);

      case 'range': {
        const lo = expr.left ? this.evalExpr(expr.left, frame) : mkInt(0n, 'u64');
        const hi = expr.right ? this.evalExpr(expr.right, frame) : null;
        return { tag: 'range', lo, hi, inclusive: expr.inclusive };
      }

      case 'tuple': return { tag: 'tuple', items: expr.items.map(it => this.evalExpr(it, frame)) };
      case 'array': return { tag: 'array', items: expr.items.map(it => this.evalExpr(it, frame)) };
      case 'array_repeat': {
        const v = this.evalExpr(expr.value, frame);
        const cnt = Number(this.evalExpr(expr.count, frame).val);
        return { tag: 'array', items: Array.from({ length: cnt }, () => deepCloneValue(v)) };
      }

      case 'closure': {
        return {
          tag: 'closure',
          params: expr.params,
          body: expr.body,
          parentFrame: frame,
          line: expr.line,
        };
      }

      case 'struct_lit': {
        const fields = {};
        if (expr.base) {
          const baseVal = this.evalExpr(expr.base, frame);
          Object.assign(fields, deepCloneValue(baseVal).fields || {});
        }
        for (const f of expr.fields) {
          fields[f.name] = this.evalArgValue(f.expr, frame, 'sink');
        }
        if (expr.segs.length >= 2) {
          const enumName = expr.segs[0];
          const variant = expr.segs[1];
          const eDecl = this.enums.get(enumName);
          const vDecl = eDecl?.variants.find(v => v.name === variant);
          return { tag: 'enum', enumName, variant, shape: 'struct', fields, isLazy: Boolean(vDecl?.isLazy) };
        }
        const isQuotient = this.quotients.has(expr.path);
        const mode = isQuotient ? this.quotients.get(expr.path).mode : (this.structs.get(expr.path)?.mode || 'affine');
        return { tag: 'struct', name: expr.path, mode, isQuotient, fields };
      }

      case 'path': return this.evalPath(expr, frame);

      case 'unary': {
        const v = this.evalExpr(expr.expr, frame);
        if (expr.op === '-') return v.tag === 'float' ? mkFloat(-v.val, v.ty) : evalIntBinOp('-', mkInt(0n, v.ty || 'i64'), v);
        if (expr.op === '!') return v.tag === 'bool' ? mkBool(!v.val) : mkInt(wrapInt(~BigInt(v.val), v.ty || 'u64'), v.ty || 'u64');
        if (expr.op === '*') {
          if (v.tag === 'region_handle') {
            const reg = this.regions.find(r => r.id === v.regionId);
            const slot = reg?.slots[v.slotId - 1];
            return deepCloneValue(v.kind === 'elem_ref' ? slot.items[v.elemIndex] : slot.value);
          }
          if (v.tag === 'box') return deepCloneValue(this.heap.get(v.heapId).value);
        }
        return v;
      }

      case 'cast': {
        let v = this.evalExpr(expr.expr, frame);
        if (v?.tag === 'enum') {
          const eDecl = this.enums.get(v.enumName);
          const disc = v.rawDisc ?? eDecl?.discMap?.get(v.variant) ?? 0n;
          v = mkInt(disc, eDecl?.reprType || 'i64');
        }
        return evalCast(expr.op, v, expr.ty);
      }

      case 'binary': {
        if (expr.op === '&&') {
          const l = this.evalExpr(expr.left, frame);
          return l.val ? this.evalExpr(expr.right, frame) : mkBool(false);
        }
        if (expr.op === '||') {
          const l = this.evalExpr(expr.left, frame);
          return l.val ? mkBool(true) : this.evalExpr(expr.right, frame);
        }
        if (expr.op === '??') {
          const l = this.evalExpr(expr.left, frame);
          if (l?.tag === 'enum' && (l.variant === 'Some' || l.variant === 'Ok')) {
            return deepCloneValue(l.fields['0']);
          }
          return this.evalExpr(expr.right, frame);
        }
        const l = this.evalExpr(expr.left, frame);
        const r = this.evalExpr(expr.right, frame);
        if (l.tag === 'float' || r.tag === 'float') return evalFloatBinOp(expr.op, l, r);
        if (l.tag === 'bool' && r.tag === 'bool') {
          if (expr.op === '==') return mkBool(l.val === r.val);
          if (expr.op === '!=') return mkBool(l.val !== r.val);
          if (expr.op === '&') return mkBool(l.val && r.val);
          if (expr.op === '|') return mkBool(l.val || r.val);
          if (expr.op === '^') return mkBool(l.val !== r.val);
        }
        if (l.tag === 'char' || r.tag === 'char') {
          return evalIntBinOp(expr.op, mkInt(BigInt(l.val), 'u32'), mkInt(BigInt(r.val), 'u32'));
        }
        if ((expr.op === '==' || expr.op === '!=') && (l.tag !== 'int' || r.tag !== 'int')) {
          const eq = valuesEqual(l, r);
          return mkBool(expr.op === '==' ? eq : !eq);
        }
        return evalIntBinOp(expr.op, l, r);
      }

      case 'try': {
        const v = this.evalExpr(expr.expr, frame);
        if (v?.tag === 'enum') {
          if (v.variant === 'Ok' || v.variant === 'Some') return deepCloneValue(v.fields['0']);
          if (v.variant === 'Err') {
            // If enclosing fn returns Result, early-return Err; if it has eff [Fail], raise Fail!
            const curFn = this.fns.get(frame.name);
            if (curFn?.eff?.includes('Fail') && !curFn.retType.startsWith('Result')) {
              return this.performEffect('Fail', 'raise', [deepCloneValue(v.fields['0'])], null, expr.line);
            }
            throw new ReturnSignal(v);
          }
          if (v.variant === 'None') throw new ReturnSignal(noneVal());
        }
        return v;
      }

      case 'assign': {
        const place = this.resolvePlace(expr.lhs, frame);
        const rhs = this.evalArgValue(expr.rhs, frame, 'sink');
        let nextVal = rhs;
        if (expr.op !== '=') {
          const baseOp = expr.op.slice(0, -1);
          const cur = place.get();
          nextVal = cur.tag === 'float' ? evalFloatBinOp(baseOp, cur, rhs) : evalIntBinOp(baseOp, cur, rhs);
        }
        place.set(nextVal);
        const targetLabel = place.rootBinding ? [place.rootBinding.name, ...(place.path || [])].join('.') : 'place';
        this.record(expr.line, 'assign', `Updated ${targetLabel} = ${formatOutput(nextVal, this.heap)}`);
        return mkUnit();
      }

      case 'field': {
        const target = this.evalExpr(expr.expr, frame);
        if (target?.tag === 'tuple') return deepCloneValue(target.items[Number(expr.field)]);
        if (target?.tag === 'struct') return deepCloneValue(target.fields[expr.field]);
        if (target?.tag === 'box') return deepCloneValue(this.heap.get(target.heapId)?.value?.fields?.[expr.field]);
        return mkUnit();
      }

      case 'index': {
        const target = this.evalExpr(expr.expr, frame);
        const idxVal = this.evalExpr(expr.index, frame);
        if (idxVal?.tag === 'range') {
          const arr = target.tag === 'seq' ? this.heap.get(target.heapId).items
            : target.tag === 'slice' ? (target.getItems ? target.getItems() : target.items).slice(target.start, target.end)
            : target.items || [];
          const s = Number(idxVal.lo?.val ?? 0);
          const e = idxVal.hi ? Number(idxVal.hi.val) + (idxVal.inclusive ? 1 : 0) : arr.length;
          if (target.tag === 'seq') {
            const cell = this.heap.get(target.heapId);
            return { tag: 'slice', heapId: cell.id, start: s, end: e, getItems: () => cell.items, setItem: (i, v) => { cell.items[i] = v; } };
          }
          if (target.tag === 'slice') {
            return { ...target, start: target.start + s, end: target.start + e };
          }
          return {
            tag: 'slice', heapId: null, start: s, end: e, items: target.items,
            getItems: () => target.items, setItem: (i, v) => { target.items[i] = v; },
          };
        }
        const idx = Number(idxVal.val);
        const items = target.tag === 'seq' ? this.heap.get(target.heapId).items
          : target.tag === 'slice' ? (target.getItems ? target.getItems() : target.items).slice(target.start, target.end)
          : target.items || [];
        if (expr.checked) {
          return (idx >= 0 && idx < items.length) ? someVal(deepCloneValue(items[idx])) : noneVal();
        }
        if (idx < 0 || idx >= items.length) {
          return this.performEffect('Fail', 'raise', [{ tag: 'enum', enumName: 'RuntimeError', variant: 'BoundsCheck', shape: 'unit', fields: {} }], null, expr.line);
        }
        return deepCloneValue(items[idx]);
      }

      case 'method_call': return this.evalMethodCall(expr, frame);
      case 'call': return this.evalCall(expr, frame);
      case 'macro_call': return mkInt(42n, 'i64');
      default: return mkUnit();
    }
  }

  evalPath(expr, frame) {
    const { path, segs } = expr;
    if (segs.length === 1) {
      const found = this.findBinding(frame, path);
      if (found) {
        const b = found.binding;
        const rawVal = b.placeRef ? b.placeRef.get() : b.value;
        return rawVal?.tag === 'ghost' ? rawVal.inner : rawVal;
      }
      if (this.consts.has(path)) return deepCloneValue(this.consts.get(path));
      if (this.fns.has(path)) return { tag: 'fn_ref', fnDecl: this.fns.get(path), name: path };
      if (path === 'None') return noneVal();
      for (const eDecl of this.enums.values()) {
        const vd = eDecl.variants.find(v => v.name === path && v.shape === 'unit');
        if (vd) {
          if (eDecl.reprType && !eDecl.isRepr) return mkInt(vd.discVal, eDecl.reprType === '_' ? 'i64' : eDecl.reprType);
          return { tag: 'enum', enumName: eDecl.name, variant: vd.name, shape: 'unit', fields: {}, rawDisc: vd.discVal };
        }
      }
    }
    if (this.consts.has(path)) return deepCloneValue(this.consts.get(path));
    if (segs.length === 2) {
      const [lhs, rhs] = segs;
      if (lhs === 'Option' && rhs === 'None') return noneVal();
      if (lhs === 'MemoryOrder') return { tag: 'enum', enumName: 'MemoryOrder', variant: rhs, shape: 'unit', fields: {} };
      const eDecl = this.enums.get(lhs);
      if (eDecl) {
        const vd = eDecl.variants.find(v => v.name === rhs);
        if (vd && vd.shape === 'unit') {
          if (eDecl.reprType && !eDecl.isRepr) return mkInt(vd.discVal, eDecl.reprType === '_' ? 'i64' : eDecl.reprType);
          return { tag: 'enum', enumName: lhs, variant: rhs, shape: 'unit', fields: {}, rawDisc: vd.discVal };
        }
      }
      const method = this.methods.get(lhs)?.get(rhs);
      if (method) return { tag: 'fn_ref', fnDecl: method, name: path };
    }
    return { tag: 'fn_ref', name: path };
  }

  evalMethodCall(expr, frame) {
    // Check labeled effect invoke `fast.emit(x)` or region method `arena.box(...)`
    if (expr.receiver.kind === 'path' && expr.receiver.segs.length === 1) {
      const rName = expr.receiver.segs[0];
      const lblHandler = [...this.handlers].reverse().find(h => h.label === rName);
      if (lblHandler && !this.findBinding(frame, rName)) {
        const args = expr.args.map(a => this.evalArgValue(a, frame, 'sink'));
        return this.performEffect(lblHandler.effects[0], expr.method, args, rName, expr.line);
      }
    }

    const recvPlace = this.resolvePlace(expr.receiver, frame);
    const recvVal = recvPlace.get();

    const builtinRes = tryCallBuiltinMethod(this, recvPlace, recvVal, expr.method, expr.args, frame);
    if (builtinRes !== undefined) return builtinRes;

    // Stored closure field `(s.f)(args)` written as `s.f(args)`
    if (recvVal?.tag === 'struct' && recvVal.fields?.[expr.method]?.tag === 'closure') {
      const cl = recvVal.fields[expr.method];
      return this.invokeClosureWithExprs(cl, expr.args, frame, expr.line);
    }

    // Resolve user method across active `with model`, `use model`, inherent `impl`, `quotient`, or default `trait`
    const typeName = recvVal?.tag === 'struct' ? recvVal.name
      : recvVal?.tag === 'enum' ? recvVal.enumName
      : recvVal?.tag === 'int' ? (recvVal.ty || 'i64')
      : '';

    let fnDecl = null;
    for (let i = this.activeModels.length - 1; i >= 0 && !fnDecl; i--) {
      const m = this.models.get(this.activeModels[i]);
      if (m && (!typeName || m.target === typeName)) {
        fnDecl = m.methods.find(mt => mt.name === expr.method) || null;
      }
    }
    if (!fnDecl) fnDecl = this.methods.get(typeName)?.get(expr.method) || null;
    if (!fnDecl) {
      for (const mName of this.defaultModels) {
        const m = this.models.get(mName);
        if (m && (!typeName || m.target === typeName)) {
          fnDecl = m.methods.find(mt => mt.name === expr.method) || null;
          if (fnDecl) break;
        }
      }
    }
    if (!fnDecl) {
      for (const m of this.models.values()) {
        if (m.target === typeName) {
          fnDecl = m.methods.find(mt => mt.name === expr.method) || null;
          if (fnDecl) break;
        }
      }
    }
    if (!fnDecl) {
      for (const tr of this.traits.values()) {
        const tm = tr.methods.find(mt => mt.name === expr.method && mt.body);
        if (tm) { fnDecl = tm; break; }
      }
    }
    if (!fnDecl) throw new Error(`Line ${expr.line}: unknown method '${expr.method}' on ${typeName || recvVal?.tag}`);

    const selfParam = fnDecl.params[0];
    const selfExpr = { kind: 'mode', mode: selfParam?.passMode || 'val', expr: expr.receiver, line: expr.line };
    return this.invokeFnDecl(fnDecl, [selfExpr, ...expr.args], frame, expr.line, `${typeName}::${expr.method}`);
  }

  evalCall(expr, frame) {
    if (expr.callee.kind === 'path') {
      const { path, segs } = expr.callee;

      // 1. Local closure / fn binding
      if (segs.length === 1) {
        const found = this.findBinding(frame, path);
        if (found && (found.binding.value?.tag === 'closure' || found.binding.value?.tag === 'fn_ref')) {
          const target = found.binding.value;
          if (target.tag === 'closure') return this.invokeClosureWithExprs(target, expr.args, frame, expr.line);
          if (target.fnDecl) return this.invokeFnDecl(target.fnDecl, expr.args, frame, expr.line, target.name);
        }
      }

      // 2. Built-ins (`Box::new`, `ChunkSeq::new`, `swap`, `replace`, intrinsics)
      const builtin = tryCallBuiltinPath(this, path, expr.args, frame);
      if (builtin !== undefined) return builtin;

      // 3. Algebraic Effect Operations (`Fail::raise(...)`, `Serial::issue()`, `fast::emit(...)`, or bare `raise(...)`)
      if (path === 'Fail::raise' || path === 'raise') {
        const args = expr.args.map(a => this.evalArgValue(a, frame, 'sink'));
        return this.performEffect('Fail', 'raise', args, null, expr.line);
      }
      if (segs.length === 2) {
        const [lhs, rhs] = segs;
        const lblHandler = [...this.handlers].reverse().find(h => h.label === lhs);
        if (lblHandler) {
          const args = expr.args.map(a => this.evalArgValue(a, frame, 'sink'));
          return this.performEffect(lblHandler.effects[0], rhs, args, lhs, expr.line);
        }
        if (this.effects.has(lhs) || [...this.handlers].some(h => h.effects.includes(lhs))) {
          const args = expr.args.map(a => this.evalArgValue(a, frame, 'sink'));
          return this.performEffect(lhs, rhs, args, null, expr.line);
        }
      }
      if (this.effectOps.has(path) && !this.fns.has(path)) {
        const { effect, op } = this.effectOps.get(path);
        const args = expr.args.map(a => this.evalArgValue(a, frame, 'sink'));
        return this.performEffect(effect, op, args, null, expr.line);
      }

      // 4. Enum tuple constructors (`Enum::Variant(...)` or bare `Variant(...)`)
      if (segs.length === 2 && this.enums.has(segs[0])) {
        const eDecl = this.enums.get(segs[0]);
        const vDecl = eDecl.variants.find(v => v.name === segs[1]);
        if (vDecl) {
          const fields = {};
          expr.args.forEach((a, idx) => {
            const val = this.evalArgValue(a, frame, 'sink');
            const key = vDecl.fields[idx]?.name ?? String(idx);
            fields[key] = val;
            fields[String(idx)] = val;
          });
          return { tag: 'enum', enumName: segs[0], variant: segs[1], shape: 'tuple', fields, isLazy: Boolean(vDecl.isLazy) };
        }
      }
      if (segs.length === 1 && /^[A-Z]/.test(path)) {
        if (this.structs.has(path) && this.structs.get(path).tuple) {
          const fields = {};
          expr.args.forEach((a, idx) => { fields[String(idx)] = this.evalArgValue(a, frame, 'sink'); });
          return { tag: 'struct', name: path, mode: this.structs.get(path).mode, fields };
        }
        for (const eDecl of this.enums.values()) {
          const vDecl = eDecl.variants.find(v => v.name === path && v.shape === 'tuple');
          if (vDecl) {
            const fields = {};
            expr.args.forEach((a, idx) => {
              const val = this.evalArgValue(a, frame, 'sink');
              const key = vDecl.fields[idx]?.name ?? String(idx);
              fields[key] = val;
              fields[String(idx)] = val;
            });
            return { tag: 'enum', enumName: eDecl.name, variant: path, shape: 'tuple', fields, isLazy: Boolean(vDecl.isLazy) };
          }
        }
      }

      // 5. Associated functions on Structs, Quotients, Models (`LogicalBuffer::with_capacity`, `ByX::norm`)
      if (segs.length === 2) {
        const [typeName, fnName] = segs;
        const assoc = this.methods.get(typeName)?.get(fnName)
          || this.models.get(typeName)?.methods.find(m => m.name === fnName);
        if (assoc) return this.invokeFnDecl(assoc, expr.args, frame, expr.line, path);
      }

      // 6. Top-level function declaration
      if (this.fns.has(path)) {
        return this.invokeFnDecl(this.fns.get(path), expr.args, frame, expr.line, path, expr.callee.typeArgs || '');
      }
    }

    // Dynamic callable expression (e.g. `(s.f)(x)` or returned closure `step(x)`)
    const calleeVal = this.evalExpr(expr.callee, frame);
    if (calleeVal?.tag === 'closure') return this.invokeClosureWithExprs(calleeVal, expr.args, frame, expr.line);
    if (calleeVal?.tag === 'fn_ref' && calleeVal.fnDecl) {
      return this.invokeFnDecl(calleeVal.fnDecl, expr.args, frame, expr.line, calleeVal.name);
    }
    throw new Error(`Line ${expr.line}: unknown callable '${expr.callee.path || expr.callee.kind}'`);
  }

  invokeClosureWithExprs(closure, argExprs, callerFrame, callLine) {
    const boundArgs = closure.params.map((p, idx) => {
      const aExpr = argExprs[idx];
      if (p.passMode === 'inout' || p.passMode === 'in' || p.passMode === 'out') {
        const pl = this.resolvePlace(aExpr, callerFrame);
        return { mode: p.passMode, place: pl, value: pl.get() };
      }
      return { mode: p.passMode, value: this.evalArgValue(aExpr, callerFrame, p.passMode) };
    });
    return this.invokeCallable(closure, boundArgs, callLine);
  }

  invokeCallable(callable, boundArgs, callLine) {
    if (callable.tag === 'fn_ref' && callable.fnDecl) {
      const calleeFrame = this.createFrame(callable.name, callable.fnDecl.line);
      callable.fnDecl.params.forEach((p, idx) => {
        const arg = boundArgs[idx];
        this.defineBinding(calleeFrame, p.name, arg?.value ?? mkUnit(), {
          ty: p.ty, passMode: p.passMode, isMut: p.isMut || p.passMode === 'inout',
          placeRef: arg?.place || null,
        });
      });
      this.frames.push(calleeFrame);
      try {
        return this.execBlock(callable.fnDecl.body, calleeFrame);
      } catch (sig) {
        if (sig instanceof ReturnSignal) return sig.value;
        throw sig;
      } finally {
        this.frames.pop();
      }
    }
    const clFrame = this.createFrame('<closure>', callable.line, { parentFrame: callable.parentFrame });
    callable.params.forEach((p, idx) => {
      const arg = boundArgs[idx];
      this.defineBinding(clFrame, p.name, arg?.value ?? mkUnit(), {
        ty: p.ty, passMode: p.passMode, isMut: p.isMut || p.passMode === 'inout',
        placeRef: arg?.place || null,
      });
    });
    this.frames.push(clFrame);
    try {
      return this.evalExpr(callable.body, clFrame);
    } catch (sig) {
      if (sig instanceof ReturnSignal) return sig.value;
      throw sig;
    } finally {
      this.frames.pop();
    }
  }

  invokeFnDecl(fnDecl, argExprs, callerFrame, callLine, displayName = fnDecl.name, callTypeArgs = '') {
    const calleeFrame = this.createFrame(displayName, fnDecl.line, {
      isFip: fnDecl.isFip,
      isRealtime: fnDecl.isRealtime,
      isGhost: fnDecl.isGhost,
    });
    if (fnDecl.generics && callTypeArgs && fnDecl.generics.includes('Region')) {
      const gParams = fnDecl.generics.split(',').map(s => s.trim());
      const gArgs = callTypeArgs.split(',').map(s => s.split(':')[0].trim());
      gParams.forEach((gp, gi) => {
        const [gpName, gpKind] = gp.split(':').map(s => s.trim());
        if (gpKind === 'Region' && gArgs[gi]) {
          const found = callerFrame && this.findBinding(callerFrame, gArgs[gi]);
          const reg = found?.binding.value || (this.regions.find(r => r.name === gArgs[gi])
            ? { tag: 'region_token', regionId: this.regions.find(r => r.name === gArgs[gi]).id, regionName: gArgs[gi] }
            : null);
          if (reg) this.defineBinding(calleeFrame, gpName, reg, { ownership: 'linear', ty: 'Region' });
        }
      });
    }
    const activeLocksToRelease = [];
    const noteParts = [];

    fnDecl.params.forEach((p, idx) => {
      const aExpr = argExprs[idx];
      const isGhost = p.isGhost || fnDecl.isGhost;
      if (p.passMode === 'proj') {
        const pl = this.resolvePlace(aExpr, callerFrame);
        if (pl.rootBinding) {
          pl.rootBinding.locks = pl.rootBinding.locks || {};
          for (const pr of p.projections) {
            pl.rootBinding.locks[pr.field] = pr.mode;
            activeLocksToRelease.push({ binding: pl.rootBinding, key: pr.field });
          }
          noteParts.push(`${pl.rootBinding.name}.{${p.projections.map(x => `${x.mode} ${x.field}`).join(', ')}}`);
        }
        this.defineBinding(calleeFrame, p.name, pl.get(), {
          ty: p.ty, passMode: 'proj', isMut: true, placeRef: pl, isGhost,
        });
      } else if (p.passMode === 'inout' || p.passMode === 'out' || p.passMode === 'in') {
        const pl = this.resolvePlace(aExpr, callerFrame);
        if (pl.rootBinding) {
          const lockKey = pl.path?.length ? pl.path.join('.') : '(self)';
          pl.rootBinding.locks = pl.rootBinding.locks || {};
          pl.rootBinding.locks[lockKey] = p.passMode;
          activeLocksToRelease.push({ binding: pl.rootBinding, key: lockKey });
          if (p.passMode !== 'in' || pl.path?.length) {
            noteParts.push(`${p.passMode} ${pl.rootBinding.name}${pl.path?.length ? '.' + pl.path.join('.') : ''}`);
          }
        }
        if (p.passMode === 'in') {
          this.defineBinding(calleeFrame, p.name, pl.get(), { ty: p.ty, passMode: 'in', isGhost });
        } else {
          this.defineBinding(calleeFrame, p.name, pl.get(), {
            ty: p.ty, passMode: p.passMode, isMut: true, placeRef: pl, isGhost,
          });
        }
      } else {
        const val = this.evalArgValue(aExpr, callerFrame, p.passMode);
        if (p.pat && p.pat.kind !== 'ident') {
          const matched = new Map();
          this.matchPattern(p.pat, val, matched);
          for (const [k, info] of matched) {
            this.defineBinding(calleeFrame, k, info.value, { ty: p.ty, passMode: p.passMode, isMut: info.isMut, isGhost });
          }
        } else {
          this.defineBinding(calleeFrame, p.name, val, { ty: p.ty, passMode: p.passMode, isMut: p.isMut, isGhost });
        }
      }
    });

    if (callerFrame) callerFrame.line = callLine;
    this.frames.push(calleeFrame);
    const badge = fnDecl.isGhost ? ' [ghost @0]' : fnDecl.isFip ? ' [@fip]' : '';
    const borrowInfo = noteParts.length ? ` (${noteParts.join(', ')})` : '';
    this.record(fnDecl.line, 'call', `Call ${displayName}${badge}${borrowInfo}`);

    try {
      const ret = this.execBlock(fnDecl.body, calleeFrame);
      return ret;
    } catch (sig) {
      if (sig instanceof ReturnSignal) return sig.value;
      throw sig;
    } finally {
      for (let i = calleeFrame.defers.length - 1; i >= 0; i--) {
        this.evalExpr(calleeFrame.defers[i], calleeFrame);
      }
      for (const lk of activeLocksToRelease) {
        if (lk.binding.locks) {
          delete lk.binding.locks[lk.key];
          if (!Object.keys(lk.binding.locks).length) lk.binding.locks = null;
        }
      }
      this.frames.pop();
    }
  }

  evalHandle(expr, frame) {
    const hasState = Boolean(expr.stateVar);
    const initState = hasState ? this.evalExpr(expr.stateInit, frame) : null;
    const handler = {
      id: ++this.nextHandlerId,
      label: expr.label,
      effects: expr.effects || [expr.effectName],
      hasState,
      stateVar: expr.stateVar,
      state: initState,
      ops: expr.ops,
      returnClause: expr.returnClause,
      opsHandled: 0,
      deferredNonTail: [],
    };
    this.handlers.push(handler);
    const stateDesc = hasState ? ` (state ${expr.stateVar} = ${formatOutput(initState, this.heap)})` : '';
    this.record(expr.line, 'effect', `Installed handler for ${handler.label ? handler.label + ': ' : ''}${handler.effects.join(', ')}${stateDesc}`);

    try {
      let bodyVal;
      try {
        bodyVal = this.execBlock(expr.body, frame);
      } catch (err) {
        if (err instanceof EffectSignal) {
          bodyVal = this.dispatchAbortedEffect(handler, err, frame);
          return bodyVal;
        }
        if (err instanceof HandlerAbort && err.handlerId === handler.id) {
          return err.value;
        }
        throw err;
      }

      if (handler.returnClause) {
        const rc = handler.returnClause;
        const rcFrame = this.createFrame('<return-clause>', rc.line, { parentFrame: frame });
        const m1 = new Map();
        const retTarget = (handler.hasState && !rc.statePat && rc.pat.kind === 'tuple')
          ? { tag: 'tuple', items: [bodyVal, handler.state] }
          : bodyVal;
        this.matchPattern(rc.pat, retTarget, m1);
        for (const [k, info] of m1) this.defineBinding(rcFrame, k, info.value);
        if (rc.statePat && handler.hasState) {
          const m2 = new Map();
          this.matchPattern(rc.statePat, handler.state, m2);
          for (const [k, info] of m2) this.defineBinding(rcFrame, k, info.value);
        } else if (handler.hasState && rc.pat.kind !== 'tuple') {
          this.defineBinding(rcFrame, handler.stateVar, handler.state);
        }
        bodyVal = this.evalExpr(rc.expr, rcFrame);
      }

      // Replay any non-tail single-shot continuations (`let r = resume(v); post(r)`)
      while (handler.deferredNonTail.length > 0) {
        const def = handler.deferredNonTail.pop();
        bodyVal = this.replayNonTailOp(handler, def, bodyVal, frame);
      }
      return bodyVal;
    } finally {
      this.handlers.pop();
    }
  }

  matchesHandler(handler, effectName, opName, label) {
    if (label && handler.label !== label) return false;
    if (handler.ops.some(o => o.opName === opName)) {
      if (!effectName || handler.effects.includes(effectName)) return true;
      // Also match effect aliases (e.g. `Metered = [Meter]`)
      for (const he of handler.effects) {
        const decl = this.effects.get(effectName);
        if (decl?.alias?.includes(he)) return true;
      }
    }
    return false;
  }

  dispatchAbortedEffect(handler, sig, outerFrame) {
    if (!this.matchesHandler(handler, sig.effect, sig.op, sig.label)) throw sig;
    const clause = handler.ops.find(o => o.opName === sig.op);
    handler.opsHandled++;
    const opFrame = this.createFrame(`handle ${sig.effect}::${sig.op}`, clause.line, { parentFrame: outerFrame });
    sig.args.forEach((v, idx) => {
      if (clause.params[idx]) this.defineBinding(opFrame, clause.params[idx], v);
    });
    if (handler.hasState && clause.params[sig.args.length]) {
      this.defineBinding(opFrame, clause.params[sig.args.length], handler.state);
    }
    this.frames.push(opFrame);
    this.record(clause.line, 'effect', `Handled ${sig.effect}::${sig.op} (unwound to handler)`);
    try {
      return this.evalExpr(clause.expr, opFrame);
    } finally {
      this.frames.pop();
    }
  }

  performEffect(effectName, opName, args, label, callLine) {
    let targetHandler = null;
    for (let i = this.handlers.length - 1; i >= 0; i--) {
      if (this.matchesHandler(this.handlers[i], effectName, opName, label)) {
        targetHandler = this.handlers[i];
        break;
      }
    }
    if (!targetHandler) throw new EffectSignal(effectName, opName, args, label);

    const clause = targetHandler.ops.find(o => o.opName === opName);
    targetHandler.opsHandled++;
    const preState = targetHandler.hasState ? deepCloneValue(targetHandler.state) : null;

    // Determine parameter layout: `(arg0..argK, [stateParam], [resumeParam])`
    const hasResumeParam = clause.params.length > args.length + (targetHandler.hasState ? 1 : 0);
    if (!hasResumeParam) {
      // Aborting handler clause (like `Fail::raise(err) => fallback`): unwind stack via HandlerAbort!
      const opFrame = this.createFrame(`handle ${effectName}::${opName}`, clause.line);
      args.forEach((v, idx) => { if (clause.params[idx]) this.defineBinding(opFrame, clause.params[idx], v); });
      if (targetHandler.hasState && clause.params[args.length]) {
        this.defineBinding(opFrame, clause.params[args.length], preState);
      }
      this.frames.push(opFrame);
      this.record(clause.line, 'effect', `Effect ${effectName}::${opName} -> aborting to handler`);
      let abortVal;
      try {
        abortVal = this.evalExpr(clause.expr, opFrame);
      } finally {
        this.frames.pop();
      }
      throw new HandlerAbort(targetHandler.id, abortVal);
    }

    const resumeParamName = clause.params[clause.params.length - 1];
    let resumedInfo = null;

    const resumeClosure = {
      tag: 'closure',
      params: [{ name: 'reply', passMode: 'val' }, { name: 'next_state', passMode: 'val' }],
      line: clause.line,
      isResumeSentinel: true,
    };

    const opFrame = this.createFrame(`handle ${effectName}::${opName}`, clause.line);
    args.forEach((v, idx) => this.defineBinding(opFrame, clause.params[idx], v));
    if (targetHandler.hasState) {
      this.defineBinding(opFrame, clause.params[args.length], preState);
    }
    this.defineBinding(opFrame, resumeParamName, resumeClosure);

    // Override `resume(...)` call inside `evalCall` via `invokeClosureWithExprs` hook
    const origInvoke = this.invokeClosureWithExprs.bind(this);
    this.invokeClosureWithExprs = (cl, aExprs, cFrame, cLine) => {
      if (cl === resumeClosure) {
        const replyVal = aExprs[0] ? this.evalArgValue(aExprs[0], cFrame, 'sink') : mkUnit();
        const hasNewState = targetHandler.hasState && aExprs.length >= 2;
        const newState = hasNewState ? this.evalArgValue(aExprs[1], cFrame, 'sink') : targetHandler.state;
        resumedInfo = { replyVal, newState, hasNewState };
        // Check if caller expression immediately returns this sentinel or operates on it:
        return { tag: '__tail_resume', replyVal, newState, hasNewState };
      }
      return origInvoke(cl, aExprs, cFrame, cLine);
    };

    this.frames.push(opFrame);
    this.record(clause.line, 'effect', `Performed ${label ? label + '.' : effectName + '::'}${opName}(${args.map(a => formatOutput(a, this.heap)).join(', ')})`);
    let clauseOut;
    try {
      clauseOut = this.evalExpr(clause.expr, opFrame);
    } catch (err) {
      if (resumedInfo) {
        // An operation tried to compute on `__tail_resume` (non-tail resumption like `let r = resume(2); r * 2`!)
        this.invokeClosureWithExprs = origInvoke;
        this.frames.pop();
        if (resumedInfo.hasNewState) targetHandler.state = resumedInfo.newState;
        targetHandler.deferredNonTail.push({ clause, args, preState });
        return resumedInfo.replyVal;
      }
      throw err;
    } finally {
      this.invokeClosureWithExprs = origInvoke;
      if (this.frames[this.frames.length - 1] === opFrame) this.frames.pop();
    }

    if (!resumedInfo) {
      // Clause chose not to call `resume(...)` (aborted dynamically, e.g. insufficient balance!)
      throw new HandlerAbort(targetHandler.id, clauseOut);
    }
    if (clauseOut?.tag === '__tail_resume') {
      if (clauseOut.hasNewState) targetHandler.state = clauseOut.newState;
      return clauseOut.replyVal;
    }
    // Non-tail resumption where binding stored `__tail_resume` and transformed it
    if (resumedInfo.hasNewState) targetHandler.state = resumedInfo.newState;
    targetHandler.deferredNonTail.push({ clause, args, preState });
    return resumedInfo.replyVal;
  }

  replayNonTailOp(handler, def, bodyResult, outerFrame) {
    const { clause, args, preState } = def;
    const resumeParamName = clause.params[clause.params.length - 1];
    const replayResume = { tag: 'closure', params: [], line: clause.line };
    const opFrame = this.createFrame(`resume ${clause.opName}`, clause.line, { parentFrame: outerFrame });
    args.forEach((v, idx) => this.defineBinding(opFrame, clause.params[idx], v));
    if (handler.hasState) this.defineBinding(opFrame, clause.params[args.length], preState);
    this.defineBinding(opFrame, resumeParamName, replayResume);

    const origInvoke = this.invokeClosureWithExprs.bind(this);
    this.invokeClosureWithExprs = (cl, aExprs, cFrame, cLine) => {
      if (cl === replayResume) return deepCloneValue(bodyResult);
      return origInvoke(cl, aExprs, cFrame, cLine);
    };
    this.frames.push(opFrame);
    try {
      const finalOut = this.evalExpr(clause.expr, opFrame);
      this.record(clause.line, 'effect', `Completed non-tail handler continuation -> ${formatOutput(finalOut, this.heap)}`);
      return finalOut;
    } finally {
      this.invokeClosureWithExprs = origInvoke;
      this.frames.pop();
    }
  }
}

export function traceProgram(source, options = {}) {
  try {
    const ast = parseVesper(source);
    const declarations = extractDeclarations(ast);
    const entries = discoverEntries(ast);
    const chosenName = options.entry || entries[0]?.name || null;
    const entry = entries.find(e => e.name === chosenName) || entries[0] || null;

    if (!entry) {
      return {
        ok: true,
        mode: 'inspect',
        declarations,
        expandedSource: ast.expandedSource || null,
        expansionSites: ast.expansionSites || [],
        entries: [],
        steps: [],
        output: '',
      };
    }

    const tracer = new Tracer(ast, options);
    let resultVal;
    try {
      resultVal = tracer.invokeFnDecl(entry.fn, [], null, entry.fn.line, entry.fn.name);
    } catch (runErr) {
      if (entry.kind !== 'main' && !options.entry) {
        return { ok: true, mode: 'inspect', declarations, entries: [], steps: [], output: '' };
      }
      throw runErr;
    }
    const output = formatOutput(resultVal, tracer.heap);

    const finalFrame = tracer.createFrame(entry.fn.name, entry.fn.line);
    tracer.defineBinding(finalFrame, 'return', resultVal, { ty: entry.fn.retType });
    tracer.frames.push(finalFrame);
    tracer.record(entry.fn.line, 'done', `${entry.fn.name}() finished -> ${output}`);
    tracer.frames.pop();

    return {
      ok: true,
      mode: 'trace',
      entry: entry.name,
      entries: entries.map(e => ({ name: e.name, label: e.label, kind: e.kind })),
      declarations,
      expandedSource: ast.expandedSource || null,
      expansionSites: ast.expansionSites || [],
      steps: tracer.steps,
      output,
    };
  } catch (err) {
    return {
      ok: false,
      mode: 'error',
      error: err instanceof EffectSignal ? `Unhandled effect ${err.effect}::${err.op}` : (err.message || String(err)),
      declarations: null,
      entries: [],
      steps: [],
      output: '',
    };
  }
}

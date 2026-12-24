// Heap, scoped region arena, modal ownership, disjoint projection locks, and
// time-travel snapshot serializer for the Vesper debugger & memory inspector.
import {
  mkInt, mkUnit, someVal, noneVal, deepCloneValue, valueByteSize, formatOutput,
} from './vesper-runtime.js';

export function formatMacroVarName(name) {
  const hm = /^__hyg_(.+)_(\d+)$/.exec(name);
  if (hm) return `${hm[1]} (hyg#${hm[2]})`;
  const am = /^__arg_(.+)_(\d+)$/.exec(name);
  if (am) return `$${am[1]} (arg#${am[2]})`;
  return name;
}

export function indexProgram(tracer, ast) {
  tracer.consts.set('u128::MAX', mkInt((1n << 128n) - 1n, 'u128'));
  tracer.consts.set('u64::MAX', mkInt(0xffff_ffff_ffff_ffffn, 'u64'));
  tracer.consts.set('u32::MAX', mkInt(0xffff_ffffn, 'u32'));
  tracer.consts.set('u16::MAX', mkInt(0xffffn, 'u16'));
  tracer.consts.set('u8::MAX', mkInt(0xffn, 'u8'));
  tracer.consts.set('i128::MAX', mkInt((1n << 127n) - 1n, 'i128'));
  tracer.consts.set('i128::MIN', mkInt(-(1n << 127n), 'i128'));
  tracer.consts.set('i64::MAX', mkInt(0x7fff_ffff_ffff_ffffn, 'i64'));
  tracer.consts.set('i64::MIN', mkInt(-0x8000_0000_0000_0000n, 'i64'));
  tracer.consts.set('i32::MAX', mkInt(0x7fff_ffffn, 'i32'));
  tracer.consts.set('i32::MIN', mkInt(-0x8000_0000n, 'i32'));
  tracer.consts.set('i16::MAX', mkInt(0x7fffn, 'i16'));
  tracer.consts.set('i16::MIN', mkInt(-0x8000n, 'i16'));
  tracer.consts.set('i8::MAX', mkInt(0x7fn, 'i8'));
  tracer.consts.set('i8::MIN', mkInt(-0x80n, 'i8'));

  for (const it of ast.items) {
    if (it.kind === 'struct') {
      tracer.structs.set(it.name, it);
    } else if (it.kind === 'enum') {
      let nextDisc = 0n;
      const discMap = new Map();
      for (const v of it.variants) {
        if (v.discExpr) {
          const dv = tracer.evalConstExpr(v.discExpr);
          nextDisc = BigInt(dv.val ?? 0n);
        }
        v.discVal = nextDisc;
        discMap.set(v.name, nextDisc);
        nextDisc += 1n;
      }
      it.discMap = discMap;
      tracer.enums.set(it.name, it);
    } else if (it.kind === 'quotient') {
      tracer.quotients.set(it.name, it);
      const map = tracer.methods.get(it.name) || new Map();
      for (const m of it.methods) map.set(m.name, m);
      tracer.methods.set(it.name, map);
    } else if (it.kind === 'impl') {
      const target = tracer.baseTypeName(it.targetType);
      const map = tracer.methods.get(target) || new Map();
      for (const m of it.methods) map.set(m.name, m);
      tracer.methods.set(target, map);
    } else if (it.kind === 'trait') {
      tracer.traits.set(it.name, it);
    } else if (it.kind === 'model') {
      const target = tracer.baseTypeName(it.targetType);
      tracer.models.set(it.name, { ...it, target });
    } else if (it.kind === 'use' && it.isModel) {
      const modelName = it.path.split('::').pop().trim();
      tracer.defaultModels.push(modelName);
    } else if (it.kind === 'effect') {
      tracer.effects.set(it.name, it);
      for (const op of it.ops) {
        tracer.effectOps.set(`${it.name}::${op.name}`, { effect: it.name, op: op.name });
        if (!tracer.effectOps.has(op.name)) {
          tracer.effectOps.set(op.name, { effect: it.name, op: op.name });
        }
      }
    } else if (it.kind === 'fn') {
      tracer.fns.set(it.name, it);
    }
  }

  for (const it of ast.items) {
    if (it.kind === 'const') {
      tracer.consts.set(it.name, tracer.evalConstExpr(it.expr, it.ty));
    }
  }
}

export function inferOwnershipMode(tracer, ty, val) {
  if (val?.tag === 'ghost') return 'ghost';
  const base = tracer.baseTypeName(ty);
  if (base && tracer.structs.has(base)) return tracer.structs.get(base).mode;
  if (base && tracer.enums.has(base)) return tracer.enums.get(base).mode;
  if (base && tracer.quotients.has(base)) return tracer.quotients.get(base).mode;
  if (val?.tag === 'struct') {
    if (tracer.quotients.has(val.name)) return tracer.quotients.get(val.name).mode;
    return tracer.structs.get(val.name)?.mode || val.mode || 'affine';
  }
  if (val?.tag === 'enum') {
    if (val.enumName === 'Option' || val.enumName === 'Result') {
      const inner = val.fields?.['0'];
      return inner ? inferOwnershipMode(tracer, '', inner) : 'copy';
    }
    return tracer.enums.get(val.enumName)?.mode || 'affine';
  }
  if (val?.tag === 'box' || val?.tag === 'seq') return 'affine';
  if (val?.tag === 'hole') return 'linear';
  if (val?.tag === 'region_handle') return val.kind === 'checkpoint' ? 'linear' : 'copy';
  if (['i8', 'i16', 'i32', 'i64', 'i128', 'isize', 'u8', 'u16', 'u32', 'u64', 'u128', 'usize', 'f32', 'f64', 'bool', 'char', 'Str'].includes(base)) {
    return 'copy';
  }
  if (val && ['int', 'float', 'bool', 'char', 'unit', 'slice', 'str', 'bstr', 'closure'].includes(val.tag)) return 'copy';
  if (val?.tag === 'tuple' || val?.tag === 'array') {
    const modes = (val.items || []).map(it => inferOwnershipMode(tracer, '', it));
    if (modes.includes('linear')) return 'linear';
    if (modes.includes('affine')) return 'affine';
    return 'copy';
  }
  return 'copy';
}

export function allocBox(tracer, innerVal) {
  for (let i = tracer.frames.length - 1; i >= 0; i--) {
    const fr = tracer.frames[i];
    if (fr.isFip && fr.fipFreeList.length > 0) {
      const reusedId = fr.fipFreeList.pop();
      const cell = tracer.heap.get(reusedId);
      cell.value = innerVal;
      cell.alive = true;
      cell.reusedCount = (cell.reusedCount || 0) + 1;
      cell.note = `@fip reused (#${cell.reusedCount})`;
      tracer.lastHeapNote = `@fip reused Box#${reusedId} in place (0 heap allocs)`;
      return { tag: 'box', heapId: reusedId };
    }
  }
  const id = ++tracer.nextHeapId;
  tracer.heap.set(id, {
    id, kind: 'Box', addr: `0x${(0x1000 + id * 0x10).toString(16)}`,
    value: innerVal, alive: true, reusedCount: 0, note: '',
  });
  return { tag: 'box', heapId: id };
}

export function consumeBox(tracer, heapId) {
  const cell = tracer.heap.get(heapId);
  if (!cell) return mkUnit();
  const val = cell.value;
  cell.alive = false;
  for (let i = tracer.frames.length - 1; i >= 0; i--) {
    if (tracer.frames[i].isFip) {
      tracer.frames[i].fipFreeList.push(heapId);
      cell.note = 'freed -> @fip reuse pool';
      break;
    }
  }
  return val;
}

export function execRegionMethod(tracer, regVal, method, args) {
  const reg = tracer.regions.find(r => r.id === regVal.regionId);
  if (!reg) throw new Error(`Region ${regVal.regionName} is no longer active`);

  if (method === 'box' || method === 'ref') {
    const v = deepCloneValue(args[0]);
    const sz = valueByteSize(v);
    const offset = reg.used;
    reg.used += sz;
    reg.peak = Math.max(reg.peak, reg.used);
    const slotId = reg.slots.length + 1;
    reg.slots.push({ slotId, offset, size: sz, kind: method, value: v, status: 'live' });
    return { tag: 'region_handle', regionId: reg.id, regionName: reg.name, slotId, kind: method, offset };
  }
  if (method === 'slice') {
    const items = args.map(deepCloneValue);
    const sz = Math.max(8, items.reduce((s, x) => s + valueByteSize(x), 0));
    const offset = reg.used;
    reg.used += sz;
    reg.peak = Math.max(reg.peak, reg.used);
    const slotId = reg.slots.length + 1;
    reg.slots.push({ slotId, offset, size: sz, kind: 'slice', items, status: 'live' });
    return { tag: 'region_handle', regionId: reg.id, regionName: reg.name, slotId, kind: 'slice', offset, start: 0, len: items.length };
  }
  if (method === 'subslice') {
    const h = args[0];
    const s = Number(args[1].val);
    const e = Number(args[2].val);
    return { ...h, start: (h.start || 0) + s, len: Math.max(0, e - s) };
  }
  if (method === 'at') {
    const h = args[0];
    const idx = Number(args[1].val);
    return { ...h, kind: 'elem_ref', elemIndex: (h.start || 0) + idx };
  }
  if (method === 'len') {
    return mkInt(BigInt(args[0].len ?? 0), 'u64');
  }
  if (method === 'get') {
    const h = args[0];
    const slot = reg.slots[h.slotId - 1];
    if (h.kind === 'elem_ref') return deepCloneValue(slot.items[h.elemIndex]);
    return deepCloneValue(slot.value);
  }
  if (method === 'set') {
    const h = args[0];
    const slot = reg.slots[h.slotId - 1];
    if (h.kind === 'elem_ref') slot.items[h.elemIndex] = deepCloneValue(args[1]);
    else slot.value = deepCloneValue(args[1]);
    return mkUnit();
  }
  if (method === 'take') {
    const h = args[0];
    const slot = reg.slots[h.slotId - 1];
    slot.status = 'taken';
    return slot.value;
  }
  if (method === 'used') return mkInt(BigInt(reg.used), 'u64');
  if (method === 'checkpoint') {
    const cpId = reg.checkpoints.length + 1;
    reg.checkpoints.push({ cpId, offset: reg.used, status: 'active' });
    return { tag: 'region_handle', regionId: reg.id, regionName: reg.name, kind: 'checkpoint', cpId, offset: reg.used };
  }
  if (method === 'rewind') {
    const cp = args[0];
    reg.used = cp.offset;
    for (const s of reg.slots) {
      if (s.offset >= cp.offset && s.status === 'live') s.status = 'rewound';
    }
    const mark = reg.checkpoints.find(c => c.cpId === cp.cpId);
    if (mark) mark.status = 'rewound';
    return mkUnit();
  }
  if (method === 'commit') {
    const cp = args[0];
    const mark = reg.checkpoints.find(c => c.cpId === cp.cpId);
    if (mark) mark.status = 'committed';
    return mkUnit();
  }
  throw new Error(`Unknown region method ${method}`);
}

export function serializeValueTree(v, heap, locks = null, prefix = '') {
  if (!v || typeof v !== 'object') return { display: String(v ?? '()'), kind: 'scalar' };
  if (v.tag === 'box') {
    const cell = heap.get(v.heapId);
    return { display: `-> Box#${v.heapId}`, ptr: `Box#${v.heapId}`, inner: cell ? formatOutput(cell.value, heap) : '' };
  }
  if (v.tag === 'seq') {
    const cell = heap.get(v.heapId);
    return { display: `-> Seq#${v.heapId} (len ${cell?.items.length ?? 0})`, ptr: `Seq#${v.heapId}` };
  }
  if (v.tag === 'append_buffer') {
    const cell = heap.get(v.heapId);
    return { display: `-> AppendBuffer#${v.heapId} (${cell?.items.length ?? 0}/${cell?.capacity ?? 0})`, ptr: `AppendBuffer#${v.heapId}` };
  }
  if (v.tag === 'atomic' || v.tag === 'shared' || v.tag === 'hole') {
    return { display: `-> ${v.tag[0].toUpperCase() + v.tag.slice(1)}#${v.heapId}`, ptr: `${v.tag}#${v.heapId}` };
  }
  if (v.tag === 'slice') {
    const arr = v.getItems ? v.getItems() : (v.items || []);
    const sub = arr.slice(v.start, v.end).map(x => formatOutput(x, heap)).join(', ');
    const src = v.heapId ? `Seq#${v.heapId}[${v.start}..${v.end}]` : `[${v.start}..${v.end}]`;
    return { display: `${src} = &[${sub}]`, ptr: v.heapId ? `Seq#${v.heapId}` : null };
  }
  if (v.tag === 'struct') {
    const children = Object.entries(v.fields || {}).map(([fk, fv]) => {
      const path = prefix ? `${prefix}.${fk}` : fk;
      const lock = locks?.[path] || null;
      return {
        name: fk,
        lock,
        hidden: Boolean(v.isQuotient && fk === 'repr'),
        ...serializeValueTree(fv, heap, locks, path),
      };
    });
    return {
      display: v.isQuotient ? `${v.name} (quotient)` : `${v.name} { ... }`,
      kind: 'struct',
      isQuotient: Boolean(v.isQuotient),
      children,
    };
  }
  return { display: formatOutput(v, heap), kind: v.tag };
}

export function captureSnapshot(tracer, line, kind, summary) {
  const activeSlicesByHeap = new Map();
  for (const fr of tracer.frames) {
    for (const [bName, b] of fr.bindings) {
      if (b.status === 'live' && b.value?.tag === 'slice' && b.value.heapId) {
        const list = activeSlicesByHeap.get(b.value.heapId) || [];
        list.push({ label: `${fr.name}:${bName}`, mode: b.passMode || 'in', start: b.value.start, end: b.value.end });
        activeSlicesByHeap.set(b.value.heapId, list);
      }
    }
  }

  const frames = tracer.frames.map(fr => ({
    name: fr.name,
    line: fr.line,
    isFip: fr.isFip,
    isRealtime: fr.isRealtime,
    isGhost: fr.isGhost,
    bindings: [...fr.bindings.entries()]
      .filter(([name]) => !name.startsWith('__hyg_') && !name.startsWith('__arg_'))
      .map(([name, b]) => ({
        name,
        ownership: b.ownership,
        passMode: b.passMode,
        status: b.status,
        ty: b.ty || '',
        locks: b.locks ? { ...b.locks } : null,
        tree: serializeValueTree(b.placeRef ? b.placeRef.get() : b.value, tracer.heap, b.locks || null),
      })),
    hygienicBindings: [...fr.bindings.entries()]
      .filter(([name]) => name.startsWith("__hyg_") || name.startsWith("__arg_"))
      .map(([name, b]) => ({
        name: formatMacroVarName(name),
        rawName: name,
        hygieneKind: name.startsWith("__hyg_") ? "hygienic local" : "hoisted $expr",
        ownership: b.ownership,
        passMode: b.passMode,
        status: b.status,
        ty: b.ty || "",
        locks: null,
        tree: serializeValueTree(b.placeRef ? b.placeRef.get() : b.value, tracer.heap, null),
      })),
  }));

  const heap = [...tracer.heap.values()].map(cell => {
    if (cell.kind === 'ChunkSeq') {
      const sample = cell.items[0];
      const elemTy = sample?.ty || (sample?.tag === 'bool' ? 'bool' : '');
      const stride = ['u8', 'i8', 'bool'].includes(elemTy) ? 1
        : ['u16', 'i16'].includes(elemTy) ? 2
          : ['u32', 'i32', 'f32'].includes(elemTy) ? 4 : null;
      const strideNote = stride ? `${stride} B/elem packed stride` : '';
      return {
        id: cell.id, label: `Seq#${cell.id}`, kind: 'ChunkSeq', addr: cell.addr, alive: cell.alive,
        len: cell.items.length, cap: cell.cap,
        items: cell.items.slice(0, 16).map(x => formatOutput(x, tracer.heap)),
        truncated: cell.items.length > 16,
        slices: activeSlicesByHeap.get(cell.id) || [],
        note: cell.note || strideNote,
      };
    }
    if (cell.kind === 'Box') {
      const isLazy = Boolean(cell.value?.tag === 'enum' && cell.value.isLazy && !cell.value.forced);
      const wasForced = Boolean(cell.value?.tag === 'enum' && cell.value.forced);
      return {
        id: cell.id, label: `Box#${cell.id}`, kind: 'Box', addr: cell.addr, alive: cell.alive,
        reusedCount: cell.reusedCount || 0,
        lazyState: isLazy ? 'thunk (unforced)' : wasForced ? 'WHNF (forced in-place)' : null,
        value: formatOutput(cell.value, tracer.heap),
        note: cell.note || '',
      };
    }
    if (cell.kind === 'AppendBuffer') {
      return {
        id: cell.id, label: `AppendBuffer#${cell.id}`, kind: 'AppendBuffer', addr: cell.addr, alive: cell.alive,
        len: cell.items.length, cap: cell.capacity,
        items: cell.items.slice(0, 16).map(x => formatOutput(x, tracer.heap)),
        value: `[${cell.items.map(x => formatOutput(x, tracer.heap)).join(', ')}]`,
        note: cell.note || '',
      };
    }
    return {
      id: cell.id, label: `${cell.kind}#${cell.id}`, kind: cell.kind, addr: cell.addr, alive: cell.alive,
      value: formatOutput(cell.value, tracer.heap),
      note: cell.note || '',
    };
  });

  const regions = tracer.regions.map(r => ({
    id: r.id, name: r.name, capacity: r.capacity, used: r.used, peak: r.peak,
    checkpoints: r.checkpoints.map(c => ({ ...c })),
    slots: r.slots.map(s => ({
      slotId: s.slotId, offset: s.offset, size: s.size, kind: s.kind, status: s.status,
      value: s.kind === 'slice' ? `[${s.items.map(x => formatOutput(x, tracer.heap)).join(', ')}]` : formatOutput(s.value, tracer.heap),
    })),
  }));

  const handlers = tracer.handlers.map(h => ({
    id: h.id, effect: h.effects.join(', '), label: h.label,
    hasState: h.hasState, stateVar: h.stateVar,
    stateValue: h.hasState ? formatOutput(h.state, tracer.heap) : null,
    opsHandled: h.opsHandled,
  }));

  const meta = tracer.currentMeta;
  return {
    stepIndex: tracer.steps.length,
    line,
    expLine: meta?.expLine || line,
    expansionId: meta?.expansionId || null,
    sugarName: meta?.sugarName || null,
    sugarCallLine: meta?.sugarCallLine || null,
    isMacroStep: Boolean(meta?.expansionId || tracer.currentIsMacroStep),
    kind,
    fnName: tracer.frames[tracer.frames.length - 1]?.name || 'top',
    depth: tracer.frames.length,
    summary: tracer.lastHeapNote ? `${summary} · ${tracer.lastHeapNote}` : summary,
    frames,
    heap,
    regions,
    handlers,
  };
}

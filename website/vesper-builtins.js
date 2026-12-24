// Built-in types, associated constructors, methods, and intrinsics for the
// Vesper debugger & memory inspector.
import {
  intBounds, wrapInt, clampInt, mkInt, mkFloat, mkBool, mkUnit, mkChar, mkStr,
  f64ToBits, f64FromBits, rotateLeft, rotateRight, countOnes,
  someVal, noneVal, okVal, errVal, deepCloneValue, valuesEqual,
} from './vesper-runtime.js';
import { allocBox, execRegionMethod } from './vesper-heap.js';

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function makeByteSlice(bytesArray) {
  const items = Array.from(bytesArray, b => mkInt(BigInt(b), 'u8'));
  return {
    tag: 'slice',
    heapId: null,
    start: 0,
    end: items.length,
    items,
    getItems: () => items,
    setItem: (idx, v) => { items[idx] = v; },
  };
}

function getBackingSlice(recv, tracer) {
  if (recv.tag === 'seq') {
    const cell = tracer.heap.get(recv.heapId);
    return { items: cell.items, start: 0, end: cell.items.length, heapId: cell.id, setItem: (i, v) => { cell.items[i] = v; } };
  }
  if (recv.tag === 'slice') {
    const items = recv.getItems ? recv.getItems() : recv.items;
    return { items, start: recv.start, end: recv.end, heapId: recv.heapId, setItem: (i, v) => recv.setItem?.(recv.start + i, v) };
  }
  if (recv.tag === 'array') {
    return { items: recv.items, start: 0, end: recv.items.length, heapId: null, setItem: (i, v) => { recv.items[i] = v; } };
  }
  if (recv.tag === 'bstr') {
    const bytes = Uint8Array.from(recv.val, ch => ch.charCodeAt(0) & 0xff);
    return getBackingSlice(makeByteSlice(bytes), tracer);
  }
  if (recv.tag === 'str') {
    return getBackingSlice(makeByteSlice(encoder.encode(recv.val)), tracer);
  }
  return null;
}

export function tryCallBuiltinPath(tracer, path, argExprs, frame) {
  if (path === 'Box::new') {
    const val = tracer.evalArgValue(argExprs[0], frame, 'sink');
    return allocBox(tracer, val);
  }
  if (path === 'ChunkSeq::new') {
    const id = ++tracer.nextHeapId;
    tracer.heap.set(id, {
      id, kind: 'ChunkSeq', addr: `0x${(0x2000 + id * 0x20).toString(16)}`,
      items: [], cap: 4, alive: true, note: '',
    });
    return { tag: 'seq', heapId: id };
  }
  if (path === 'ChunkSeq::finish') {
    const seq = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const cell = tracer.heap.get(seq.heapId);
    return {
      tag: 'slice', heapId: seq.heapId, start: 0, end: cell.items.length,
      getItems: () => cell.items, setItem: (i, v) => { cell.items[i] = v; },
    };
  }
  if (path === 'String::new') return mkStr('');
  if (path === 'Atomic::new' || path === 'AtomicBox::new' || path === 'Shared::new') {
    const kind = path.startsWith('Shared') ? 'Shared' : 'Atomic';
    const val = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const id = ++tracer.nextHeapId;
    tracer.heap.set(id, {
      id, kind, addr: `0x${(0x3000 + id * 0x10).toString(16)}`,
      value: deepCloneValue(val), alive: true, note: '',
    });
    return { tag: kind.toLowerCase(), heapId: id };
  }
  if (path === 'Shared::ptr_eq') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'in');
    const b = tracer.evalArgValue(argExprs[1], frame, 'in');
    return mkBool(a.heapId === b.heapId);
  }
  if (path === 'Shared::into_raw') {
    const s = tracer.evalArgValue(argExprs[0], frame, 'sink');
    return mkInt(BigInt(s.heapId), 'u64');
  }
  if (path === 'Shared::from_raw') {
    const raw = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
    return { tag: 'shared', heapId: raw };
  }
  if (path === 'AppendBuffer::with_capacity') {
    const cap = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
    const id = ++tracer.nextHeapId;
    tracer.heap.set(id, {
      id, kind: 'AppendBuffer', addr: `0x${(0x3800 + id * 0x20).toString(16)}`,
      items: [], capacity: cap, alive: true, note: `cap=${cap}`,
    });
    return { tag: 'append_buffer', heapId: id };
  }
  if (path === 'Option::Some' || path === 'Some') {
    return someVal(tracer.evalArgValue(argExprs[0], frame, 'sink'));
  }
  if (path === 'Option::None' || path === 'None') return noneVal();
  if (path === 'Result::Ok' || path === 'Ok') {
    return okVal(tracer.evalArgValue(argExprs[0], frame, 'sink'));
  }
  if (path === 'Result::Err' || path === 'Err') {
    return errVal(tracer.evalArgValue(argExprs[0], frame, 'sink'));
  }
  if (path === 'f64::from_bits') {
    const bits = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkFloat(f64FromBits(bits.val), 'f64');
  }
  if (path === 'Vec::splat') {
    const v = tracer.evalArgValue(argExprs[0], frame, 'val');
    return { tag: 'array', items: [v, v, v, v].map(deepCloneValue) };
  }

  // `EnumName::from_raw(raw)` for `repr` enums
  if (path.endsWith('::from_raw')) {
    const enumName = path.slice(0, -'::from_raw'.length);
    const enumDecl = tracer.enums.get(enumName);
    if (enumDecl) {
      const raw = BigInt(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const found = enumDecl.variants.find(v => v.discVal === raw);
      if (!found) return noneVal();
      return someVal({ tag: 'enum', enumName, variant: found.name, shape: 'unit', fields: {}, rawDisc: raw });
    }
  }

  // Place exchange & intrinsics
  if (path === 'swap') {
    const pA = tracer.resolvePlace(argExprs[0], frame);
    const pB = tracer.resolvePlace(argExprs[1], frame);
    const a = pA.get();
    const b = pB.get();
    pA.set(b);
    pB.set(a);
    tracer.lastHeapNote = 'Exchanged place values in place without reallocation';
    return mkUnit();
  }
  if (path === 'replace') {
    const slot = tracer.resolvePlace(argExprs[0], frame);
    const fresh = tracer.evalArgValue(argExprs[1], frame, 'sink');
    const old = slot.get();
    slot.set(fresh);
    tracer.lastHeapNote = 'Replaced destination slot handle in place';
    return old;
  }
  if (path === 'parallel_for') {
    const ctx = tracer.evalArgValue(argExprs[0], frame, 'in');
    const lanes = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
    const fnVal = tracer.evalArgValue(argExprs[2], frame, 'val');
    for (let lane = 0; lane < lanes; lane++) {
      tracer.invokeCallable(fnVal, [
        { mode: 'in', value: ctx },
        { mode: 'val', value: mkInt(BigInt(lane), 'u64') },
      ], frame.line);
    }
    return mkUnit();
  }
  if (path === 'guarded_fix') {
    let acc = tracer.evalArgValue(argExprs[0], frame, 'val');
    const ticks = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
    const stepFn = tracer.evalArgValue(argExprs[2], frame, 'val');
    for (let t = 0; t < ticks; t++) {
      acc = tracer.invokeCallable(stepFn, [{ mode: 'val', value: acc }], frame.line);
    }
    return acc;
  }
  if (path === 'force_tick') return tracer.evalArgValue(argExprs[0], frame, 'val');

  if (path === 'wrapping_add' || path === 'wrapping_sub' || path === 'wrapping_mul') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    const b = tracer.evalArgValue(argExprs[1], frame, 'val');
    const ty = a.ty || b.ty || 'i64';
    const res = path === 'wrapping_add' ? a.val + b.val : path === 'wrapping_sub' ? a.val - b.val : a.val * b.val;
    return mkInt(wrapInt(res, ty), ty);
  }
  if (path === 'wrapping_u8') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkInt(wrapInt(a.val, 'u8'), 'u8');
  }
  if (path.startsWith('saturating_') && intBounds(path.slice('saturating_'.length))) {
    const ty = path.slice('saturating_'.length);
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    if (a.tag === 'float') {
      if (Number.isNaN(a.val)) return mkInt(0n, ty);
      const { min, max } = intBounds(ty);
      if (a.val >= Number(max)) return mkInt(max, ty);
      if (a.val <= Number(min)) return mkInt(min, ty);
      return mkInt(clampInt(BigInt(Math.trunc(a.val)), ty), ty);
    }
    return mkInt(clampInt(BigInt(a.val), ty), ty);
  }
  if (path === 'checked_add_u64') {
    const a = BigInt(tracer.evalArgValue(argExprs[0], frame, 'val').val);
    const b = BigInt(tracer.evalArgValue(argExprs[1], frame, 'val').val);
    const { min, max } = intBounds('u64');
    const s = a + b;
    return s >= min && s <= max ? someVal(mkInt(s, 'u64')) : noneVal();
  }
  if (path === 'mul_wide') {
    const a = BigInt.asUintN(64, BigInt(tracer.evalArgValue(argExprs[0], frame, 'val').val));
    const b = BigInt.asUintN(64, BigInt(tracer.evalArgValue(argExprs[1], frame, 'val').val));
    const prod = a * b;
    return { tag: 'tuple', items: [mkInt(BigInt.asUintN(64, prod), 'u64'), mkInt(BigInt.asUintN(64, prod >> 64n), 'u64')] };
  }
  if (path === 'Isa::supported') {
    return mkBool(true);
  }
  if (path === 'VVec::splat') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    return { tag: 'array', vvec: true, elemTy: a.ty || 'u8', items: Array.from({ length: 16 }, () => deepCloneValue(a)) };
  }
  if (path.endsWith('::active_mask')) {
    const lo = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
    const hi = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
    return { tag: 'array', vmask: true, items: Array.from({ length: 16 }, (_, i) => mkBool(i >= lo && i < hi)) };
  }
  if (path.endsWith('::lanes')) {
    const m = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkInt(BigInt((m.items || []).length), 'u64');
  }
  if (path === 'widen_u64') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkInt(BigInt.asUintN(64, BigInt(a.val)), 'u64');
  }
  if (path === 'widen_u128') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkInt(BigInt.asUintN(128, BigInt(a.val)), 'u128');
  }
  if (path === 'widen_u32' || path === 'widen_u16') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    const ty = path.slice(6);
    return mkInt(BigInt.asUintN(ty === 'u32' ? 32 : 16, BigInt(a.val)), ty);
  }
  if (path === 'widen_i128' || path === 'widen_i64' || path === 'widen_i32' || path === 'widen_i16') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    const ty = path.slice(6);
    return mkInt(BigInt(a.val), ty);
  }
  if (path === 'widen_f32' || path === 'widen_f64' || path === 'nearest_f32' || path === 'nearest_f64') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkFloat(Number(a.val), path.endsWith('f32') ? 'f32' : 'f64');
  }
  if (path === 'rotate_left' || path === 'rotate_right') {
    const v = tracer.evalArgValue(argExprs[0], frame, 'val');
    const sh = tracer.evalArgValue(argExprs[1], frame, 'val');
    return path === 'rotate_left' ? rotateLeft(v.val, sh.val, v.ty || 'u64') : rotateRight(v.val, sh.val, v.ty || 'u64');
  }
  if (path === 'count_ones_u64') {
    const v = tracer.evalArgValue(argExprs[0], frame, 'val');
    return countOnes(v.val, 'u64');
  }
  if (path === 'to_bits_f64') {
    const v = tracer.evalArgValue(argExprs[0], frame, 'val');
    return mkInt(f64ToBits(v.val), 'u64');
  }
  if (path === 'to_bits_f32') {
    const v = tracer.evalArgValue(argExprs[0], frame, 'val');
    const buf = new ArrayBuffer(4);
    new DataView(buf).setFloat32(0, Number(v.val), true);
    return mkInt(BigInt(new DataView(buf).getUint32(0, true)), 'u32');
  }
  if (path === 'f32::from_bits') {
    const bits = tracer.evalArgValue(argExprs[0], frame, 'val');
    const buf = new ArrayBuffer(4);
    new DataView(buf).setUint32(0, Number(BigInt(bits.val) & 0xffff_ffffn), true);
    return mkFloat(new DataView(buf).getFloat32(0, true), 'f32');
  }
  if (path === 'fma') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    const b = tracer.evalArgValue(argExprs[1], frame, 'val');
    const c = tracer.evalArgValue(argExprs[2], frame, 'val');
    return mkFloat(Number(a.val) * Number(b.val) + Number(c.val), a.ty || 'f64');
  }
  if (path === 'min' || path === 'max') {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    const b = tracer.evalArgValue(argExprs[1], frame, 'val');
    const ty = a.ty || b.ty || 'f64';
    if (Number.isNaN(a.val) || Number.isNaN(b.val)) return mkFloat(NaN, ty);
    if (a.val === 0 && b.val === 0) {
      const neg = Object.is(a.val, -0) || Object.is(b.val, -0);
      const bothNeg = Object.is(a.val, -0) && Object.is(b.val, -0);
      return mkFloat(path === 'min' ? (neg ? -0 : 0) : (bothNeg ? -0 : 0), ty);
    }
    return mkFloat(path === 'min' ? Math.min(a.val, b.val) : Math.max(a.val, b.val), ty);
  }
  if (['sqrt', 'abs', 'floor', 'ceil', 'trunc', 'round'].includes(path)) {
    const a = tracer.evalArgValue(argExprs[0], frame, 'val');
    const x = Number(a.val);
    const ty = a.ty || 'f64';
    if (path === 'sqrt') return mkFloat(Object.is(x, -0) ? -0 : Math.sqrt(x), ty);
    if (path === 'abs') return mkFloat(Math.abs(x), ty);
    if (path === 'floor') return mkFloat(Math.floor(x), ty);
    if (path === 'ceil') return mkFloat(Math.ceil(x), ty);
    if (path === 'trunc') return mkFloat(Math.trunc(x), ty);
    return mkFloat(x < 0 ? -Math.round(-x) : Math.round(x), ty);
  }
  if (path === 'unbox') {
    const b = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const cell = tracer.heap.get(b.heapId);
    const inner = cell ? deepCloneValue(cell.value) : mkUnit();
    if (cell) {
      cell.alive = false;
      cell.note = 'unboxed -> ReuseSlot';
    }
    return { tag: 'tuple', items: [inner, { tag: 'reuse_slot', heapId: b.heapId }] };
  }
  if (path === 'reuse_hole') {
    const slot = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const fnVal = tracer.evalArgValue(argExprs[1], frame, 'sink');
    const cell = tracer.heap.get(slot.heapId);
    if (cell) {
      cell.alive = true;
      cell.reusedCount = (cell.reusedCount || 0) + 1;
      cell.note = 'rebuilt via reuse_hole (@fip)';
    }
    const hole = {
      tag: 'hole',
      heapId: slot.heapId,
      setter: v => { if (cell) cell.value = v; },
    };
    tracer.invokeCallable(fnVal, [{ mode: 'sink', value: hole }], frame.line);
    return { tag: 'box', heapId: slot.heapId };
  }
  if (path === 'try_open_hole' || path === 'open_hole') {
    const id = ++tracer.nextHeapId;
    let built = mkUnit();
    tracer.heap.set(id, { id, kind: 'Hole', addr: `0x${(0x4000 + id * 0x10).toString(16)}`, value: mkStr('unfilled'), alive: true, note: 'destination hole' });
    const h = {
      tag: 'hole',
      heapId: id,
      setter: v => {
        built = v;
        const c = tracer.heap.get(id);
        if (c) { c.value = v; c.note = 'filled'; }
      },
    };
    if (argExprs.length > 0) {
      const fnVal = tracer.evalArgValue(argExprs[0], frame, 'sink');
      const res = tracer.invokeCallable(fnVal, [{ mode: 'sink', value: h }], frame.line);
      if (path === 'try_open_hole') {
        return res?.tag === 'enum' && res.variant === 'Err' ? errVal(res.fields['0']) : okVal(built);
      }
      return built;
    }
    return path === 'try_open_hole' ? okVal(h) : h;
  }
  if (path === 'fill_ctor') {
    const h = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const ctorExpr = argExprs[1]?.expr || argExprs[1];
    const ctorPath = ctorExpr?.name || ctorExpr?.path || '';
    if (ctorPath === 'Box') {
      const boxId = ++tracer.nextHeapId;
      tracer.heap.set(boxId, { id: boxId, kind: 'Box', addr: `0x${(0x1000 + boxId * 0x10).toString(16)}`, value: mkUnit(), alive: true, reusedCount: 0, note: '' });
      const boxVal = { tag: 'box', heapId: boxId };
      if (h.setter) h.setter(boxVal);
      const childHole = { tag: 'hole', heapId: boxId, setter: v => { tracer.heap.get(boxId).value = v; } };
      return { tag: 'tuple', items: [childHole] };
    }
    const stDecl = tracer.structs.get(ctorPath);
    if (stDecl) {
      const fields = {};
      for (const f of stDecl.fields) fields[f.name] = mkUnit();
      const stVal = { tag: 'struct', typeName: stDecl.name, mode: stDecl.mode || 'affine', fields };
      if (h.setter) h.setter(stVal);
      const childHoles = stDecl.fields.filter(f => !f.isGhost).map(f => ({
        tag: 'hole',
        setter: v => { stVal.fields[f.name] = v; },
      }));
      return { tag: 'tuple', items: childHoles };
    }
    if (ctorPath.includes('::')) {
      const [enName, varName] = ctorPath.split('::');
      const enDecl = tracer.enums.get(enName);
      const varDecl = enDecl?.variants?.find(v => v.name === varName);
      const fields = {};
      const arity = varDecl?.fields?.length || 0;
      const enVal = { tag: 'enum', enumName: enName, variant: varName, mode: enDecl?.mode || 'affine', fields };
      if (h.setter) h.setter(enVal);
      const childHoles = Array.from({ length: arity }, (_, idx) => ({
        tag: 'hole',
        setter: v => { enVal.fields[String(idx)] = v; },
      }));
      return arity === 0 ? mkUnit() : { tag: 'tuple', items: childHoles };
    }
    return mkUnit();
  }
  if (path === 'fill_leaf') {
    const h = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const v = tracer.evalArgValue(argExprs[1], frame, 'sink');
    if (h.setter) h.setter(v);
    else if (h.heapId) {
      const cell = tracer.heap.get(h.heapId);
      if (cell) { cell.value = v; cell.note = 'filled'; }
    }
    return mkUnit();
  }
  if (path === 'abandon') {
    const h = tracer.evalArgValue(argExprs[0], frame, 'sink');
    const err = argExprs[1] ? tracer.evalArgValue(argExprs[1], frame, 'sink') : mkUnit();
    const cell = h.heapId ? tracer.heap.get(h.heapId) : null;
    if (cell) { cell.alive = false; cell.note = 'abandoned cleanly'; }
    return err;
  }
  return undefined;
}

export function tryCallBuiltinMethod(tracer, recvPlace, recvVal, method, argExprs, frame) {
  if (recvVal.tag === 'region_token') {
    const evalArgs = argExprs.map((a, idx) => {
      const mode = (method === 'rewind' || method === 'commit' || method === 'take') && idx === 0 ? 'sink' : 'val';
      return tracer.evalArgValue(a, frame, mode);
    });
    return execRegionMethod(tracer, recvVal, method, evalArgs);
  }

  // `repr` enum `.to_raw()`
  if (method === 'to_raw' && recvVal.tag === 'enum') {
    const enumDecl = tracer.enums.get(recvVal.enumName);
    const ty = enumDecl?.reprType || 'u8';
    const raw = recvVal.rawDisc ?? enumDecl?.discMap?.get(recvVal.variant) ?? 0n;
    return mkInt(raw, ty === '_' ? 'i64' : ty);
  }

  // Option / Result helpers
  if (recvVal.tag === 'enum' && (recvVal.enumName === 'Option' || recvVal.enumName === 'Result')) {
    if (method === 'unwrap_or') {
      const fb = tracer.evalArgValue(argExprs[0], frame, 'val');
      return (recvVal.variant === 'Some' || recvVal.variant === 'Ok') ? deepCloneValue(recvVal.fields['0']) : fb;
    }
    if (method === 'unwrap') return deepCloneValue(recvVal.fields['0']);
    if (method === 'is_some' || method === 'is_ok') return mkBool(recvVal.variant === 'Some' || recvVal.variant === 'Ok');
    if (method === 'is_none' || method === 'is_err') return mkBool(recvVal.variant === 'None' || recvVal.variant === 'Err');
  }

  // Atomic methods
  if (recvVal.tag === 'append_buffer') {
    const cell = tracer.heap.get(recvVal.heapId);
    if (method === 'clone') return { tag: 'append_buffer', heapId: recvVal.heapId };
    if (method === 'len') return mkInt(BigInt(cell.items.length), 'u64');
    if (method === 'capacity') return mkInt(BigInt(cell.capacity), 'u64');
    if (method === 'try_push') {
      const at = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const val = tracer.evalArgValue(argExprs[1], frame, 'sink');
      if (at === cell.items.length && at < cell.capacity) {
        cell.items.push(deepCloneValue(val));
        cell.note = `${cell.items.length}/${cell.capacity}`;
        return mkBool(true);
      }
      return mkBool(false);
    }
    if (method === 'get') {
      const idx = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      return idx >= 0 && idx < cell.items.length ? someVal(deepCloneValue(cell.items[idx])) : noneVal();
    }
  }
  if (recvVal.tag === 'atomic' || recvVal.tag === 'shared') {
    const cell = tracer.heap.get(recvVal.heapId);
    if (method === 'clone' && recvVal.tag === 'shared') return { tag: 'shared', heapId: recvVal.heapId };
    if (method === 'ptr_eq' && recvVal.tag === 'shared') {
      const other = tracer.evalArgValue(argExprs[0], frame, 'in');
      return mkBool(recvVal.heapId === other.heapId);
    }
    if (method === 'load') return deepCloneValue(cell.value);
    if (method === 'store') {
      cell.value = deepCloneValue(tracer.evalArgValue(argExprs[0], frame, 'val'));
      return mkUnit();
    }
    if (method === 'fetch_add' || method === 'fetch_or' || method === 'fetch_and' || method === 'fetch_sub') {
      const arg = tracer.evalArgValue(argExprs[0], frame, 'val');
      const old = deepCloneValue(cell.value);
      const ty = old.ty || arg.ty || 'u64';
      const nxt = method === 'fetch_add' ? old.val + arg.val
        : method === 'fetch_sub' ? old.val - arg.val
        : method === 'fetch_or' ? (old.val | arg.val)
        : (old.val & arg.val);
      cell.value = mkInt(wrapInt(nxt, ty), ty);
      return old;
    }
    if (method === 'compare_exchange') {
      const expected = tracer.evalArgValue(argExprs[0], frame, 'val');
      const desired = tracer.evalArgValue(argExprs[1], frame, 'val');
      if (valuesEqual(cell.value, expected)) {
        cell.value = deepCloneValue(desired);
        return okVal(deepCloneValue(expected));
      }
      return errVal(deepCloneValue(cell.value));
    }
  }

  // String / Byte-string methods
  if (recvVal.tag === 'str' || recvVal.tag === 'bstr') {
    if (method === 'len') {
      const len = recvVal.tag === 'bstr' ? recvVal.val.length : encoder.encode(recvVal.val).length;
      return mkInt(BigInt(len), 'u64');
    }
    if (method === 'as_str') return recvVal;
    if (method === 'as_bytes' || method === 'as_slice') {
      const bytes = recvVal.tag === 'bstr'
        ? Uint8Array.from(recvVal.val, c => c.charCodeAt(0) & 0xff)
        : encoder.encode(recvVal.val);
      return makeByteSlice(bytes);
    }
    if (method === 'push_str' && recvPlace) {
      const arg = tracer.evalArgValue(argExprs[0], frame, 'in');
      recvPlace.set(mkStr(recvVal.val + arg.val));
      return mkUnit();
    }
    if (method === 'push_char' && recvPlace) {
      const ch = tracer.evalArgValue(argExprs[0], frame, 'val');
      recvPlace.set(mkStr(recvVal.val + String.fromCodePoint(Number(ch.val))));
      return mkUnit();
    }
    if (method === 'next_char') {
      const off = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const bytes = encoder.encode(recvVal.val);
      if (off >= bytes.length) return noneVal();
      const b0 = bytes[off];
      const width = b0 < 0x80 ? 1 : (b0 & 0xe0) === 0xc0 ? 2 : (b0 & 0xf0) === 0xe0 ? 3 : 4;
      const sliceStr = decoder.decode(bytes.slice(off, off + width));
      const cp = sliceStr.codePointAt(0) || 0;
      return someVal({ tag: 'tuple', items: [mkChar(cp), mkInt(BigInt(off + width), 'u64')] });
    }
  }

  // ChunkSeq / Slice / Array methods
  if (recvVal.tag === 'seq') {
    const cell = tracer.heap.get(recvVal.heapId);
    if (method === 'push') {
      const v = tracer.evalArgValue(argExprs[0], frame, 'sink');
      cell.items.push(deepCloneValue(v));
      if (cell.items.length > cell.cap) cell.cap = Math.max(cell.items.length, cell.cap * 2);
      return mkUnit();
    }
    if (method === 'pop') {
      return cell.items.length ? someVal(cell.items.pop()) : noneVal();
    }
    if (method === 'resize') {
      const targetLen = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const fill = tracer.evalArgValue(argExprs[1], frame, 'val');
      while (cell.items.length < targetLen) cell.items.push(deepCloneValue(fill));
      if (cell.items.length > targetLen) cell.items.length = targetLen;
      if (targetLen > cell.cap) cell.cap = targetLen;
      return mkUnit();
    }
    if (method === 'as_slice' || method === 'as_slice_mut') {
      return {
        tag: 'slice', heapId: cell.id, start: 0, end: cell.items.length,
        getItems: () => cell.items, setItem: (i, v) => { cell.items[i] = v; },
      };
    }
    if (method === 'extend_from_within' || method === 'try_extend_from_within') {
      const lo = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const hi = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
      if (lo < 0 || hi < lo || hi > cell.items.length) return method.startsWith('try_') ? mkBool(false) : mkUnit();
      const copied = cell.items.slice(lo, hi).map(deepCloneValue);
      cell.items.push(...copied);
      if (cell.items.length > cell.cap) cell.cap = cell.items.length;
      return method.startsWith('try_') ? mkBool(true) : mkUnit();
    }
    if (method === 'extend_reversed') {
      const srcVal = tracer.evalArgValue(argExprs[0], frame, 'in');
      const sb = getBackingSlice(srcVal, tracer);
      if (sb) {
        for (let k = sb.end - 1; k >= sb.start; k--) cell.items.push(deepCloneValue(sb.items[k]));
        if (cell.items.length > cell.cap) cell.cap = cell.items.length;
      }
      return mkUnit();
    }
    if (method === 'extend_ascii_lowercase') {
      const srcVal = tracer.evalArgValue(argExprs[0], frame, 'in');
      const sb = getBackingSlice(srcVal, tracer);
      if (sb) {
        for (let k = sb.start; k < sb.end; k++) {
          let b = Number(sb.items[k].val) & 0xff;
          if (b >= 65 && b <= 90) b += 32;
          cell.items.push(mkInt(BigInt(b), 'u8'));
        }
        if (cell.items.length > cell.cap) cell.cap = cell.items.length;
      }
      return mkUnit();
    }
  }

  const backing = getBackingSlice(recvVal, tracer);
  if (backing) {
    const len = backing.end - backing.start;
    if (method === 'len') return mkInt(BigInt(len), 'u64');
    if (method === 'as_slice' || method === 'as_slice_mut') {
      return {
        tag: 'slice', heapId: backing.heapId, start: backing.start, end: backing.end,
        getItems: () => backing.items, setItem: (i, v) => backing.items[i] = v,
      };
    }
    if (method === 'subslice') {
      const s = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const e = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
      return {
        tag: 'slice', heapId: backing.heapId,
        start: backing.start + s,
        end: Math.min(backing.end, backing.start + e),
        getItems: () => backing.items,
        setItem: (i, v) => { backing.items[i] = v; },
      };
    }
    if (method === 'try_get') {
      const idx = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      if (idx < 0 || idx >= len) return noneVal();
      return someVal(deepCloneValue(backing.items[backing.start + idx]));
    }
    if (method === 'try_set') {
      const idx = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const val = tracer.evalArgValue(argExprs[1], frame, 'sink');
      if (idx < 0 || idx >= len) return mkBool(false);
      backing.items[backing.start + idx] = deepCloneValue(val);
      return mkBool(true);
    }
    if (method === 'swap') {
      const i = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const j = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
      if (i >= 0 && i < len && j >= 0 && j < len && i !== j) {
        const tmp = backing.items[backing.start + i];
        backing.items[backing.start + i] = backing.items[backing.start + j];
        backing.items[backing.start + j] = tmp;
      }
      return mkUnit();
    }
    if (method === 'copy_within' || method === 'try_copy_within') {
      const lo = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const hi = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
      const at = Number(tracer.evalArgValue(argExprs[2], frame, 'val').val);
      const count = hi - lo;
      if (lo < 0 || hi < lo || hi > len || at < 0 || at + count > len) return method.startsWith('try_') ? mkBool(false) : mkUnit();
      const seg = backing.items.slice(backing.start + lo, backing.start + hi).map(deepCloneValue);
      for (let k = 0; k < count; k++) backing.items[backing.start + at + k] = seg[k];
      return method.startsWith('try_') ? mkBool(true) : mkUnit();
    }
    if (method === 'fill' || method === 'try_fill') {
      if (argExprs.length === 1) {
        const v = tracer.evalArgValue(argExprs[0], frame, 'val');
        for (let k = 0; k < len; k++) backing.items[backing.start + k] = deepCloneValue(v);
        return method.startsWith('try_') ? mkBool(true) : mkUnit();
      }
      const lo = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const hi = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
      const v = tracer.evalArgValue(argExprs[2], frame, 'val');
      if (lo < 0 || hi < lo || hi > len) return method.startsWith('try_') ? mkBool(false) : mkUnit();
      for (let k = lo; k < hi; k++) backing.items[backing.start + k] = deepCloneValue(v);
      return method.startsWith('try_') ? mkBool(true) : mkUnit();
    }
    if (method === 'sum_be16') {
      let sum = 0n;
      for (let k = 0; k + 1 < len; k += 2) {
        const hi = BigInt(backing.items[backing.start + k].val) & 0xffn;
        const lo = BigInt(backing.items[backing.start + k + 1].val) & 0xffn;
        sum = BigInt.asUintN(64, sum + ((hi << 8n) | lo));
      }
      if (len % 2 === 1) {
        const last = BigInt(backing.items[backing.start + len - 1].val) & 0xffn;
        sum = BigInt.asUintN(64, sum + (last << 8n));
      }
      return mkInt(sum, 'u64');
    }
    if (method === 'find_byte') {
      const target = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val) & 0xff;
      for (let k = 0; k < len; k++) {
        if ((Number(backing.items[backing.start + k].val) & 0xff) === target) return someVal(mkInt(BigInt(k), 'u64'));
      }
      return noneVal();
    }
    if (method === 'find_either') {
      const a = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val) & 0xff;
      const b = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val) & 0xff;
      for (let k = 0; k < len; k++) {
        const v = Number(backing.items[backing.start + k].val) & 0xff;
        if (v === a || v === b) return someVal(mkInt(BigInt(k), 'u64'));
      }
      return noneVal();
    }
    if (method === 'find_not_in') {
      const loMask = BigInt.asUintN(64, BigInt(tracer.evalArgValue(argExprs[0], frame, 'val').val));
      const hiMask = BigInt.asUintN(64, BigInt(tracer.evalArgValue(argExprs[1], frame, 'val').val));
      const highOk = Boolean(tracer.evalArgValue(argExprs[2], frame, 'val').val);
      for (let k = 0; k < len; k++) {
        const x = Number(backing.items[backing.start + k].val) & 0xff;
        const inClass = x < 64
          ? Boolean((loMask >> BigInt(x)) & 1n)
          : x < 128
            ? Boolean((hiMask >> BigInt(x - 64)) & 1n)
            : highOk;
        if (!inClass) return someVal(mkInt(BigInt(k), 'u64'));
      }
      return noneVal();
    }
    if (method === 'eq' || method === 'eq_ignore_ascii_case') {
      const otherVal = tracer.evalArgValue(argExprs[0], frame, 'in');
      const ob = getBackingSlice(otherVal, tracer);
      if (!ob || (ob.end - ob.start) !== len) return mkBool(false);
      const fold = method === 'eq_ignore_ascii_case';
      for (let k = 0; k < len; k++) {
        let x = Number(backing.items[backing.start + k].val) & 0xff;
        let y = Number(ob.items[ob.start + k].val) & 0xff;
        if (fold) {
          if (x >= 65 && x <= 90) x += 32;
          if (y >= 65 && y <= 90) y += 32;
        }
        if (x !== y) return mkBool(false);
      }
      return mkBool(true);
    }
    if (method === 'cmp') {
      const otherVal = tracer.evalArgValue(argExprs[0], frame, 'in');
      const ob = getBackingSlice(otherVal, tracer);
      const olen = ob ? (ob.end - ob.start) : 0;
      const minLen = Math.min(len, olen);
      for (let k = 0; k < minLen; k++) {
        const x = Number(backing.items[backing.start + k].val) & 0xff;
        const y = Number(ob.items[ob.start + k].val) & 0xff;
        if (x !== y) return mkInt(x < y ? -1n : 1n, 'i32');
      }
      return mkInt(len === olen ? 0n : (len < olen ? -1n : 1n), 'i32');
    }
    if (method === 'make_ascii_lowercase' || method === 'try_make_ascii_lowercase') {
      const lo = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const hi = Number(tracer.evalArgValue(argExprs[1], frame, 'val').val);
      if (lo < 0 || hi < lo || hi > len) return method.startsWith('try_') ? mkBool(false) : mkUnit();
      for (let k = lo; k < hi; k++) {
        const cur = Number(backing.items[backing.start + k].val) & 0xff;
        if (cur >= 65 && cur <= 90) backing.items[backing.start + k] = mkInt(BigInt(cur + 32), 'u8');
      }
      return method.startsWith('try_') ? mkBool(true) : mkUnit();
    }
    if (method === 'next_char') {
      const off = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      if (off < 0 || off >= len) return noneVal();
      const bytes = Uint8Array.from(backing.items.slice(backing.start + off, backing.end), x => Number(x.val) & 0xff);
      const b0 = bytes[0];
      const width = b0 < 0x80 ? 1 : (b0 & 0xe0) === 0xc0 ? 2 : (b0 & 0xf0) === 0xe0 ? 3 : 4;
      if (width > bytes.length) return noneVal();
      const cp = decoder.decode(bytes.slice(0, width)).codePointAt(0) || 0;
      return someVal({ tag: 'tuple', items: [mkChar(cp), mkInt(BigInt(off + width), 'u64')] });
    }
    // Endian u16/u32 reads & writes
    if (method === 'try_read_u16_be' || method === 'try_read_u16_le') {
      const off = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      if (off < 0 || off + 2 > len) return noneVal();
      const b0 = BigInt(backing.items[backing.start + off].val) & 0xffn;
      const b1 = BigInt(backing.items[backing.start + off + 1].val) & 0xffn;
      const v = method.endsWith('_be') ? ((b0 << 8n) | b1) : ((b1 << 8n) | b0);
      return someVal(mkInt(v, 'u16'));
    }
    if (method === 'try_read_u32_be' || method === 'try_read_u32_le') {
      const off = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      if (off < 0 || off + 4 > len) return noneVal();
      const bs = [0, 1, 2, 3].map(k => BigInt(backing.items[backing.start + off + k].val) & 0xffn);
      const v = method.endsWith('_be')
        ? ((bs[0] << 24n) | (bs[1] << 16n) | (bs[2] << 8n) | bs[3])
        : ((bs[3] << 24n) | (bs[2] << 16n) | (bs[1] << 8n) | bs[0]);
      return someVal(mkInt(v, 'u32'));
    }
    if (method === 'try_write_u16_be' || method === 'try_write_u16_le') {
      const off = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const val = BigInt(tracer.evalArgValue(argExprs[1], frame, 'val').val) & 0xffffn;
      if (off < 0 || off + 2 > len) return mkBool(false);
      const hi = mkInt((val >> 8n) & 0xffn, 'u8');
      const lo = mkInt(val & 0xffn, 'u8');
      backing.items[backing.start + off] = method.endsWith('_be') ? hi : lo;
      backing.items[backing.start + off + 1] = method.endsWith('_be') ? lo : hi;
      return mkBool(true);
    }
    if (method === 'try_write_u32_be' || method === 'try_write_u32_le') {
      const off = Number(tracer.evalArgValue(argExprs[0], frame, 'val').val);
      const val = BigInt(tracer.evalArgValue(argExprs[1], frame, 'val').val) & 0xffff_ffffn;
      if (off < 0 || off + 4 > len) return mkBool(false);
      const bytes = [24n, 16n, 8n, 0n].map(sh => mkInt((val >> sh) & 0xffn, 'u8'));
      if (method.endsWith('_le')) bytes.reverse();
      for (let k = 0; k < 4; k++) backing.items[backing.start + off + k] = bytes[k];
      return mkBool(true);
    }
  }

  if (recvVal?.vvec) {
    if (method === 'simd_eq') {
      const o = tracer.evalArgValue(argExprs[0], frame, 'val');
      return { tag: 'array', vmask: true, items: recvVal.items.map((x, i) => mkBool(BigInt(x.val) === BigInt(o.items[i].val))) };
    }
    if (method === 'bit_xor') {
      const o = tracer.evalArgValue(argExprs[0], frame, 'val');
      return { tag: 'array', vvec: true, elemTy: recvVal.elemTy, items: recvVal.items.map((x, i) => mkInt(BigInt(x.val) ^ BigInt(o.items[i].val), recvVal.elemTy)) };
    }
    if (method === 'reduce_xor') {
      return mkInt(recvVal.items.reduce((acc, x) => acc ^ BigInt(x.val), 0n), recvVal.elemTy);
    }
  }
  if (recvVal?.vmask) {
    if (method === 'and') {
      const o = tracer.evalArgValue(argExprs[0], frame, 'val');
      return { tag: 'array', vmask: true, items: recvVal.items.map((x, i) => mkBool(Boolean(x.val && o.items[i]?.val))) };
    }
    if (method === 'count_ones') {
      return mkInt(BigInt(recvVal.items.filter(x => x.val).length), 'u64');
    }
  }

  return undefined;
}

// Vesper value model, width-exact BigInt/IEEE-754 arithmetic, and memory
// snapshot serializer for the interactive debugger & memory inspector.

export const INT_SPECS = {
  i8: { bits: 8n, signed: true },
  i16: { bits: 16n, signed: true },
  i32: { bits: 32n, signed: true },
  i64: { bits: 64n, signed: true },
  i128: { bits: 128n, signed: true },
  isize: { bits: 64n, signed: true },
  u8: { bits: 8n, signed: false },
  u16: { bits: 16n, signed: false },
  u32: { bits: 32n, signed: false },
  u64: { bits: 64n, signed: false },
  u128: { bits: 128n, signed: false },
  usize: { bits: 64n, signed: false },
};

export function intBounds(ty = 'i64') {
  const spec = INT_SPECS[ty] || INT_SPECS.i64;
  if (spec.signed) {
    const half = 1n << (spec.bits - 1n);
    return { min: -half, max: half - 1n, bits: spec.bits, signed: true };
  }
  return { min: 0n, max: (1n << spec.bits) - 1n, bits: spec.bits, signed: false };
}

export function wrapInt(big, ty = 'i64') {
  const spec = INT_SPECS[ty] || INT_SPECS.i64;
  const n = Number(spec.bits);
  return spec.signed ? BigInt.asIntN(n, big) : BigInt.asUintN(n, big);
}

export function clampInt(big, ty = 'i64') {
  const { min, max } = intBounds(ty);
  return big < min ? min : big > max ? max : big;
}

export function mkInt(val, ty = null) {
  const b = typeof val === 'bigint' ? val : BigInt(Math.trunc(Number(val) || 0));
  return { tag: 'int', val: ty ? wrapInt(b, ty) : b, ty };
}
export function mkFloat(val, ty = 'f64') {
  return { tag: 'float', val: ty === 'f32' ? Math.fround(Number(val)) : Number(val), ty };
}
export function mkBool(val) { return { tag: 'bool', val: Boolean(val) }; }
export function mkUnit() { return { tag: 'unit' }; }
export function mkChar(cp) { return { tag: 'char', val: Number(cp) }; }
export function mkStr(val, heapId = null) { return { tag: 'str', val: String(val), heapId }; }

export class EffectSignal {
  constructor(effect, op, args, label = null) {
    this.effect = effect;
    this.op = op;
    this.args = args;
    this.label = label;
  }
}

export function inferIntType(a, b) {
  return a?.ty || b?.ty || 'i64';
}

export function evalIntBinOp(op, a, b) {
  const ty = inferIntType(a, b);
  const lv = BigInt(a.val);
  const rv = BigInt(b.val);
  const { min, max, bits } = intBounds(ty);

  const check = res => {
    if (res < min || res > max) {
      throw new EffectSignal('Fail', 'raise', [{ tag: 'enum', enumName: 'ArithOverflow', variant: 'Overflow', shape: 'unit', fields: {} }]);
    }
    return mkInt(res, ty);
  };

  switch (op) {
    case '+': return check(lv + rv);
    case '-': return check(lv - rv);
    case '*': return check(lv * rv);
    case '/':
      if (rv === 0n) throw new EffectSignal('Fail', 'raise', [mkInt(0n, ty)]);
      if (min !== 0n && lv === min && rv === -1n) return check(max + 1n);
      return mkInt(lv / rv, ty);
    case '%':
      if (rv === 0n) throw new EffectSignal('Fail', 'raise', [mkInt(0n, ty)]);
      return mkInt(lv % rv, ty);
    case '+%': return mkInt(wrapInt(lv + rv, ty), ty);
    case '-%': return mkInt(wrapInt(lv - rv, ty), ty);
    case '*%': return mkInt(wrapInt(lv * rv, ty), ty);
    case '+|': return mkInt(clampInt(lv + rv, ty), ty);
    case '-|': return mkInt(clampInt(lv - rv, ty), ty);
    case '*|': return mkInt(clampInt(lv * rv, ty), ty);
    case '&': return mkInt(wrapInt(lv & rv, ty), ty);
    case '|': return mkInt(wrapInt(lv | rv, ty), ty);
    case '^': return mkInt(wrapInt(lv ^ rv, ty), ty);
    case '<<':
    case '<<%': {
      const sh = rv & (bits - 1n);
      return mkInt(wrapInt(lv << sh, ty), ty);
    }
    case '>>': {
      const sh = rv & (bits - 1n);
      return mkInt(wrapInt(lv >> sh, ty), ty);
    }
    case '==': return mkBool(lv === rv);
    case '!=': return mkBool(lv !== rv);
    case '<': return mkBool(lv < rv);
    case '<=': return mkBool(lv <= rv);
    case '>': return mkBool(lv > rv);
    case '>=': return mkBool(lv >= rv);
    default: throw new Error(`Unsupported int op ${op}`);
  }
}

export function evalFloatBinOp(op, a, b) {
  const lv = Number(a.val);
  const rv = Number(b.val);
  const ty = a.ty === 'f32' && b.ty === 'f32' ? 'f32' : 'f64';
  switch (op) {
    case '+': case '+%': return mkFloat(lv + rv, ty);
    case '-': case '-%': return mkFloat(lv - rv, ty);
    case '*': case '*%': return mkFloat(lv * rv, ty);
    case '/': return mkFloat(lv / rv, ty);
    case '%': return mkFloat(lv % rv, ty);
    case '==': return mkBool(lv === rv);
    case '!=': return mkBool(lv !== rv);
    case '<': return mkBool(lv < rv);
    case '<=': return mkBool(lv <= rv);
    case '>': return mkBool(lv > rv);
    case '>=': return mkBool(lv >= rv);
    default: throw new Error(`Unsupported float op ${op}`);
  }
}

export function evalCast(op, val, targetTy) {
  if (targetTy === 'f64' || targetTy === 'f32') {
    const n = val.tag === 'float' ? val.val : Number(val.val);
    return mkFloat(n, targetTy);
  }
  if (INT_SPECS[targetTy]) {
    const big = val.tag === 'float' ? BigInt(Math.trunc(val.val)) : val.tag === 'bool' ? (val.val ? 1n : 0n) : val.tag === 'char' ? BigInt(val.val) : BigInt(val.val);
    const { min, max } = intBounds(targetTy);
    if (op === 'as?') {
      if (big < min || big > max) {
        throw new EffectSignal('Fail', 'raise', [{ tag: 'enum', enumName: 'ArithOverflow', variant: 'Overflow', shape: 'unit', fields: {} }]);
      }
      return mkInt(big, targetTy);
    }
    if (op === 'as|') return mkInt(clampInt(big, targetTy), targetTy);
    return mkInt(wrapInt(big, targetTy), targetTy);
  }
  return val;
}

export function f64ToBits(num) {
  const buf = new ArrayBuffer(8);
  new DataView(buf).setFloat64(0, Number(num), true);
  return new DataView(buf).getBigUint64(0, true);
}

export function f64FromBits(bits) {
  const buf = new ArrayBuffer(8);
  new DataView(buf).setBigUint64(0, BigInt.asUintN(64, BigInt(bits)), true);
  return new DataView(buf).getFloat64(0, true);
}

export function rotateLeft(val, shift, ty = 'u64') {
  const { bits } = intBounds(ty || 'u64');
  const mask = (1n << bits) - 1n;
  const u = BigInt(val) & mask;
  const s = ((BigInt(shift) % bits) + bits) % bits;
  return mkInt(wrapInt(((u << s) | (u >> (bits - s))) & mask, ty || 'u64'), ty || 'u64');
}

export function rotateRight(val, shift, ty = 'u64') {
  const { bits } = intBounds(ty || 'u64');
  const mask = (1n << bits) - 1n;
  const u = BigInt(val) & mask;
  const s = ((BigInt(shift) % bits) + bits) % bits;
  return mkInt(wrapInt(((u >> s) | (u << (bits - s))) & mask, ty || 'u64'), ty || 'u64');
}

export function countOnes(val, ty = 'u64') {
  const { bits } = intBounds(ty || 'u64');
  let u = BigInt.asUintN(Number(bits), BigInt(val));
  let c = 0n;
  while (u > 0n) { c += u & 1n; u >>= 1n; }
  return mkInt(c, 'u32');
}

export const someVal = v => ({ tag: 'enum', enumName: 'Option', variant: 'Some', shape: 'tuple', fields: { '0': v } });
export const noneVal = () => ({ tag: 'enum', enumName: 'Option', variant: 'None', shape: 'unit', fields: {} });
export const okVal = v => ({ tag: 'enum', enumName: 'Result', variant: 'Ok', shape: 'tuple', fields: { '0': v } });
export const errVal = e => ({ tag: 'enum', enumName: 'Result', variant: 'Err', shape: 'tuple', fields: { '0': e } });

export function deepCloneValue(v) {
  if (!v || typeof v !== 'object') return v;
  if (v.tag === 'tuple' || v.tag === 'array') return { ...v, items: v.items.map(deepCloneValue) };
  if (v.tag === 'struct' || v.tag === 'enum') {
    const fields = {};
    for (const [k, fv] of Object.entries(v.fields || {})) fields[k] = deepCloneValue(fv);
    return { ...v, fields };
  }
  if (v.tag === 'closure') return { ...v };
  return { ...v };
}

export function valueByteSize(v) {
  if (!v || typeof v !== 'object') return 8;
  if (v.tag === 'unit') return 0;
  if (v.tag === 'tuple' || v.tag === 'array') return Math.max(8, v.items.reduce((s, x) => s + valueByteSize(x), 0));
  if (v.tag === 'struct') {
    const vals = Object.values(v.fields || {});
    return Math.max(8, vals.reduce((s, x) => s + valueByteSize(x), 0));
  }
  if (v.tag === 'enum') {
    const vals = Object.values(v.fields || {});
    return 8 + vals.reduce((s, x) => s + valueByteSize(x), 0);
  }
  return 8;
}

export function valuesEqual(a, b) {
  if (!a || !b) return a === b;
  if (a.tag !== b.tag) return false;
  if (a.tag === 'int') return BigInt(a.val) === BigInt(b.val);
  if (a.tag === 'float') return Number(a.val) === Number(b.val);
  if (a.tag === 'bool' || a.tag === 'str' || a.tag === 'bstr' || a.tag === 'char') return a.val === b.val;
  if (a.tag === 'unit') return true;
  if (a.tag === 'tuple' || a.tag === 'array') return a.items.length === b.items.length && a.items.every((x, i) => valuesEqual(x, b.items[i]));
  if (a.tag === 'enum') {
    if (a.variant !== b.variant) return false;
    const ks = Object.keys(a.fields || {});
    return ks.length === Object.keys(b.fields || {}).length && ks.every(k => valuesEqual(a.fields[k], b.fields[k]));
  }
  if (a.tag === 'struct') {
    const ks = Object.keys(a.fields || {});
    return ks.every(k => valuesEqual(a.fields[k], b.fields[k]));
  }
  return a.heapId !== undefined ? a.heapId === b.heapId : false;
}

export function formatOutput(v, heap = null) {
  if (!v || typeof v !== 'object') return String(v ?? '()');
  switch (v.tag) {
    case 'int': return String(v.val);
    case 'float': {
      if (Number.isNaN(v.val)) return 'NaN';
      if (!Number.isFinite(v.val)) return v.val > 0 ? 'inf' : '-inf';
      if (Number.isInteger(v.val)) return Object.is(v.val, -0) ? '-0.0' : `${v.val}.0`;
      return String(v.val);
    }
    case 'bool': return v.val ? 'true' : 'false';
    case 'char': return `'${String.fromCodePoint(v.val)}'`;
    case 'str': return JSON.stringify(v.val);
    case 'bstr': return `b${JSON.stringify(v.val)}`;
    case 'unit': return '()';
    case 'uninit': return 'uninit';
    case 'moved': return '<moved>';
    case 'ghost': return formatOutput(v.inner, heap);
    case 'tuple': return `(${v.items.map(x => formatOutput(x, heap)).join(', ')})`;
    case 'array': return `[${v.items.map(x => formatOutput(x, heap)).join(', ')}]`;
    case 'box': {
      const cell = heap?.get(v.heapId);
      return cell ? `Box(${formatOutput(cell.value, heap)})` : `Box#${v.heapId}`;
    }
    case 'seq': {
      const cell = heap?.get(v.heapId);
      return cell ? `[${cell.items.map(x => formatOutput(x, heap)).join(', ')}]` : `Seq#${v.heapId}`;
    }
    case 'slice': {
      const arr = v.getItems ? v.getItems() : (v.items || []);
      return `&[${arr.slice(v.start, v.end).map(x => formatOutput(x, heap)).join(', ')}]`;
    }
    case 'atomic':
    case 'shared': {
      const cell = heap?.get(v.heapId);
      return cell ? `${v.tag === 'atomic' ? 'Atomic' : 'Shared'}(${formatOutput(cell.value, heap)})` : `${v.tag}#${v.heapId}`;
    }
    case 'region_handle': return `${v.regionName || 'r'}:${v.kind}@+0x${(v.offset || 0).toString(16)}`;
    case 'closure': return `<fn(${(v.params || []).map(p => p.name).join(', ')})>`;
    case 'struct': {
      if (v.isQuotient) return `${v.name} ⟨quotient repr hidden⟩`;
      const parts = Object.entries(v.fields || {}).map(([k, fv]) => `${k}: ${formatOutput(fv, heap)}`);
      return parts.length ? `${v.name} { ${parts.join(', ')} }` : v.name;
    }
    case 'enum': {
      const prefix = v.enumName ? `${v.enumName}::${v.variant}` : v.variant;
      if (v.shape === 'unit') return prefix;
      if (v.shape === 'tuple') {
        const vals = Object.keys(v.fields || {}).sort((a, b) => Number(a) - Number(b)).map(k => formatOutput(v.fields[k], heap));
        return `${prefix}(${vals.join(', ')})`;
      }
      const parts = Object.entries(v.fields || {}).map(([k, fv]) => `${k}: ${formatOutput(fv, heap)}`);
      return `${prefix} { ${parts.join(', ')} }`;
    }
    default: return String(v.val ?? v.tag);
  }
}

// Interactive Vesper Scoped Arena (Region) Byte-Slab & Static Memory Layout Explorer.

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function pill(text, tone = "neutral") {
  return el("span", `dbg-pill dbg-pill-${tone}`, text);
}

function modeTone(mode) {
  if (mode === "linear") return "linear";
  if (mode === "copy") return "copy";
  if (mode === "affine") return "affine";
  if (mode === "ghost") return "ghost";
  return "neutral";
}

function passTone(pm) {
  if (pm === "inout" || pm === "out") return "amber";
  if (pm === "sink") return "linear";
  if (pm === "in") return "copy";
  if (pm === "proj") return "accent";
  return "neutral";
}

const PRIMITIVE_BYTES = {
  bool: [1, 1], u8: [1, 1], i8: [1, 1],
  u16: [2, 2], i16: [2, 2], u16be: [2, 1], u16le: [2, 1],
  u32: [4, 4], i32: [4, 4], f32: [4, 4], char: [4, 4], u32be: [4, 1], u32le: [4, 1],
  u64: [8, 8], i64: [8, 8], f64: [8, 8], usize: [8, 8], isize: [8, 8], u64be: [8, 1], u64le: [8, 1],
  u128: [16, 16], i128: [16, 16],
  Str: [24, 8], String: [24, 8],
};

export function estimateTypeBytes(ty = "", isWire = false) {
  const clean = (ty || "").trim();
  if (!clean || clean === "()" || clean === "Unit") return { size: 0, align: 1 };
  if (clean.startsWith("ghost ")) return { size: 0, align: 1 };
  const arrM = /^\[\s*([^;]+);\s*(\d+)\s*\]$/.exec(clean);
  if (arrM) {
    const inner = estimateTypeBytes(arrM[1], isWire);
    return { size: inner.size * Number(arrM[2]), align: isWire ? 1 : inner.align };
  }
  const base = clean.replace(/\[.*$/, "").trim();
  if (PRIMITIVE_BYTES[base]) {
    const [sz, al] = PRIMITIVE_BYTES[base];
    return { size: sz, align: isWire ? 1 : al };
  }
  if (base === "Box" || base === "ChunkSeq" || base === "RegionBox" || base === "RegionRef" || base === "Atomic" || base === "Shared") {
    return { size: 8, align: 8 };
  }
  if (base === "Slice") return { size: 24, align: 8 };
  if (base.startsWith("dyn ")) return { size: 16, align: 8 };
  if (base.startsWith("fn(")) return { size: 16, align: 8 };
  if (base === "Option") {
    const innerM = /^Option\[(.+)\]$/.exec(clean);
    const inner = innerM ? estimateTypeBytes(innerM[1], isWire) : { size: 8, align: 8 };
    return { size: inner.size + Math.max(inner.align, 1), align: inner.align };
  }
  return { size: 8, align: isWire ? 1 : 8 };
}

export function computeStructLayout(st, source = "") {
  const isWire = new RegExp(`\\bwire\\s+(?:copy\\s+|linear\\s+|affine\\s+)?struct\\s+${st.name}\\b`).test(source);
  let offset = 0;
  let maxAlign = 1;
  let totalPadding = 0;
  const fields = [];

  for (const f of st.fields) {
    if (f.isGhost) {
      fields.push({ name: f.name, ty: f.ty, offset, size: 0, paddingBefore: 0, isGhost: true, lane: f.lane });
      continue;
    }
    const { size, align } = estimateTypeBytes(f.ty, isWire);
    maxAlign = Math.max(maxAlign, align);
    const aligned = isWire ? offset : Math.ceil(offset / align) * align;
    const pad = aligned - offset;
    totalPadding += pad;
    fields.push({ name: f.name, ty: f.ty, offset: aligned, size, paddingBefore: pad, isGhost: false, lane: f.lane });
    offset = aligned + size;
  }

  const totalSize = isWire ? offset : (offset === 0 ? 0 : Math.ceil(offset / maxAlign) * maxAlign);
  const tailPad = totalSize - offset;
  totalPadding += tailPad;
  const perCacheLine = totalSize > 0 ? Math.floor(64 / totalSize) : 64;

  return {
    name: st.name,
    mode: st.mode,
    tiled: st.tiled,
    isWire,
    fields,
    totalSize,
    align: maxAlign,
    totalPadding,
    tailPad,
    perCacheLine,
  };
}

export function renderArenaByteSlab(region) {
  const wrap = el("div", "le-arena-slab-wrap");
  const cap = Math.max(1, region.capacity || 64);

  // Cache-line / byte ruler header
  const ruler = el("div", "le-arena-ruler");
  ruler.append(
    el("span", "", "0x00"),
    el("span", "", `cursor +0x${(region.used || 0).toString(16).toUpperCase()} (${region.used} B)`),
    el("span", "", `peak ${region.peak || region.used} B / cap ${cap} B`),
  );
  wrap.append(ruler);

  // Proportional slab bar
  const track = el("div", "le-arena-track");

  // 64-byte L1 cache-line boundary ticks
  for (let cl = 64; cl < cap; cl += 64) {
    const tick = el("span", "le-cl-tick");
    tick.style.left = `${(cl / cap) * 100}%`;
    tick.title = `64B L1 cache-line boundary (+0x${cl.toString(16).toUpperCase()})`;
    track.append(tick);
  }

  for (const s of (region.slots || [])) {
    const block = el("div", `le-arena-block is-${s.status}`);
    const leftPct = Math.min(99, (s.offset / cap) * 100);
    const widthPct = Math.max(2, Math.min(100 - leftPct, (s.size / cap) * 100));
    block.style.left = `${leftPct}%`;
    block.style.width = `${widthPct}%`;
    block.title = `Slot #${s.slotId} (${s.kind}): +0x${s.offset.toString(16).toUpperCase()}..${(s.offset + s.size).toString(16).toUpperCase()} (${s.size} B, ${s.status}) = ${s.value}`;
    if (widthPct >= 10) {
      block.append(el("span", "le-block-lbl", `#${s.slotId} ${s.size}B`));
    }
    track.append(block);
  }

  // LIFO Watermark pins
  for (const cp of (region.checkpoints || [])) {
    const pin = el("span", `dbg-cp-pin is-${cp.status}`);
    pin.style.left = `${Math.min(99, (cp.offset / cap) * 100)}%`;
    pin.title = `Watermark #${cp.cpId} @ +0x${cp.offset.toString(16).toUpperCase()} (${cp.offset} B · ${cp.status})`;
    track.append(pin);
  }

  // Live O(1) bump cursor indicator
  const cursor = el("span", "le-bump-cursor");
  cursor.style.left = `${Math.min(100, ((region.used || 0) / cap) * 100)}%`;
  cursor.title = `O(1) bump cursor @ ${region.used} B`;
  track.append(cursor);

  wrap.append(track);
  return wrap;
}

export function renderStructByteBar(layout) {
  const wrap = el("div", "le-byte-bar-wrap");
  const total = Math.max(1, layout.totalSize);
  const bar = el("div", "le-byte-bar");
  const tones = ["teal", "blue", "amber", "purple", "accent"];
  let colorIdx = 0;

  for (const f of layout.fields) {
    if (f.isGhost) continue;
    if (f.paddingBefore > 0) {
      const pad = el("div", "le-byte-seg is-pad");
      pad.style.flex = String(f.paddingBefore);
      pad.title = `Alignment padding: ${f.paddingBefore} B`;
      pad.textContent = `pad ${f.paddingBefore}B`;
      bar.append(pad);
    }
    const seg = el("div", `le-byte-seg tone-${tones[colorIdx++ % tones.length]}`);
    seg.style.flex = String(Math.max(1, f.size));
    seg.title = `${f.name}: ${f.ty} @ +${f.offset} B (${f.size} B)`;
    seg.append(el("span", "le-seg-name", f.name), el("small", "le-seg-off", `+${f.offset} (${f.size}B)`));
    bar.append(seg);
  }
  if (layout.tailPad > 0) {
    const pad = el("div", "le-byte-seg is-pad");
    pad.style.flex = String(layout.tailPad);
    pad.title = `Tail stride padding: ${layout.tailPad} B`;
    pad.textContent = `pad ${layout.tailPad}B`;
    bar.append(pad);
  }
  if (layout.totalSize === 0) {
    const zst = el("div", "le-byte-seg is-ghost", "0 B (zero-sized / erased)");
    zst.style.flex = "1";
    bar.append(zst);
  }

  wrap.append(bar);
  if (layout.tiled) {
    const hotCols = layout.fields.filter(f => f.lane === "hot").map(f => f.name);
    const coldCols = layout.fields.filter(f => f.lane === "cold").map(f => f.name);
    const note = el("div", "le-tiled-note",
      `tiled(${layout.tiled}) AoSoA: groups ${layout.tiled} contiguous [${hotCols.join(", ") || "hot"}] lanes per SIMD tile; cold [${coldCols.join(", ") || "meta"}] stored out-of-band.`);
    wrap.append(note);
  }
  return wrap;
}

export function renderInlineLayoutsPane({ trace, source = "" }) {
  const d = trace?.declarations || { structs: [], enums: [], quotients: [], functions: [], effects: [], sugars: [], verifyNotes: [] };
  const body = el("div", "dbg-body");
  const grid = el("div", "dbg-grid");

  const left = el("div", "dbg-col");
  left.append(el("h4", "dbg-col-title", "Byte Layouts, Cache Lines & Niche Packing"));

  for (const st of d.structs) {
    const layout = computeStructLayout(st, source);
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `struct ${st.name}`), pill(st.mode, modeTone(st.mode)));
    if (layout.isWire) head.append(pill("wire (0 pad)", "amber"));
    if (st.tiled) head.append(pill(`tiled(${st.tiled})`, "accent"));
    head.append(el("span", "dbg-meta-right", `${layout.totalSize} B · align ${layout.align} B · ${layout.perCacheLine}/64B L1`));
    card.append(head);

    card.append(renderStructByteBar(layout));

    const list = el("div", "dbg-fields");
    for (const f of layout.fields) {
      const r = el("div", "dbg-field-row");
      r.append(el("code", "dbg-field-name", f.name));
      if (f.isGhost) r.append(pill("ghost @0 (0 B)", "ghost"));
      else r.append(pill(`+${f.offset}B (${f.size}B)`, "neutral"));
      if (f.lane) r.append(pill(f.lane, f.lane === "hot" ? "amber" : "neutral"));
      r.append(el("code", "dbg-field-val", f.ty));
      list.append(r);
    }
    card.append(list);
    left.append(card);
  }

  for (const en of d.enums) {
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `enum ${en.name}`), pill(en.mode, modeTone(en.mode)));
    if (en.isRepr) {
      const rSz = PRIMITIVE_BYTES[en.reprType]?.[0] || 8;
      head.append(pill(`repr ${en.reprType} (${rSz} B)`, "amber"));
    }
    card.append(head);
    const list = el("div", "dbg-fields");
    for (const v of en.variants) {
      const r = el("div", "dbg-field-row");
      r.append(el("code", "dbg-field-name", v.name));
      if (v.isLazy) r.append(pill("lazy WHNF", "amber"));
      const sig = v.shape === "unit" ? "" : `(${v.fields.map(f => f.ty).join(", ")})`;
      r.append(el("code", "dbg-field-val", sig || "unit"));
      list.append(r);
    }
    card.append(list);
    left.append(card);
  }

  // Detect @sentinel_packed aliases in source
  for (const m of source.matchAll(/@sentinel_packed\s+type\s+(\w+)\s*=\s*\{\s*\w+\s*:\s*(\w+)\s*\|([^}]+)\}/g)) {
    const [, aliasName, baseTy, pred] = m;
    const sz = PRIMITIVE_BYTES[baseTy]?.[0] || 8;
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `@sentinel_packed ${aliasName}`), pill(`Option = ${sz} B (saves ${sz} B tag)`, "copy"));
    head.append(el("span", "dbg-meta-right", `${Math.floor(64 / sz)} slots / 64B L1`));
    card.append(head);
    card.append(el("code", "dbg-heap-val", `base ${baseTy} (${sz} B) · niche witness from (${pred.trim()})`));
    left.append(card);
  }

  for (const q of d.quotients) {
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `quotient ${q.name}`), pill(q.mode, modeTone(q.mode)), pill(`modulo ${q.eqFn}`, "ghost"));
    card.append(head);
    card.append(el("code", "dbg-heap-val", `repr ${q.reprType} · @respects [${q.methods.join(", ")}]`));
    left.append(card);
  }

  if (!left.querySelector(".dbg-card")) {
    left.append(el("div", "dbg-card dbg-empty", "Primitive & standard-library layouts (ChunkSeq packs u8/i8/bool @ 1B, u16/i16 @ 2B, u32/i32/f32 @ 4B)."));
  }

  const right = el("div", "dbg-col");
  right.append(el("h4", "dbg-col-title", "Modal Signatures, Projections & Effects"));

  for (const fn of d.functions) {
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `fn ${fn.name}()`));
    if (fn.isFip) head.append(pill("@fip", "copy"));
    if (fn.isRealtime) head.append(pill("@realtime", "amber"));
    if (fn.isGhost) head.append(pill("ghost @0", "ghost"));
    if (fn.isGen) head.append(pill("gen fn", "accent"));
    if (fn.isTest) head.append(pill("@test", "copy"));
    if (fn.eff) head.append(pill(`eff [${fn.eff}]`, "ghost"));
    else head.append(pill("ambient / pure", "copy"));
    head.append(el("span", "dbg-meta-right", `-> ${fn.retType}`));
    card.append(head);
    if (fn.params.length) {
      const list = el("div", "dbg-fields");
      for (const p of fn.params) {
        const r = el("div", "dbg-field-row");
        r.append(el("code", "dbg-field-name", p.name));
        r.append(pill(p.isGhost ? "ghost @0" : p.passMode, p.isGhost ? "ghost" : passTone(p.passMode)));
        const projNote = p.projections ? `.{${p.projections.map(x => `${x.mode} ${x.field}`).join(", ")}} : ` : "";
        r.append(el("code", "dbg-field-val", projNote + (p.ty || "_")));
        list.append(r);
      }
      card.append(list);
    }
    right.append(card);
  }

  for (const ef of d.effects) {
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `effect ${ef.name}`), pill(ef.mode, modeTone(ef.mode)));
    card.append(head);
    card.append(el("code", "dbg-heap-val", ef.alias ? `= ${ef.alias}` : ef.ops.join("; ")));
    right.append(card);
  }

  for (const sg of d.sugars) {
    const card = el("div", "dbg-card");
    const head = el("div", "dbg-card-head");
    head.append(el("code", "dbg-fn-name", `sugar ${sg.name}`), pill(sg.kind + (sg.infixOp ? ` ${sg.infixOp}` : ""), "accent"));
    card.append(head);
    right.append(card);
  }

  grid.append(left, right);
  body.append(grid);
  return body;
}

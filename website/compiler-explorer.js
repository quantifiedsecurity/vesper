// Interactive Vesper Compiler Pipeline, Codex Capability Auditor & Multi-Target SIMD Explorer.

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function pill(text, tone = "neutral") {
  return el("span", `dbg-pill dbg-pill-${tone}`, text);
}

function meta(text) {
  return el("span", "dbg-meta", text);
}

export function hasSimdConstructs(source = "") {
  return /\b(IsaProfile|VVec|VMask|Vec::|Mask::|Isa::supported|Avx2|Avx512|Baseline128|Sve2|Rvv1|tiled\s*\()/.test(source);
}

export function classifyFunctionCapabilities(fn, sourceLines = []) {
  const badges = [];
  const rawLine = sourceLines[(fn.line || 1) - 1] || "";
  const hasExplicitEmptyEff = /\beff\s*\[\s*\]/.test(rawLine);
  const eff = (fn.eff || "").trim();
  const hasAlloc = /\bAlloc\b/.test(eff);
  const hasFailOrCancel = /\b(Fail|Cancel)\b/.test(eff);
  const hasIsa = /\bIsa\[/.test(eff);
  const hasDecreases = /\bdecreases\b/.test(rawLine);

  if (hasExplicitEmptyEff) {
    badges.push({ label: "Zero-Alloc (eff [])", tone: "copy", detail: "Statically forbids global heap growth (E0401)" });
    badges.push({ label: "pure", tone: "neutral", detail: "Empty lexical effect row" });
  } else if (fn.isFip) {
    badges.push({ label: "Zero-alloc (@fip)", tone: "copy", detail: "Reuses consumed Box cells in place (E0401 / E0801)" });
  } else if (fn.isRealtime && !hasAlloc) {
    badges.push({ label: "Zero-alloc (@realtime)", tone: "amber", detail: "Hard-realtime bounded stack and zero heap growth" });
  } else if (hasAlloc) {
    badges.push({ label: "eff [Alloc]", tone: "accent", detail: "Declares global heap growth explicitly" });
  } else {
    badges.push({ label: "ambient alloc", tone: "neutral", detail: "May grow ChunkSeq / Box unless enclosed by a zero-heap boundary" });
  }

  if (hasFailOrCancel) {
    badges.push({ label: "abortable checkpoint", tone: "linear", detail: "Live owned linear obligations forbidden across call (E0402)" });
  }
  if (hasIsa) {
    badges.push({ label: "SIMD Isa-gated", tone: "accent", detail: "Discharged at runtime by Isa::supported[P]()" });
  }
  if (hasDecreases) {
    badges.push({ label: "Lean measure (decreases)", tone: "ghost", detail: "Erased in native code; extracts to Lean 4 termination_by" });
  }
  return badges;
}

export function lowerSimdToTargets(source = "") {
  const lines = source.replace(/\r\n/g, "\n").split("\n");
  const avx2 = [];
  const neon = [];
  const sve2 = [];
  const rvv1 = [];
  const wasm = [];

  const pushAll = (srcLine, a, n, s, r, w) => {
    avx2.push({ pc: avx2.length, srcLine, ...a });
    neon.push({ pc: neon.length, srcLine, ...n });
    sve2.push({ pc: sve2.length, srcLine, ...s });
    rvv1.push({ pc: rvv1.length, srcLine, ...r });
    wasm.push({ pc: wasm.length, srcLine, ...w });
  };

  lines.forEach((raw, idx) => {
    const ln = idx + 1;
    const t = raw.trim();
    if (!t || t.startsWith("//")) return;

    if (t.includes("Isa::supported[")) {
      pushAll(ln,
        { op: "bt", args: "dword ptr [rip + __vesper_cpu_features], 5", comment: "CPUID.07H:EBX.AVX2[bit 5] -> discharge eff [Isa[Avx2]]" },
        { op: "adrp", args: "x8, __vesper_hwcap", comment: "AArch64 Baseline128 ASIMD always present -> fallthrough" },
        { op: "tbz", args: "x8, #HWCAP2_SVE2, .Lfallback", comment: "AT_HWCAP2 SVE2 check -> discharge eff [Isa[Sve2]]" },
        { op: "csrr", args: "t0, vlenb", comment: "RISC-V V-extension VL probe -> discharge eff [Isa[Rvv1]]" },
        { op: "i32.const", args: "1", comment: "Wasm SIMD128 fixed-width 128-bit target capability" },
      );
    } else if (t.includes("active_mask")) {
      pushAll(ln,
        { op: "vpcmpgtb", args: "ymm1, ymm_idx, ymm_lo_hi", comment: "build 32-lane byte predicate mask [lo..hi) in ymm1" },
        { op: "cmhi", args: "v1.16b, v_hi.16b, v_idx.16b", comment: "build 16-lane active byte mask [lo..hi) in v1.16b" },
        { op: "whilelo", args: "p0.b, x_lo, x_hi", comment: "build hardware-VL scalable predicate p0.b for [lo..hi)" },
        { op: "vsetvli", args: "t0, a_rem, e8, m1, ta, ma", comment: "strip-mine VL active lanes & materialize v0 mask" },
        { op: "i8x16.lt_u", args: "(v128.load idx_0_15) (i8x16.splat hi)", comment: "build 16-lane predicate mask in v1" },
      );
    } else if (t.includes("VVec::splat") || t.includes("Vec::splat")) {
      pushAll(ln,
        { op: "vpbroadcastb", args: "ymm0, edi", comment: "splat scalar byte across 32 lanes (256-bit YMM)" },
        { op: "dup", args: "v0.16b, w0", comment: "splat scalar byte across 16 lanes (128-bit NEON)" },
        { op: "dup", args: "z0.b, w0", comment: "splat scalar across all VL scalable SVE2 lanes" },
        { op: "vmv.v.x", args: "v1, a0", comment: "splat scalar across VL scalable RVV lanes" },
        { op: "i8x16.splat", args: "(local.get $seed)", comment: "splat scalar byte across 16 lanes (v128)" },
      );
    } else if (t.includes("load_masked")) {
      pushAll(ln,
        { op: "vmovdqu", args: "ymm2, ymmword ptr [rsi + rdx]", comment: "masked 32-byte vector load (fault-suppressed tail)" },
        { op: "ldr", args: "q2, [x0, x1]", comment: "16-byte aligned/unaligned vector load into v2.16b" },
        { op: "ld1b", args: "{z2.b}, p0/z, [x0, x1]", comment: "predicated zeroing scalable load under p0" },
        { op: "vle8.v", args: "v2, (a0), v0.t", comment: "masked unit-stride scalable RVV load under v0.t" },
        { op: "v128.load", args: "offset=0 (i32.add $ptr $off)", comment: "128-bit linear-memory vector load" },
      );
    }
    if (t.includes("simd_eq") || t.includes("Vec::eq")) {
      pushAll(ln,
        { op: "vpcmpeqb", args: "ymm3, ymm0, ymm2", comment: "lane-wise byte equality -> 0xFF / 0x00 mask" },
        { op: "cmeq", args: "v3.16b, v0.16b, v2.16b", comment: "lane-wise 16-byte equality -> 0xFF / 0x00" },
        { op: "cmpeq", args: "p1.b, p0/z, z0.b, z2.b", comment: "scalable predicated lane equality -> p1.b" },
        { op: "vmseq.vv", args: "v3, v1, v2, v0.t", comment: "masked scalable lane equality -> mask reg v3" },
        { op: "i8x16.eq", args: "$v0 $v2", comment: "16-lane byte equality mask" },
      );
    }
    if (t.includes(".and(") || t.includes("Mask::and")) {
      pushAll(ln,
        { op: "vpand", args: "ymm3, ymm3, ymm1", comment: "intersect comparison hits with active_mask" },
        { op: "and", args: "v3.16b, v3.16b, v1.16b", comment: "mask off inactive tail lanes" },
        { op: "and", args: "p1.b, p0/z, p1.b, p0.b", comment: "intersect scalable SVE2 predicate registers" },
        { op: "vmand.mm", args: "v3, v3, v0", comment: "intersect RVV mask register with active v0" },
        { op: "v128.and", args: "$hits $active", comment: "bitwise AND lane predicate masks" },
      );
    }
    if (t.includes("bit_xor")) {
      pushAll(ln,
        { op: "vpxor", args: "ymm4, ymm0, ymm0", comment: "256-bit lane-wise bitwise XOR" },
        { op: "eor", args: "v4.16b, v0.16b, v0.16b", comment: "128-bit lane-wise bitwise EOR" },
        { op: "eor", args: "z4.d, z0.d, z2.d", comment: "scalable VL-wide bitwise EOR" },
        { op: "vxor.vv", args: "v4, v1, v2", comment: "scalable VL-wide bitwise XOR" },
        { op: "v128.xor", args: "$v0 $v0", comment: "128-bit lane-wise XOR" },
      );
    }
    if (t.includes("reduce_xor")) {
      pushAll(ln,
        { op: "vextracti128", args: "xmm5, ymm4, 1 ; vpxor xmm4, xmm4, xmm5", comment: "tree-fold 32 lanes -> 8-bit XOR reduction" },
        { op: "ext", args: "v5.16b, v4.16b, v4.16b, #8 ; eor v4.8b, v4.8b, v5.8b", comment: "fold 16 lanes -> scalar XOR reduction" },
        { op: "eorv", args: "b4, p0, z4.b", comment: "single-instruction SVE2 horizontal XOR across VL" },
        { op: "vredxor.vs", args: "v5, v4, v_zero", comment: "RVV horizontal XOR reduction across VL" },
        { op: "i8x16.extract_lane_u", args: "0 (v128.xor_tree $v4)", comment: "horizontal 16-lane XOR fold" },
      );
    }
    if (t.includes("count_ones") || t.includes("Mask::count")) {
      pushAll(ln,
        { op: "vpmovmskb", args: "eax, ymm3 ; popcnt eax, eax", comment: "extract 32-bit lane sign mask + hardware POPCNT" },
        { op: "ushr", args: "v3.16b, v3.16b, #7 ; addv b3, v3.16b", comment: "1-bit per true lane -> single-cycle horizontal ADDV" },
        { op: "cntp", args: "x0, p0, p1.b", comment: "count active true predicate bits across hardware VL" },
        { op: "vcpop.m", args: "a0, v3", comment: "count true mask bits across hardware VL" },
        { op: "i8x16.bitmask", args: "$hits -> i32.popcnt", comment: "extract 16-bit lane mask + i32.popcnt" },
      );
    }
    if (t.includes("tiled(16) struct")) {
      pushAll(ln,
        { op: "vmovdqa", args: "ymm0, ymmword ptr [rdi + tile_hot_x]", comment: "contiguous 64B cache-line load of 16 hot AoSoA lanes (0 gather)" },
        { op: "ld1", args: "{v0.2d, v1.2d}, [x0]", comment: "contiguous hot-column tile load (cold label untouched)" },
        { op: "ld1w", args: "{z0.s}, p0/z, [x0]", comment: "scalable SVE2 hot-column tile load (0 gather)" },
        { op: "vle32.v", args: "v0, (a0)", comment: "scalable RVV hot-column tile load (0 gather)" },
        { op: "v128.load", args: "align=64 $tile_hot_x", comment: "contiguous SoA tile load" },
      );
    }
  });

  return { avx2, neon, sve2, rvv1, wasm, hasSimd: avx2.length > 0 };
}

export function simulateSimdKernel({
  profile = "Baseline128",
  needle = 36,
  maskLo = 0,
  maskHi = 6,
  opMode = "eq_count",
  inputBytes = null,
} = {}) {
  const width = profile === "Avx2" ? 32 : 16;
  const data = Array.from({ length: width }, (_, i) => {
    if (inputBytes && i < inputBytes.length) return inputBytes[i] & 0xff;
    return (i % 3 === 0 ? needle : (needle + i * 7) & 0xff);
  });
  const splat = Array.from({ length: width }, () => needle & 0xff);
  const activeMask = Array.from({ length: width }, (_, i) => i >= maskLo && i < Math.min(width, maskHi));

  let outLanes = [];
  let hitMask = [];
  let scalarSummary = "";

  if (opMode === "eq_count") {
    const rawEq = data.map((v, i) => v === splat[i]);
    hitMask = rawEq.map((eq, i) => eq && activeMask[i]);
    outLanes = hitMask.map(b => (b ? 0xff : 0x00));
    const ones = hitMask.filter(Boolean).length;
    scalarSummary = `hits.count_ones() = ${ones} matching active lanes (${activeMask.filter(Boolean).length} active / ${width} hardware lanes)`;
  } else if (opMode === "add_clamp") {
    hitMask = activeMask.slice();
    outLanes = data.map((v, i) => (activeMask[i] ? Math.min(255, v + (needle & 0xff)) : v));
    const sum = outLanes.reduce((a, v, i) => a + (activeMask[i] ? v : 0), 0);
    scalarSummary = `masked saturating add across [${maskLo}..${Math.min(width, maskHi)}) -> active sum = ${sum}`;
  } else {
    hitMask = activeMask.slice();
    outLanes = data.map((v, i) => (activeMask[i] ? (v ^ (needle & 0xff)) : 0));
    const rx = outLanes.reduce((a, v) => a ^ v, 0);
    scalarSummary = `masked bit_xor + reduce_xor() -> 0x${rx.toString(16).padStart(2, "0").toUpperCase()} (${rx})`;
  }

  return {
    profile,
    bits: width * 8,
    width,
    data,
    splat,
    activeMask,
    hitMask,
    outLanes,
    scalarSummary,
  };
}

export function renderInlineCompilerPane({ source, trace, request, onHighlightLine }) {
  const wrap = el("div", "dbg-body ce-inline");
  const lines = source.replace(/\r\n/g, "\n").split("\n");
  const simd = lowerSimdToTargets(source);
  let subMode = simd.hasSimd ? "simd" : "audit";
  let targetArch = "avx2";
  let wasmCache = { expand: null, lean: null, check: null };

  const nav = el("div", "ce-subtabs");
  const content = el("div", "ce-content");

  function draw() {
    nav.replaceChildren();
    const tabs = [
      ["audit", "Capability and heap audit"],
      ...(simd.hasSimd ? [["simd", "SIMD lowering and lanes"]] : []),
      ...(trace?.expansionSites?.length || /\bsugar\b/.test(source) ? [["expand", "Stage-2 sugar expand"]] : []),
      ["lean", "Lean 4 proof model"],
      ["check", "Stage-2 borrow check"],
    ];
    for (const [id, label] of tabs) {
      const b = el("button", `dbg-tab ${subMode === id ? "active" : ""}`, label);
      b.onclick = () => { subMode = id; draw(); };
      nav.append(b);
    }

    content.replaceChildren();

    if (subMode === "audit") {
      const fns = trace?.declarations?.functions || [];
      if (!fns.length) {
        content.append(el("div", "dbg-card dbg-empty", "No function declarations found"));
        return;
      }
      for (const fn of fns) {
        const card = el("div", "dbg-card");
        const head = el("div", "dbg-card-head");
        head.append(el("code", "dbg-fn-name", `fn ${fn.name}(${fn.params.map(p => (p.passMode !== "val" ? p.passMode + " " : "") + p.name).join(", ")}) -> ${fn.retType}`));
        head.append(el("span", "dbg-meta-right", `L${fn.line}`));
        card.append(head);
        const brow = el("div", "ce-badge-row");
        for (const b of classifyFunctionCapabilities(fn, lines)) {
          const p = b.tone === "neutral" ? meta(b.label) : pill(b.label, b.tone);
          p.title = b.detail;
          brow.append(p);
        }
        card.append(brow);
        content.append(card);
      }
      return;
    }

    if (subMode === "simd") {
      const archBar = el("div", "ce-arch-bar");
      archBar.append(el("span", "dbg-subtle", "Target ISA backend:"));
      for (const [k, lbl] of [["avx2", "x86_64 AVX2 (256b)"], ["neon", "AArch64 NEON (128b)"], ["sve2", "Arm SVE2 (scalable VL)"], ["rvv1", "RISC-V RVV 1.0 (scalable VL)"], ["wasm", "Wasm SIMD128"]]) {
        const b = el("button", `dbg-ctrl ${targetArch === k ? "is-selected" : ""}`, lbl);
        b.onclick = () => { targetArch = k; draw(); };
        archBar.append(b);
      }
      content.append(archBar);

      const sim = simulateSimdKernel({ profile: targetArch === "avx2" ? "Avx2" : "Baseline128", needle: 36, maskLo: 0, maskHi: 6, opMode: "eq_count", inputBytes: Array(32).fill(36) });
      const regCard = el("div", "dbg-card");
      const rHead = el("div", "dbg-card-head");
      rHead.append(
        el("span", "dbg-card-title", `${sim.profile} vector register (${sim.bits}-bit \u00b7 ${sim.width} \u00d7 u8 lanes)`),
        pill("0 heap allocs", "copy"),
      );
      rHead.lastChild.classList.add("dbg-push-right");
      regCard.append(rHead);
      const strip = el("div", "ce-lane-grid");
      for (let i = 0; i < sim.width; i++) {
        const cell = el("div", `ce-lane ${sim.hitMask[i] ? "is-active" : "is-masked"}`);
        cell.append(
          el("span", "ce-lane-idx", String(i)),
          el("code", "ce-lane-val", String(sim.data[i])),
          el("span", "ce-lane-bit", sim.activeMask[i] ? "1" : "0"),
        );
        strip.append(cell);
      }
      regCard.append(strip, el("div", "ce-simd-summary", sim.scalarSummary));
      content.append(regCard);

      const asmCard = el("div", "dbg-card");
      asmCard.append(el("div", "dbg-card-title", "Lowered vector instructions (hover to highlight source line)"));
      const asmList = el("div", "ce-asm-list");
      for (const ins of simd[targetArch]) {
        const row = el("div", "ce-asm-row");
        row.append(
          meta(`L${ins.srcLine}`),
          el("code", "ce-asm-op", ins.op),
          el("code", "ce-asm-args", ins.args),
          el("span", "ce-asm-cmt", `// ${ins.comment}`),
        );
        row.onmouseenter = () => onHighlightLine?.(ins.srcLine);
        row.onmouseleave = () => onHighlightLine?.(null);
        asmList.append(row);
      }
      asmCard.append(asmList);
      content.append(asmCard);
      return;
    }

    const modeKey = subMode;
    if (!request) {
      content.append(el("div", "dbg-card dbg-empty", "Stage-2 WebAssembly worker unavailable in static preview"));
      return;
    }
    if (!wasmCache[modeKey]) {
      content.append(el("div", "dbg-card dbg-empty", `Querying self-hosted Stage-2 Vesper compiler (${modeKey})\u2026`));
      request(source, modeKey).then(res => {
        wasmCache[modeKey] = res || { ok: false, output: "No response from compiler worker" };
        draw();
      }).catch(err => {
        wasmCache[modeKey] = { ok: false, output: String(err) };
        draw();
      });
      return;
    }
    const res = wasmCache[modeKey];
    const outCard = el("div", "dbg-card");
    const oHead = el("div", "dbg-card-head");
    oHead.append(
      el("code", "dbg-fn-name", modeKey === "lean" ? "Mechanized Lean 4 extraction" : modeKey === "expand" ? "@vesper/sugar hygiene expansion" : "@vesper/check-diagnostics verdict"),
      pill(res.ok ? "verified" : "diagnostic", res.ok ? "copy" : "amber"),
    );
    outCard.append(oHead);
    const codeBox = el("pre", "ce-code-out");
    codeBox.textContent = (res.output || "").trim() || (res.ok ? "OK" : "Mode unavailable for this snippet");
    outCard.append(codeBox);
    content.append(outCard);
  }

  draw();
  wrap.append(nav, content);
  return wrap;
}

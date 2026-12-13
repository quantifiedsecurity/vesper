//! RISC-V Vector 1.0 backend: stable `asm!`, entered only after the kernel
//! reports the `V` extension in `AT_HWCAP`.
//!
//! Register contract shared by every block here:
//!
//! * Each block enables the extension for its own text only
//!   (`.option push`, `.option arch, +v`, `.option pop`), so the crate
//!   builds for the baseline `riscv64gc` target.
//! * Each block sets `vl`/`vtype` with `vsetvl`. For e8, tail-undisturbed,
//!   mask-undisturbed, all fields except vlmul are zero. This keeps both
//!   masked-load passthrough and the scanner's short final strip intact.
//! * v0 is the predicate. v8 and v16 head disjoint groups even at m8.
//!   All members are declared clobbered. Reductions use a single register.
//! * The checked profile bounds VLMAX to MAX_LANES. Every per-operation
//!   buffer access uses vl = VLMAX bytes or vl / 8 mask bytes. External
//!   loads and stores access only lanes enabled by v0.t.
use super::{BinOp, CmpOp, Lmul, MASK_WORDS, MAX_LANES};
use core::arch::asm;

type Lanes = [u8; MAX_LANES];
type Bits = [u64; MASK_WORDS];

const AT_HWCAP: u64 = 16;
const HWCAP_V: u64 = 1 << (b'V' - b'A');

/// Whether the kernel reports `V` in `AT_HWCAP`, read from
/// `/proc/self/auxv` (which `qemu-riscv64` also provides). Any read or parse
/// failure means "not available".
pub(super) fn detected() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        let Ok(auxv) = std::fs::read("/proc/self/auxv") else {
            return false;
        };
        let (pairs, _) = auxv.as_chunks::<16>();
        for pair in pairs {
            let (key, value) = pair.split_at(8);
            let key = u64::from_le_bytes(key.try_into().unwrap_or([0; 8]));
            let value = u64::from_le_bytes(value.try_into().unwrap_or([0; 8]));
            match key {
                0 => break,
                AT_HWCAP => return value & HWCAP_V != 0,
                _ => {}
            }
        }
        false
    })
}

/// `vlenb`: bytes per vector register.
///
/// # Safety
/// V is available.
pub(super) unsafe fn vector_bytes() -> usize {
    let n: usize;
    // SAFETY: reads a read-only CSR that exists when V is present.
    unsafe {
        asm!(
            ".option push",
            ".option arch, +v",
            "csrr {n}, vlenb",
            ".option pop",
            n = out(reg) n,
            options(nomem, nostack, preserves_flags),
        )
    };
    n
}

// State the register contract once for all group sizes. The calling block
// supplies the already checked profile's lane count, and its vtype.
macro_rules! group {
    ($lmul:expr, $lanes:expr, [$($insn:literal),+], $($operands:tt)*) => {
        asm!(
            ".option push",
            ".option arch, +v",
            "vsetvl zero, {lanes}, {vtype}",
            $($insn,)+
            ".option pop",
            lanes = in(reg) $lanes,
            vtype = in(reg) $lmul as usize,
            $($operands)*
            out("v0") _,
            out("v8") _, out("v9") _, out("v10") _, out("v11") _,
            out("v12") _, out("v13") _, out("v14") _, out("v15") _,
            out("v16") _, out("v17") _, out("v18") _, out("v19") _,
            out("v20") _, out("v21") _, out("v22") _, out("v23") _,
            options(nostack),
        )
    };
}

pub(super) unsafe fn while_lt(lmul: Lmul, n: usize, lanes: usize, bits: &mut Bits) {
    *bits = [0; MASK_WORDS];
    if n == 0 {
        return;
    }
    // Comparing to the last active index keeps even a full 256-lane strip
    // representable at e8. Widening to e16 would require a nonexistent m16.
    const _: () = assert!(MAX_LANES - 1 <= u8::MAX as usize);
    // SAFETY: vsm.v writes lanes / 8 bytes into the zeroed buffer.
    unsafe {
        group!(lmul, lanes, ["vid.v v8", "vmsleu.vx v0, v8, {last}", "vsm.v v0, ({bits})"],
            last = in(reg) n - 1,
            bits = in(reg) bits.as_mut_ptr(),
        )
    };
}

pub(super) unsafe fn splat(lmul: Lmul, value: u8, n: usize, out: &mut Lanes) {
    // SAFETY: writes n bytes of out.
    unsafe {
        group!(lmul, n, ["vmv.v.x v8, {v}", "vse8.v v8, ({out})"],
            v = in(reg) usize::from(value),
            out = in(reg) out.as_mut_ptr(),
        )
    };
}

/// # Safety
/// V is available, and `src + i` is readable for every active lane `i < n`.
pub(super) unsafe fn load_masked(
    lmul: Lmul,
    src: *const u8,
    bits: &Bits,
    passthru: u8,
    n: usize,
    out: &mut Lanes,
) {
    // SAFETY: v0.t restricts reads to the caller's checked lanes.
    unsafe {
        group!(lmul, n, [
            "vlm.v v0, ({bits})",
            "vmv.v.x v8, {pt}",
            "vle8.v v8, ({src}), v0.t",
            "vse8.v v8, ({out})"
        ],
            bits = in(reg) bits.as_ptr(),
            pt = in(reg) usize::from(passthru),
            src = in(reg) src,
            out = in(reg) out.as_mut_ptr(),
        )
    };
}

/// # Safety
/// V is available, and `dst + i` is writable for every active lane `i < n`.
pub(super) unsafe fn store_masked(lmul: Lmul, dst: *mut u8, bits: &Bits, n: usize, data: &Lanes) {
    // SAFETY: v0.t restricts writes to the caller's checked lanes.
    unsafe {
        group!(lmul, n, [
            "vlm.v v0, ({bits})",
            "vle8.v v8, ({data})",
            "vse8.v v8, ({dst}), v0.t"
        ],
            bits = in(reg) bits.as_ptr(),
            data = in(reg) data.as_ptr(),
            dst = in(reg) dst,
        )
    };
}

pub(super) unsafe fn compare(
    lmul: Lmul,
    op: CmpOp,
    n: usize,
    a: &Lanes,
    b: &Lanes,
    bits: &mut Bits,
) {
    *bits = [0; MASK_WORDS];
    macro_rules! cmp {
        ($insn:literal) => {
            // SAFETY: reads n bytes of a and b, writes n / 8 mask bytes.
            unsafe {
                group!(lmul, n, [
                    "vle8.v v8, ({a})", "vle8.v v16, ({b})", $insn, "vsm.v v0, ({bits})"
                ],
                    a = in(reg) a.as_ptr(),
                    b = in(reg) b.as_ptr(),
                    bits = in(reg) bits.as_mut_ptr(),
                )
            }
        };
    }
    match op {
        CmpOp::Eq => cmp!("vmseq.vv v0, v8, v16"),
        CmpOp::LtU => cmp!("vmsltu.vv v0, v8, v16"),
    }
}

pub(super) unsafe fn binary(
    lmul: Lmul,
    op: BinOp,
    n: usize,
    a: &Lanes,
    b: &Lanes,
    out: &mut Lanes,
) {
    macro_rules! bin {
        ($insn:literal) => {
            // SAFETY: reads n bytes of a and b, writes n bytes of out.
            unsafe {
                group!(lmul, n, [
                    "vle8.v v8, ({a})", "vle8.v v16, ({b})", $insn, "vse8.v v8, ({out})"
                ],
                    a = in(reg) a.as_ptr(),
                    b = in(reg) b.as_ptr(),
                    out = in(reg) out.as_mut_ptr(),
                )
            }
        };
    }
    match op {
        BinOp::Xor => bin!("vxor.vv v8, v8, v16"),
        BinOp::And => bin!("vand.vv v8, v8, v16"),
        BinOp::Or => bin!("vor.vv v8, v8, v16"),
        BinOp::Add => bin!("vadd.vv v8, v8, v16"),
    }
}

pub(super) unsafe fn reduce_xor(lmul: Lmul, n: usize, a: &Lanes) -> u8 {
    let r: usize;
    // SAFETY: reads n bytes of a, reduces into a disjoint scalar register.
    unsafe {
        group!(lmul, n, [
            "vle8.v v8, ({a})",
            "vmv.s.x v16, zero",
            "vredxor.vs v16, v8, v16",
            "vmv.x.s {r}, v16"
        ],
            a = in(reg) a.as_ptr(),
            r = lateout(reg) r,
        )
    };
    r as u8
}

/// Whole-buffer delimiter count and XOR in one strip-mined loop. Each strip
/// takes `vl = vsetvl(remaining)`, which may be below `VLMAX` near the end
/// (RVV allows `ceil(avl / 2) <= vl` there); the loop advances by whatever
/// `vl` the hardware chose, and the accumulator uses tail-undisturbed policy
/// so lanes past a short `vl` keep their value.
///
/// # Safety
/// V is available and `ptr..ptr + len` is readable.
pub(super) unsafe fn scan(lmul: Lmul, ptr: *const u8, len: usize, delim: u8) -> (u64, u8) {
    let count: u64;
    let xor: usize;
    // SAFETY: each strip reads `vl <= remaining` bytes from `ptr`.
    unsafe {
        asm!(
            ".option push",
            ".option arch, +v",
            "vsetvl {t}, zero, {vtype}",
            "vmv.v.i v16, 0",
            "li {cnt}, 0",
            "2:",
            "beqz {rem}, 3f",
            "vsetvl {t}, {rem}, {vtype}",
            "vle8.v v8, ({ptr})",
            "vmseq.vx v0, v8, {d}",
            "vcpop.m {c}, v0",
            "add {cnt}, {cnt}, {c}",
            "vxor.vv v16, v16, v8",
            "add {ptr}, {ptr}, {t}",
            "sub {rem}, {rem}, {t}",
            "j 2b",
            "3:",
            "vsetvl {t}, zero, {vtype}",
            "vmv.s.x v24, zero",
            "vredxor.vs v24, v16, v24",
            "vmv.x.s {x}, v24",
            ".option pop",
            vtype = in(reg) lmul as usize,
            ptr = inout(reg) ptr => _,
            rem = inout(reg) len => _,
            d = in(reg) usize::from(delim),
            t = out(reg) _,
            c = out(reg) _,
            cnt = out(reg) count,
            x = lateout(reg) xor,
            out("v0") _,
            out("v8") _, out("v9") _, out("v10") _, out("v11") _,
            out("v12") _, out("v13") _, out("v14") _, out("v15") _,
            out("v16") _, out("v17") _, out("v18") _, out("v19") _,
            out("v20") _, out("v21") _, out("v22") _, out("v23") _,
            out("v24") _,
            options(nostack, readonly),
        )
    };
    (count, xor as u8)
}

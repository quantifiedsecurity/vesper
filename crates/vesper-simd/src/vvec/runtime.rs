//! Native ABI for §14.3 source operations. Reserve MAX_LANES bytes for
//! vectors and MAX_LANES bits for predicates. The thread's actual vector
//! length determines the live prefix.
//! Predicates use the hardware bit order and zero padding.
use super::scalar::{Fold, fold};
use super::{IsaProfile, Lmul, MASK_WORDS, MAX_LANES, VMask, VVec};
use std::cell::Cell;

pub const SYMBOL: &str = "vesper_scalable_u8";
pub const OPCODE_SLOT: usize = 0;
pub const RESULT_SLOT: usize = OPCODE_SLOT + 1;
pub const OPERAND_START: usize = RESULT_SLOT + 1;
pub const OPERANDS: usize = 4;
pub const ARGUMENTS: usize = OPERAND_START + OPERANDS;
pub const MASK_BYTES: usize = MASK_WORDS * size_of::<u64>();

/// ABI shared with the compiler. The first argument selects the operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum Op {
    Probe,
    Active,
    Splat,
    Load,
    Store,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    MaskAnd,
    MaskOr,
    MaskXor,
    MaskNot,
    Count,
    Any,
    All,
    Xor,
    Or,
    And,
    Add,
    Not,
    ReduceXor,
    ReduceAdd,
    ReduceAnd,
    ReduceOr,
    ReduceMin,
    ReduceMax,
    Select,
}

impl Op {
    pub fn result_bytes(self) -> usize {
        match self {
            Self::Probe
            | Self::Store
            | Self::Count
            | Self::Any
            | Self::All
            | Self::ReduceXor
            | Self::ReduceAdd
            | Self::ReduceAnd
            | Self::ReduceOr
            | Self::ReduceMin
            | Self::ReduceMax => 0,
            Self::Active
            | Self::Eq
            | Self::Ne
            | Self::Lt
            | Self::Le
            | Self::Gt
            | Self::Ge
            | Self::MaskAnd
            | Self::MaskOr
            | Self::MaskXor
            | Self::MaskNot => MASK_BYTES,
            _ => MAX_LANES,
        }
    }
}

thread_local! {
    static GROUP: Cell<Lmul> = const { Cell::new(Lmul::M1) };
}

/// Run a complete source kernel with this RVV register group. Scope the
/// choice to one thread and restore it on return or unwind. Unsupported
/// group widths fail the kernel's capability probe.
pub fn with_lmul<T>(group: Lmul, run: impl FnOnce() -> T) -> T {
    struct Restore(Lmul);
    impl Drop for Restore {
        fn drop(&mut self) {
            GROUP.set(self.0);
        }
    }
    let _restore = Restore(GROUP.replace(group));
    run()
}

fn profile() -> Option<impl IsaProfile> {
    #[cfg(target_arch = "aarch64")]
    {
        if !std::arch::is_aarch64_feature_detected!("sve2") {
            return None;
        }
        super::Sve::detect().ok()
    }
    #[cfg(target_arch = "riscv64")]
    {
        super::Rvv::detect_with_lmul(GROUP.get()).ok()
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
    None::<super::Scalar>
}

/// Zero indicates that the process cannot run this profile.
pub fn lanes() -> usize {
    profile().map_or(0, |p| p.lanes())
}

/// # Safety
///
/// Callers supply the word operands of a checked source instruction. Vector
/// and predicate operands point to initialized slots, and aggregate results
/// have a fresh writable slot at `out`. Load/store take a byte address,
/// available length, predicate slot and fill byte or source slot. The
/// available prefix (at most one strip) must be valid for the requested
/// access. No address is required for a zero length.
#[cfg_attr(vesper_simd_export_runtime, unsafe(no_mangle))]
pub unsafe extern "C" fn vesper_scalable_u8(
    op: Op,
    out: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
) -> usize {
    let Some(p) = profile() else {
        // A false probe is a normal dispatch result. Never execute a
        // scalable operation with an invented width on an unsupported CPU.
        if op == Op::Probe {
            return 0;
        }
        std::process::abort();
    };
    // SAFETY: same operands and layout as the public entry.
    unsafe { execute(p, op, out, [a, b, c, d]) }
}

unsafe fn execute<P: IsaProfile>(
    p: P,
    op: Op,
    out: usize,
    [a, b, c, d]: [usize; OPERANDS],
) -> usize {
    let vector = |addr: usize| VVec {
        profile: p,
        // SAFETY: checked aggregate operand, copied before writing the result.
        lanes: unsafe { (addr as *const [u8; MAX_LANES]).read_unaligned() },
    };
    let mask = |addr: usize| VMask {
        profile: p,
        // SAFETY: predicates use the low MASK_WORDS words of an aggregate.
        bits: unsafe { (addr as *const [u64; MASK_WORDS]).read_unaligned() },
    };
    let put = |value: VVec<P>| {
        // SAFETY: all aggregate-producing instructions reserve a fresh slot.
        unsafe { (out as *mut [u8; MAX_LANES]).write_unaligned(value.lanes) };
        out
    };
    let predicate = |value: VMask<P>| {
        // SAFETY: predicate results have a fresh MASK_BYTES slot.
        unsafe { (out as *mut [u64; MASK_WORDS]).write_unaligned(value.words()) };
        out
    };
    match op {
        Op::Probe => p.lanes(),
        Op::Active => predicate(p.active_mask(a, b)),
        Op::Splat => put(VVec::splat(p, a as u8)),
        Op::Load | Op::Store => {
            let n = b.min(p.lanes());
            let active = mask(c).and(p.active_mask(0, n));
            if op == Op::Load {
                let src = if n == 0 {
                    &[]
                } else {
                    // SAFETY: available length is clipped to the source view.
                    unsafe { std::slice::from_raw_parts(a as *const u8, n) }
                };
                put(VVec::load_masked(src, 0, &active, d as u8).expect("clipped load"))
            } else {
                let dst = if n == 0 {
                    &mut []
                } else {
                    // SAFETY: the inout view exclusively owns this strip.
                    unsafe { std::slice::from_raw_parts_mut(a as *mut u8, n) }
                };
                vector(d)
                    .store_masked(dst, 0, &active)
                    .expect("clipped store");
                0
            }
        }
        Op::Eq => predicate(vector(a).simd_eq(&vector(b))),
        Op::Ne => predicate(!vector(a).simd_eq(&vector(b))),
        Op::Lt => predicate(vector(a).simd_lt(&vector(b))),
        Op::Le => predicate(!vector(b).simd_lt(&vector(a))),
        Op::Gt => predicate(vector(b).simd_lt(&vector(a))),
        Op::Ge => predicate(!vector(a).simd_lt(&vector(b))),
        Op::MaskAnd => predicate(mask(a).and(mask(b))),
        Op::MaskOr => predicate(mask(a).or(mask(b))),
        Op::MaskXor => predicate(mask(a).xor(mask(b))),
        Op::MaskNot => predicate(!mask(a)),
        Op::Count => mask(a).count_ones(),
        Op::Any => usize::from(mask(a).any()),
        Op::All => usize::from(mask(a).count_ones() == p.lanes()),
        Op::Xor => put(vector(a).bit_xor(&vector(b))),
        Op::Or => put(vector(a).bit_or(&vector(b))),
        Op::And => put(vector(a).bit_and(&vector(b))),
        Op::Add => put(vector(a).wrapping_add(&vector(b))),
        Op::Not => put(vector(a).bit_xor(&VVec::splat(p, u8::MAX))),
        Op::ReduceXor => usize::from(vector(a).reduce_xor()),
        Op::ReduceAdd => usize::from(fold(Fold::Add, vector(a).as_slice())),
        Op::ReduceAnd => usize::from(fold(Fold::And, vector(a).as_slice())),
        Op::ReduceOr => usize::from(fold(Fold::Or, vector(a).as_slice())),
        Op::ReduceMin => usize::from(fold(Fold::Min, vector(a).as_slice())),
        Op::ReduceMax => usize::from(fold(Fold::Max, vector(a).as_slice())),
        Op::Select => {
            let mut dst = vector(c);
            vector(b)
                .store_masked(&mut dst.lanes, 0, &mask(a))
                .expect("valid mask");
            put(dst)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vvec::{Scalar, WORD_BITS};

    #[test]
    fn register_group_scope_restores_the_previous_choice() {
        assert_eq!(GROUP.get(), Lmul::M1);
        with_lmul(Lmul::M4, || {
            assert_eq!(GROUP.get(), Lmul::M4);
            with_lmul(Lmul::M2, || assert_eq!(GROUP.get(), Lmul::M2));
            assert_eq!(GROUP.get(), Lmul::M4);
        });
        assert_eq!(GROUP.get(), Lmul::M1);
    }

    #[test]
    fn scalable_memory_intersects_sparse_masks_with_the_view() {
        let _guard = crate::port_test_lock();
        const FILL: u8 = 0xee;
        const UNTOUCHED: u8 = 0x55;
        let src: [u8; MAX_LANES] = std::array::from_fn(|i| i as u8);
        for lanes in [1, 48, 65, MAX_LANES] {
            let p = Scalar::new(lanes).unwrap();
            let bits = [0x5555_5555_5555_5555u64; MASK_WORDS];
            let mask = bits.as_ptr() as usize;
            for len in [0, 1, lanes - 1, lanes, MAX_LANES] {
                let mut loaded = [0u8; MAX_LANES];
                let mut dst = [UNTOUCHED; MAX_LANES];
                let input = if len == 0 { 0 } else { src.as_ptr() as usize };
                let output = if len == 0 {
                    0
                } else {
                    dst.as_mut_ptr() as usize
                };
                let slot = loaded.as_mut_ptr() as usize;
                // SAFETY: both buffers cover len bytes, the zero-length case
                // needs no address, and the mask and slot have full ABI size.
                unsafe {
                    execute(p, Op::Load, slot, [input, len, mask, FILL.into()]);
                    execute(p, Op::Store, 0, [output, len, mask, slot]);
                }
                for i in 0..MAX_LANES {
                    let enabled = i < lanes.min(len) && i % 2 == 0;
                    if i < lanes {
                        assert_eq!(loaded[i], if enabled { src[i] } else { FILL });
                    }
                    assert_eq!(dst[i], if enabled { src[i] } else { UNTOUCHED });
                }
            }
        }
    }

    #[test]
    fn scalable_abi_uses_only_live_lanes_and_packed_masks() {
        let _guard = crate::port_test_lock();
        let left: [u8; MAX_LANES] = std::array::from_fn(|i| i as u8);
        let right: [u8; MAX_LANES] = std::array::from_fn(|i| (i ^ (i % 3)) as u8);
        let a = left.as_ptr() as usize;
        let b = right.as_ptr() as usize;
        for n in [1, 16, 48, 63, 64, 65, 128, 255, MAX_LANES] {
            let p = Scalar::new(n).unwrap();
            let mut packed = [0u64; MASK_WORDS];
            let mask = packed.as_mut_ptr() as usize;
            let mut selected = [0u8; MAX_LANES];
            let output = selected.as_mut_ptr() as usize;
            for (op, cmp) in [
                (Op::Eq, u8::eq as fn(&u8, &u8) -> bool),
                (Op::Ne, u8::ne),
                (Op::Lt, u8::lt),
                (Op::Le, u8::le),
                (Op::Gt, u8::gt),
                (Op::Ge, u8::ge),
            ] {
                let mut expected = [0u64; MASK_WORDS];
                let mut count = 0;
                for i in 0..n {
                    if cmp(&left[i], &right[i]) {
                        expected[i / WORD_BITS] |= 1 << (i % WORD_BITS);
                        count += 1;
                    }
                }
                // SAFETY: a and b address complete initialized vector slots.
                // Each result has disjoint writable storage of the ABI size.
                unsafe {
                    assert_eq!(execute(p, op, mask, [a, b, 0, 0]), mask);
                    assert_eq!(execute(p, Op::Count, 0, [mask, 0, 0, 0]), count);
                    assert_eq!(execute(p, Op::Select, output, [mask, a, b, 0]), output);
                }
                assert_eq!(packed, expected, "{op:?}, {n}");
                for i in 0..n {
                    let (x, y) = (left[i], right[i]);
                    assert_eq!(selected[i], if cmp(&x, &y) { x } else { y });
                }
            }
        }
    }
}

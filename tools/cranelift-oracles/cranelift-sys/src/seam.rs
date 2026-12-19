//! The CLIF seam (#2606, bootstrap slice 2a-3 of #1397): a finished
//! function read back as the words of [`crate::clif_words`] and edited by
//! the scripts the Vesper CLIF passes answer with (`@vesper/clif`:
//! native_vectorize, native_cold_outline, native_clif_opt).
//!
//! A builder goes through three states: building (`vcl_builder_new`),
//! finalized (`vcl_builder_finalize`: the function builder is gone and the
//! function stays), defined (`vcl_define_function`, which takes a building
//! or a finalized builder). While it is finalized, `vcl_function_words`
//! reads the function and `vcl_apply_edits` replays a script on it, with
//! the same Cranelift calls the Rust passes make, so Stage 2 runs the
//! passes on its own functions without the Rust compiler.
use crate::{Builder, STATUS_FAILED, STATUS_OK, clif_words, codes, copy_out, slice};
use cranelift_codegen::ir::Function;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// `vcl_function_words` flag: the vectorizer's `simd` header bit.
pub const WORDS_SIMD: u32 = 1;
/// `vcl_function_words` flag: append the shapes section
/// (`clif_words::shapes`, which `merge_tails` reads).
pub const WORDS_SHAPES: u32 = 2;
/// `vcl_function_words`'s `ptr_ty` when there is no pointer type.
const NO_POINTER_TYPE: u32 = 0;

/// A builder's last [`vcl_function_words`] encoding and the `(flags,
/// ptr_ty)` it was made with (`None`: none, or edited since).
#[derive(Default)]
pub struct Words {
    key: Option<(u32, u32)>,
    bytes: Vec<u8>,
}

/// Run `f` on the function of a finalized, error-free builder. Errors and
/// panics poison the builder, as [`crate::with_builder`] does.
fn with_function<T>(
    b: *mut Builder,
    fail: T,
    f: impl FnOnce(&mut Function, &mut Words) -> Result<T, String>,
) -> T {
    with_function_words(b, fail, |func, words, _| f(func, words))
}

fn with_function_words<T>(
    b: *mut Builder,
    fail: T,
    f: impl FnOnce(&mut Function, &mut Words, &mut Words) -> Result<T, String>,
) -> T {
    // SAFETY: the `.vsys` contract: `b` is a live handle from vcl_builder_new.
    let Some(b) = (unsafe { b.as_mut() }) else {
        return fail;
    };
    if b.error.is_some() {
        return fail;
    }
    if let Err(e) = b.unpark() {
        b.error = Some(e);
        return fail;
    }
    let Some(func) = b.func.filter(|_| b.finalized) else {
        b.error = Some("the CLIF seam needs a finalized builder".into());
        return fail;
    };
    // SAFETY: a finalized builder owns its function box and nothing else
    // borrows it (the function builder is gone).
    let func = unsafe { &mut *func.as_ptr() };
    match catch_unwind(AssertUnwindSafe(|| {
        f(func, &mut b.words, &mut b.freshness_words)
    })) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            b.error = Some(e);
            fail
        }
        Err(p) => {
            b.error = Some(crate::panic_message(p));
            fail
        }
    }
}

/// Finalize builder `b` in place (`FunctionBuilder::finalize`) and keep its
/// function for the seam. Returns 0, or 1 with the builder's error set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_finalize(b: *mut Builder) -> u32 {
    // SAFETY: the `.vsys` contract: `b` is a live handle from vcl_builder_new.
    let Some(b) = (unsafe { b.as_mut() }) else {
        return STATUS_FAILED;
    };
    if b.error.is_some() {
        return STATUS_FAILED;
    }
    if b.lent.is_some() {
        b.error = Some("a lent builder stays with its host".into());
        return STATUS_FAILED;
    }
    match b.finalize() {
        Ok(()) => STATUS_OK,
        Err(e) => {
            b.error = Some(e);
            STATUS_FAILED
        }
    }
}

/// The function words of finalized builder `b` (`clif_words::encode_with`)
/// copied from byte `offset` into `out`; returns their full length (0 on
/// an error, which the builder keeps). `flags` holds [`WORDS_SIMD`] and
/// [`WORDS_SHAPES`]; `ptr_ty` is the pointer type's code, or 0 for none.
/// The encoding is kept until the next `vcl_apply_edits` or a call with
/// other `flags` or `ptr_ty`, so a caller can ask for the length and then
/// read it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_function_words(
    b: *mut Builder,
    flags: u32,
    ptr_ty: u32,
    offset: u64,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    with_function(b, 0, |func, words| {
        let key = Some((flags, ptr_ty));
        if words.key != key {
            let ptr = match ptr_ty {
                NO_POINTER_TYPE => None,
                code => Some(codes::ty(code).ok_or_else(|| format!("unknown type {code}"))?),
            };
            // Release the previous encoding before the encoder allocates its scratch.
            *words = Words::default();
            words.bytes = clif_words::encode_with(func, flags & WORDS_SIMD != 0, ptr);
            if flags & WORDS_SHAPES != 0 {
                words.bytes.extend(clif_words::shapes(func));
            }
            words.key = key;
        }
        copy_out(&words.bytes, offset, out, out_len);
        Ok(words.bytes.len() as u64)
    })
}

fn push_word_list(out: &mut Vec<u64>, items: impl IntoIterator<Item = u64>) {
    let start = out.len();
    out.push(0);
    out.extend(items);
    out[start] = (out.len() - start - 1) as u64;
}

/// Encode a finalized function into the `freshness.ves` word table format
/// prefixed by its word count, as little-endian bytes.
fn encode_freshness_words(func: &Function, ctx: u32, park: u32) -> Vec<u8> {
    use cranelift_codegen::ir::{self, InstructionData, Opcode, ValueDef};
    use std::collections::HashMap;

    let park = ir::FuncRef::from_u32(park);
    let dfg = &func.dfg;
    let mut w = vec![u64::from(ctx)];
    let nv = dfg.num_values();
    w.push(nv as u64);
    for i in 0..nv {
        let v = ir::Value::from_u32(i as u32);
        let (def, k) = match dfg.value_def(v) {
            ValueDef::Result(inst, k) => (u64::from(inst.as_u32()) + 1, k as u64),
            _ => (0, 0),
        };
        w.extend([u64::from(dfg.resolve_aliases(v).as_u32()), def, k]);
    }
    w.push(dfg.num_insts() as u64);
    let blocks: Vec<ir::Block> = func.layout.blocks().collect();
    let pos: HashMap<ir::Block, u64> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (*b, i as u64))
        .collect();
    w.push(blocks.len() as u64);
    for b in &blocks {
        push_word_list(
            &mut w,
            dfg.block_params(*b).iter().map(|v| u64::from(v.as_u32())),
        );
        let insts: Vec<ir::Inst> = func.layout.block_insts(*b).collect();
        w.push(insts.len() as u64);
        for inst in insts {
            let data = &dfg.insts[inst];
            let op = data.opcode();
            let memory = matches!(
                op,
                Opcode::Load | Opcode::Store | Opcode::Call | Opcode::CallIndirect
            ) || op.can_load()
                || op.can_store();
            let is_park =
                matches!(data, InstructionData::Call { func_ref, .. } if *func_ref == park);
            let (load, arg, offset) = match *data {
                InstructionData::Load {
                    opcode: Opcode::Load,
                    arg,
                    offset,
                    ..
                } => (
                    true,
                    u64::from(arg.as_u32()),
                    i64::from(i32::from(offset)) as u64,
                ),
                _ => (false, 0, 0),
            };
            let flags = u64::from(memory) | (u64::from(is_park) << 1) | (u64::from(load) << 2);
            w.extend([u64::from(inst.as_u32()), flags, arg, offset]);
            push_word_list(
                &mut w,
                dfg.inst_args(inst).iter().map(|v| u64::from(v.as_u32())),
            );
            push_word_list(
                &mut w,
                dfg.inst_results(inst).iter().map(|v| u64::from(v.as_u32())),
            );
            push_word_list(&mut w, dfg.inst_values(inst).map(|v| u64::from(v.as_u32())));
            let dests = data.branch_destination(&dfg.jump_tables, &dfg.exception_tables);
            w.push(dests.len() as u64);
            for call in dests {
                w.push(pos[&call.block(&dfg.value_lists)]);
                let args: Vec<ir::BlockArg> = call.args(&dfg.value_lists).collect();
                w.push(args.len() as u64);
                for a in args {
                    match a.as_value() {
                        Some(v) => w.extend([0, u64::from(v.as_u32())]),
                        None => w.extend([1, 0]),
                    }
                }
            }
        }
    }
    let mut bytes = Vec::with_capacity((w.len() + 1) * std::mem::size_of::<u64>());
    bytes.extend_from_slice(&(w.len() as u64).to_le_bytes());
    for word in w {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// The `freshness.ves` word table of finalized builder `b` copied from byte
/// `offset` into `out`; returns its full length (0 on an error, which the
/// builder keeps).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_freshness_words(
    b: *mut Builder,
    ctx: u32,
    park: u32,
    offset: u64,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    with_function_words(b, 0, |func, _, freshness_words| {
        let key = Some((ctx, park));
        if freshness_words.key != key {
            *freshness_words = Words::default();
            freshness_words.bytes = encode_freshness_words(func, ctx, park);
            freshness_words.key = key;
        }
        copy_out(&freshness_words.bytes, offset, out, out_len);
        Ok(freshness_words.bytes.len() as u64)
    })
}

/// Replay the edit script `edits` (`clif_words::apply`) on the function of
/// finalized builder `b`. Returns 0, or 1 with the builder's error set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_apply_edits(b: *mut Builder, edits: *const u64, len: usize) -> u32 {
    // SAFETY: the `.vsys` CSlice contract.
    let edits = unsafe { slice(edits, len) };
    let status = with_function_words(b, STATUS_FAILED, |func, words, freshness_words| {
        // Optimized builders can stay parked until every definition is lowered.
        *words = Words::default();
        *freshness_words = Words::default();
        clif_words::apply(func, edits)?;
        Ok(STATUS_OK)
    });
    // Optimized builders wait, parked, until every definition is lowered.
    if status == STATUS_OK {
        Builder::note_edited(b);
    }
    status
}

/// Rust hosts: a copy of finalized builder `b`'s function (`None` for a
/// null, building or poisoned builder), for comparing the seam with
/// `clif_words` called directly.
///
/// # Safety
/// `b` is null or a live handle.
pub unsafe fn finalized_function(b: *const Builder) -> Option<Function> {
    // SAFETY: the caller's contract.
    let b = unsafe { b.as_ref() }?;
    if let Some(bytes) = &b.parked {
        let raw = lz4_flex::block::decompress_size_prepended(bytes).ok()?;
        return postcard::from_bytes(&raw).ok();
    }
    let func = b.func.filter(|_| b.finalized && b.error.is_none())?;
    // SAFETY: a finalized builder owns its function and nothing borrows it.
    Some(unsafe { func.as_ref() }.clone())
}

/// The cold outliner's key for the helpers' verifier errors (the Rust
/// pass names them after the parent's key, which the shim does not know).
const OUTLINE_KEY: &str = "outlined";

/// Replay the cold outliner's script `edits` (`E_OUTLINE`/`E_SKIP` ops,
/// [`crate::clif_outline::apply_outline`]) on finalized builder `b`: each
/// helper is declared in `m` as an anonymous function, in order, and the
/// parent's region becomes its stub. Returns how many helpers there are (0
/// leaves the function unchanged), or `INVALID` with the builder's error
/// set. Take the helpers with `vcl_take_cold_helper` before `b` is defined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_outline_cold(
    b: *mut Builder,
    m: *mut crate::Module,
    edits: *const u64,
    len: usize,
) -> u32 {
    // SAFETY: the `.vsys` CSlice contract.
    let edits = unsafe { slice(edits, len) };
    // SAFETY: the `.vsys` contract: a live module handle or null.
    let Some(m) = (unsafe { m.as_mut() }) else {
        return crate::INVALID;
    };
    let mut helpers = Vec::new();
    let n = with_function(b, crate::INVALID, |func, words| {
        *words = Words::default();
        let made = crate::clif_outline::apply_outline(m.get_mut(), OUTLINE_KEY, func, edits)?;
        for (id, key, helper) in made {
            helpers.push((crate::func_index(m, id), key, helper));
        }
        Ok(helpers.len() as u32)
    });
    // SAFETY: as above; `with_function` has returned.
    if let Some(b) = unsafe { b.as_mut() } {
        b.cold.extend(helpers);
    }
    n
}

/// The next cold helper of builder `b` as a finalized builder of its own
/// (null when none is left); `vcl_cold_helper_func` names the function to
/// define it as.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_take_cold_helper(b: *mut Builder) -> *mut Builder {
    // SAFETY: the `.vsys` contract: a live handle or null.
    let Some(b) = (unsafe { b.as_mut() }) else {
        return std::ptr::null_mut();
    };
    match b.cold.pop_front() {
        Some((func, _, helper)) => Box::into_raw(Builder::finalized(helper, func)),
        None => std::ptr::null_mut(),
    }
}

/// The module function index a cold helper builder defines (`INVALID` for
/// any other builder).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_cold_helper_func(b: *const Builder) -> u32 {
    // SAFETY: the `.vsys` contract: a live handle or null.
    unsafe { b.as_ref() }
        .and_then(|b| b.cold_func)
        .unwrap_or(crate::INVALID)
}

#[cfg(not(target_family = "wasm"))]
type ProgressObserver = extern "C" fn(u64);

#[cfg(not(target_family = "wasm"))]
thread_local! {
    static PROGRESS_OBSERVER: std::cell::Cell<(Option<ProgressObserver>, u64)> =
        const { std::cell::Cell::new((None, 0)) };
}

/// Set a same-thread observer for completed function definitions, resetting
/// the count. A null callback removes the observer.
#[cfg(not(target_family = "wasm"))]
#[unsafe(no_mangle)]
pub extern "C" fn vcl_set_progress_observer(observer: Option<ProgressObserver>) {
    PROGRESS_OBSERVER.set((observer, 0));
}

/// Define `func` in `m` from builder `b` (as `vcl_define_function`), then
/// each cold helper `vcl_outline_cold` left on `b`, in outline order, as
/// src/native.rs does: the object bytes depend on that order, and a Vesper
/// caller cannot hold a list of linear helper builders. Returns 0, or 1
/// with the module's error set (helpers not yet defined are dropped).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_define_with_cold_helpers(
    m: *mut crate::Module,
    func: u32,
    b: *mut Builder,
) -> u32 {
    // SAFETY: the `.vsys` contract: a live handle or null.
    let cold = unsafe { b.as_mut() }
        .map(|b| std::mem::take(&mut b.cold))
        .unwrap_or_default();
    // SAFETY: as above; `b` is consumed here.
    if unsafe { crate::vcl_define_function(m, func, b) } != STATUS_OK {
        return STATUS_FAILED;
    }
    // The kept CLIF text of `src/native.rs`'s `emit_clif_text`: a blank line
    // ends each function, and each helper has a `; <key>` line of its own
    // (the parent's header is the caller's, who knows its key).
    // SAFETY: as above; a live module handle or null.
    let keep = unsafe { m.as_ref() }.is_some_and(|m| m.keep_clif);
    if keep {
        // SAFETY: as above.
        if let Some(m) = unsafe { m.as_mut() } {
            m.clif.push('\n');
        }
    }
    for (helper_func, key, helper) in cold {
        let helper = Box::into_raw(Builder::finalized(helper, helper_func));
        if keep {
            // SAFETY: as above.
            if let Some(m) = unsafe { m.as_mut() } {
                m.clif.push_str(&format!("; {key}\n"));
            }
        }
        // SAFETY: `helper` is a fresh owned handle.
        if unsafe { crate::vcl_define_function(m, helper_func, helper) } != STATUS_OK {
            return STATUS_FAILED;
        }
        if keep {
            // SAFETY: as above.
            if let Some(m) = unsafe { m.as_mut() } {
                m.clif.push('\n');
            }
        }
    }
    #[cfg(not(target_family = "wasm"))]
    if let (Some(observer), completed) = PROGRESS_OBSERVER.get() {
        let completed = completed + 1;
        PROGRESS_OBSERVER.set((Some(observer), completed));
        observer(completed);
    }
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_builders_release_the_cached_wire_bytes() {
        let mut builder = Builder::finalized(Function::new(), 0);
        let script = [clif_words::E_END];
        let encoding_len = |builder: &mut Builder| {
            // SAFETY: the finalized builder is live. A zero-length output queries the length.
            unsafe {
                vcl_function_words(
                    builder,
                    WORDS_SIMD,
                    NO_POINTER_TYPE,
                    0,
                    std::ptr::null_mut(),
                    0,
                )
            }
        };
        let n = encoding_len(&mut builder);
        assert!(n > 0);
        assert_eq!(builder.words.bytes.len() as u64, n);
        // SAFETY: the edit script and builder are live for the call.
        assert_eq!(
            unsafe { vcl_apply_edits(&mut *builder, script.as_ptr(), script.len()) },
            STATUS_OK
        );
        assert_eq!(builder.words.bytes.capacity(), 0);
        assert_eq!(builder.words.key, None);
        assert_eq!(encoding_len(&mut builder), n);
    }
}

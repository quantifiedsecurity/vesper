//! Canonical VFQI invocation bytes; slot boundaries/categories are observable.
use crate::quote_record::{Error, Writer, kind};
use crate::wire::MAGIC_BYTES;
use vesper_loom_sandbox::quote_transport as q;
pub const KEY_SCHEMA_VERSION: u32 = 1;
pub const PROFILE: &str = "vesper:forge-quote@0.1.0/expr-quotation/1";
const MAGIC: &[u8; MAGIC_BYTES] = b"VFQI";
/// Work charged per invocation byte before encoding.
const WORK_PER_INVOCATION_BYTE: usize = 3;
/// Macro kind tags.
const PROC_MACRO_TAG: u8 = 0;
const DERIVE_MACRO_TAG: u8 = 1;
/// Slot category tags.
const EXPR_CATEGORY_TAG: u8 = 0;
pub fn canonical_invocation(inv: &q::Invocation, limits: q::Limits) -> Result<Vec<u8>, Error> {
    limits.check_invocation(inv)?;
    let len = q::invocation_size(inv)?;
    if len > limits.max_invocation_bytes {
        return Err(q::Error::Budget(q::Resource::Invocation).into());
    }
    if len
        .checked_mul(WORK_PER_INVOCATION_BYTE)
        .is_none_or(|n| n > limits.max_work)
    {
        return Err(q::Error::Budget(q::Resource::Work).into());
    }
    let mut w = Writer::new(len)?;
    w.bytes(MAGIC);
    w.u32(KEY_SCHEMA_VERSION);
    w.u8(match inv.kind {
        q::MacroKind::ProcMacro => PROC_MACRO_TAG,
        q::MacroKind::DeriveMacro => DERIVE_MACRO_TAG,
    });
    w.count(inv.slots.len())?;
    w.count(inv.args.len())?;
    w.string(&inv.entry)?;
    for a in &inv.args {
        w.string(a)?;
    }
    for slot in &inv.slots {
        w.u8(match slot.category {
            q::Category::Expr => EXPR_CATEGORY_TAG,
        });
        w.count(slot.tokens.len())?;
        for token in &slot.tokens {
            let (k, d) = kind(token.kind);
            w.u8(k);
            w.u8(d);
            w.span(token.reported_span);
            w.string(&token.text)?;
        }
    }
    debug_assert_eq!(len, w.0.len());
    Ok(w.0)
}

//! Canonical VFQI invocation bytes; slot boundaries/categories are observable.
use crate::quote_record::{Error, kind};
use vesper_loom_sandbox::quote_transport as q;
pub const KEY_SCHEMA_VERSION: u32 = 1;
pub const PROFILE: &str = "vesper:forge-quote@0.1.0/expr-quotation/1";
/// Macro kind tags.
const PROC_MACRO_TAG: u8 = 0;
const DERIVE_MACRO_TAG: u8 = 1;
/// Slot category tags.
const EXPR_CATEGORY_TAG: u8 = 0;
const BUDGET_OK: u8 = 0;
const BUDGET_ERR_INVOCATION: u8 = 1;

pub fn canonical_invocation(inv: &q::Invocation, limits: q::Limits) -> Result<Vec<u8>, Error> {
    limits.check_invocation(inv)?;
    let len = q::invocation_size(inv)?;
    match crate::ported::binding::forge_quote_invocation_budget_ok(
        len as u64,
        limits.max_invocation_bytes as u64,
        limits.max_work as u64,
    ) {
        BUDGET_OK => {}
        BUDGET_ERR_INVOCATION => return Err(q::Error::Budget(q::Resource::Invocation).into()),
        _ => return Err(q::Error::Budget(q::Resource::Work).into()),
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
    buf.resize(len, 0);
    let kind_tag = match inv.kind {
        q::MacroKind::ProcMacro => PROC_MACRO_TAG,
        q::MacroKind::DeriveMacro => DERIVE_MACRO_TAG,
    };
    let mut at = crate::ported::binding::forge_vfqi_write_header(
        kind_tag,
        inv.slots.len() as u64,
        inv.args.len() as u64,
        &mut buf,
    );
    if at == 0 {
        return Err(Error::Length);
    }
    at = crate::ported::binding::forge_vfqi_write_string(&inv.entry, at, &mut buf);
    if at == 0 {
        return Err(Error::Length);
    }
    for a in &inv.args {
        at = crate::ported::binding::forge_vfqi_write_string(a, at, &mut buf);
        if at == 0 {
            return Err(Error::Length);
        }
    }
    for slot in &inv.slots {
        let cat = match slot.category {
            q::Category::Expr => EXPR_CATEGORY_TAG,
        };
        at = crate::ported::binding::forge_vfqi_write_slot_header(
            cat,
            slot.tokens.len() as u64,
            at,
            &mut buf,
        );
        if at == 0 {
            return Err(Error::Length);
        }
        for token in &slot.tokens {
            let (k, d) = kind(token.kind);
            let (has_span, span_file, span_start, span_end) = match token.reported_span {
                Some(s) => (
                    true,
                    u64::from(s.file),
                    u64::from(s.start),
                    u64::from(s.end),
                ),
                None => (false, 0, 0, 0),
            };
            at = crate::ported::binding::forge_vfqi_write_token(
                k,
                d,
                has_span,
                span_file,
                span_start,
                span_end,
                &token.text,
                at,
                &mut buf,
            );
            if at == 0 {
                return Err(Error::Length);
            }
        }
    }
    debug_assert_eq!(len, at as usize);
    Ok(buf)
}

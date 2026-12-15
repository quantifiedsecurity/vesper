#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

use crate::WireLayout;
use crate::sys::CLayoutMismatch;

const STATUS_OK: u64 = 0;
const STATUS_MALFORMED: u64 = 1;
const STATUS_MISMATCHES: u64 = 2;

const MISMATCH_SIZE: u64 = 1;
const MISMATCH_ALIGN: u64 = 2;
const MISMATCH_MISSING_FIELD: u64 = 3;
const MISMATCH_FIELD_OFFSET: u64 = 4;
const MISMATCH_FIELD_SIZE: u64 = 5;

const MISMATCH_HEADER_WORDS: usize = 2;
const MISMATCH_RECORD_WORDS: usize = 4;

pub(crate) fn c_ident(s: &str) -> bool {
    binding::ffi_c_ident(s.as_bytes())
}

pub(crate) fn header_valid(s: &str) -> bool {
    binding::ffi_header_valid(s.as_bytes())
}

pub(crate) fn check_c_layout(
    layout: &WireLayout,
    fields: &[(String, usize, usize)],
    output: &str,
) -> Result<(), Vec<CLayoutMismatch>> {
    let mut wire_names = Vec::new();
    let mut wire_meta = Vec::with_capacity(fields.len() * 3);
    for (path, offset, size) in fields {
        wire_names.extend_from_slice(path.as_bytes());
        wire_meta.push(path.len() as u64);
        wire_meta.push(*offset as u64);
        wire_meta.push(*size as u64);
    }
    let words = binding::ffi_check_c_layout(
        output.as_bytes(),
        &wire_names,
        &wire_meta,
        layout.size() as u64,
        layout.alignment() as u64,
    );
    match words.first().copied() {
        Some(STATUS_OK) => Ok(()),
        Some(STATUS_MALFORMED) => {
            let line = words.get(1).copied().unwrap_or(0) as usize;
            Err(vec![CLayoutMismatch::Malformed { line }])
        }
        Some(STATUS_MISMATCHES) => {
            let count = words.get(1).copied().unwrap_or(0) as usize;
            let mut problems = Vec::with_capacity(count);
            for i in 0..count {
                let base = MISMATCH_HEADER_WORDS + i * MISMATCH_RECORD_WORDS;
                let kind = words.get(base).copied().unwrap_or(0);
                let idx = words.get(base + 1).copied().unwrap_or(0) as usize;
                let wire = words.get(base + 2).copied().unwrap_or(0) as usize;
                let c = words.get(base + 3).copied().unwrap_or(0) as usize;
                match kind {
                    MISMATCH_SIZE => problems.push(CLayoutMismatch::Size { wire, c }),
                    MISMATCH_ALIGN => problems.push(CLayoutMismatch::Alignment { wire, c }),
                    MISMATCH_MISSING_FIELD => {
                        let field = fields.get(idx).map(|f| f.0.clone()).unwrap_or_default();
                        problems.push(CLayoutMismatch::MissingField { field });
                    }
                    MISMATCH_FIELD_OFFSET => {
                        let field = fields.get(idx).map(|f| f.0.clone()).unwrap_or_default();
                        problems.push(CLayoutMismatch::FieldOffset { field, wire, c });
                    }
                    MISMATCH_FIELD_SIZE => {
                        let field = fields.get(idx).map(|f| f.0.clone()).unwrap_or_default();
                        problems.push(CLayoutMismatch::FieldSize { field, wire, c });
                    }
                    _ => {}
                }
            }
            Err(problems)
        }
        _ => Err(vec![CLayoutMismatch::Malformed { line: 0 }]),
    }
}

pub(crate) fn blake3(bytes: &[u8]) -> [u8; blake3::OUT_LEN] {
    let digest = binding::ffi_blake3(bytes);
    let mut out = [0u8; blake3::OUT_LEN];
    out.copy_from_slice(&digest);
    out
}

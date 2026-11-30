use crate::{Error, ErrorKind, JsonString, add};

/// A direct JSON key matcher for at most seven printable ASCII bytes.
/// Private constants prevent callers from supplying inconsistent masks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SwarFieldMatcher {
    pub(crate) field_idx: u16,
    pub(crate) word: u64,
    pub(crate) mask: u64,
    pub(crate) len: u8,
}
impl SwarFieldMatcher {
    pub fn compile_key(field_idx: u16, key: &str) -> Option<Self> {
        crate::port::matcher_compile(field_idx, key)
    }
    pub const fn field_idx(self) -> u16 {
        self.field_idx
    }
    pub const fn key_len(self) -> usize {
        self.len as usize
    }
    /// Checks bytes immediately *after* an opening quote, including the closing
    /// quote. A short slice is safe and returns false; no padded over-read.
    /// This is lexical dispatch only; JSON syntax must be validated separately.
    pub fn matches_window(self, window: &[u8]) -> bool {
        crate::port::matcher_window(self, window)
    }
    /// Semantic dispatch for a validated key, with an allocation-free fallback
    /// for escaped-equivalent spellings such as `"id"` and `"\\u0069d"`.
    pub fn matches_key(self, key: JsonString<'_>) -> bool {
        crate::port::matcher_key(self, key.raw_content())
    }
    pub const fn matches_u64_window(self, word: u64) -> bool {
        word & self.mask == self.word
    }
}

/// Scalar reference kernel. Carry is boolean: a backslash at byte 63 escapes
/// byte zero of the next block. A bit marks any escaped byte, including a
/// backslash. This deliberately makes no SIMD or throughput claim.
pub fn compute_escaped_mask_64(backslashes: u64, carry_in: bool) -> (u64, bool) {
    crate::port::escaped_mask(backslashes, carry_in)
}

/// Checked schema ceilings. `Bounded(n)` is a total encoded-size ceiling.
/// `Dynamic { static_ceiling }` bounds only the statically bounded contribution
/// after excluding dynamic payloads. It gives neither an upper nor a lower
/// bound on total size: bounded fields may encode shorter than their ceilings.
/// Object callers start at `Bounded(2)` for the opening and closing braces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JsonSizeBound {
    Bounded(usize),
    Dynamic { static_ceiling: usize },
}
impl JsonSizeBound {
    pub const U8: Self = Self::Bounded(3);
    pub const U32: Self = Self::Bounded(10);
    pub const U64: Self = Self::Bounded(20);
    pub const I64: Self = Self::Bounded(20);
    /// Finite binary64 host encoding ceiling; nonfinite values still reject.
    pub const F64: Self = Self::Bounded(512);
    pub const BOOL: Self = Self::Bounded(5);
    /// Conservative quoted-string ceiling for at most `max_utf8_bytes` input
    /// bytes. Each control byte may need six output bytes (`\\u00xx`).
    pub fn string(max_utf8_bytes: usize) -> Result<Self, Error> {
        crate::port::bound_string(max_utf8_bytes)
    }
    /// `key_escaped_len` excludes the quotes. Arithmetic never wraps.
    pub fn combine_field(
        self,
        key_escaped_len: usize,
        field: Self,
        first: bool,
    ) -> Result<Self, Error> {
        crate::port::bound_field(self, key_escaped_len, field, first)
    }
    pub(crate) fn parts(self) -> (usize, bool) {
        match self {
            Self::Bounded(n) => (n, false),
            Self::Dynamic { static_ceiling } => (static_ceiling, true),
        }
    }
}

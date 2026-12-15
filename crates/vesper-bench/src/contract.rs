//! Bounded parser for the documented literal `@bench` contract fields.
//!
//! This parses one complete attribute, not arbitrary Vesper source. It does
//! not attach contracts to declarations, obtain measurement evidence, or make
//! any gate decision. Unsupported keys and expressions fail closed.

/// Exact nonnegative decimal: `coefficient / 10^scale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decimal {
    pub coefficient: u64,
    pub scale: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BenchContract {
    pub zero_alloc: Option<bool>,
    pub expect_vectorized: Option<bool>,
    pub max_instructions_per_byte: Option<Decimal>,
    pub stabilizer_pages: Option<u64>,
    pub max_l1d_misses_per_op: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    AttributeTooLong,
    AttributeSyntax,
    UnknownField,
    DuplicateField,
    NumberOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ErrorKind,
    pub offset: usize,
}

/// Parse one complete attribute of at most 4096 bytes. ASCII whitespace is
/// accepted; comments, expressions and undocumented options are not.
pub fn parse_attribute(source: &str) -> Result<BenchContract, ParseError> {
    crate::port::parse_attribute(source.as_bytes()).map(crate::port::contract)
}

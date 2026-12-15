//! legacy_codec 0.8: the Rust half of the vesper migrate worked example.
//! `parse` and `stats` are safe and are executed by the shadow tests; this
//! root module holds the C-ABI shim and items that the lifter must refuse.

pub mod parse;
pub mod stats;

use parse::{HEADER_LEN, ParseError, parse_batch_header};
use stats::DecoderStats;

/// C-ABI entry point used by existing C callers.
/// vesper-migrate: raw_bytes in len raw_len
/// vesper-migrate: out_crc inout
///
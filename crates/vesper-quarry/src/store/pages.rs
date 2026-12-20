//! Page formats of the table store. Every page is 16 KiB and starts with the
//! 32-byte §24.2 header of [`crate::page`] (page LSN, page id, CRC32C, slot
//! count, free-space offset, kind, level, flags, right sibling).
//!
//! | Kind | Page | Body |
//! | --- | --- | --- |
//! | 16 | meta (page 0) | catalog, table roots, row-id counters, last commit timestamp, page count |
//! | 17 | free-space map (page 1) | bitmap, bit `p` set when page `p` is free |
//! | 18 | B+Tree internal node | fixed child (`u32`) and key (16-byte) arrays |
//! | 19 | B+Tree PAX leaf | row versions column by column (see [`LeafLayout`]) |
//!
//! Keys are row versions `(row id, !commit_ts)`: all versions of a row are
//! adjacent, newest first. Every decoder validates untrusted bytes fully and
//! returns `Corrupt`, never panics.
use super::error::{corrupt, limit, StoreResult};
#[cfg(test)]
use crate::page::{page_crc32c, HDR_FREE_SPACE, HDR_KIND, HDR_LEVEL, HDR_RIGHT_SIBLING};
use crate::page::{
    HDR_CHECKSUM, HDR_FLAGS, HDR_LSN, HDR_PAGE_ID, HDR_SLOT_COUNT, HEADER_SIZE, PAGE_SIZE,
};
use crate::{ColumnDef, ScalarType, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;
use std::ops::Range;

pub(crate) const KIND_META: u8 = 16;
pub(crate) const KIND_FSM: u8 = 17;
pub(crate) const KIND_INTERNAL: u8 = 18;
pub(crate) const KIND_LEAF: u8 = 19;
/// The kind of a page that was never used (all zero).
#[cfg(test)]
const KIND_UNUSED: u8 = 0;
pub(crate) const META_PAGE: u64 = 0;
pub(crate) const FSM_PAGE: u64 = 1;
/// Pages every store has: the meta page and the free-space map.
pub(crate) const FIXED_PAGES: u64 = 2;
const BYTE_BITS: usize = u8::BITS as usize;
/// Pages the free-space map can describe.
pub(crate) const FSM_CAPACITY: u64 = ((PAGE_SIZE - HEADER_SIZE) * BYTE_BITS) as u64;

/// Header bytes excluded from logged diffs and page images: the page LSN
/// and the checksum.
pub(crate) const LSN_BYTES: Range<usize> = HDR_LSN..HDR_PAGE_ID;
pub(crate) const CHECKSUM_BYTES: Range<usize> = HDR_CHECKSUM..HDR_SLOT_COUNT;

pub(crate) type Page = [u8; PAGE_SIZE];
pub(crate) fn new_page() -> Box<Page> {
    Box::new([0u8; PAGE_SIZE])
}

pub(crate) fn rd16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
#[cfg(test)]
pub(crate) fn rd32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + size_of::<u32>()].try_into().expect("4"))
}
pub(crate) fn rd64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + size_of::<u64>()].try_into().expect("8"))
}
#[cfg(test)]
pub(crate) fn wr16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + size_of::<u16>()].copy_from_slice(&v.to_le_bytes());
}
#[cfg(test)]
pub(crate) fn wr32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + size_of::<u32>()].copy_from_slice(&v.to_le_bytes());
}
#[cfg(test)]
pub(crate) fn wr64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + size_of::<u64>()].copy_from_slice(&v.to_le_bytes());
}

pub(crate) fn page_lsn(b: &[u8]) -> u64 {
    crate::port::binding::store_pages_lsn(b)
}
#[cfg(test)]
pub(crate) fn page_lsn_reference(b: &[u8]) -> u64 {
    rd64(b, HDR_LSN)
}
pub(crate) fn set_page_lsn(b: &mut [u8], lsn: u64) {
    crate::port::binding::store_pages_set_lsn(b, lsn);
}
#[cfg(test)]
pub(crate) fn set_page_lsn_reference(b: &mut [u8], lsn: u64) {
    wr64(b, HDR_LSN, lsn);
}
#[cfg(test)]
pub(crate) fn page_id(b: &[u8]) -> u64 {
    rd64(b, HDR_PAGE_ID)
}
pub(crate) fn kind(b: &[u8]) -> u8 {
    crate::port::binding::store_pages_kind(b) as u8
}
#[cfg(test)]
pub(crate) fn kind_reference(b: &[u8]) -> u8 {
    b[HDR_KIND]
}
pub(crate) fn level(b: &[u8]) -> u8 {
    crate::port::binding::store_pages_level(b) as u8
}
#[cfg(test)]
pub(crate) fn level_reference(b: &[u8]) -> u8 {
    b[HDR_LEVEL]
}
/// Right sibling of a leaf (0: none). Internal nodes keep the field zero.
pub(crate) fn sibling(b: &[u8]) -> u64 {
    crate::port::binding::store_pages_sibling(b)
}
#[cfg(test)]
pub(crate) fn sibling_reference(b: &[u8]) -> u64 {
    u64::from(rd32(b, HDR_RIGHT_SIBLING))
}
pub(crate) fn set_sibling(b: &mut [u8], id: u64) {
    crate::port::binding::store_pages_set_sibling(b, id);
}
#[cfg(test)]
pub(crate) fn set_sibling_reference(b: &mut [u8], id: u64) {
    wr32(b, HDR_RIGHT_SIBLING, id as u32);
}
pub(crate) fn count(b: &[u8]) -> usize {
    crate::port::binding::page_slot_count(b) as usize
}
#[cfg(test)]
pub(crate) fn count_reference(b: &[u8]) -> usize {
    rd16(b, HDR_SLOT_COUNT) as usize
}
#[cfg(test)]
fn set_count(b: &mut [u8], n: usize) {
    wr16(b, HDR_SLOT_COUNT, n as u16);
}
fn free_offset(b: &[u8]) -> usize {
    crate::port::binding::store_pages_free_offset(b) as usize
}
#[cfg(test)]
fn free_offset_reference(b: &[u8]) -> usize {
    rd16(b, HDR_FREE_SPACE) as usize
}
#[cfg(test)]
fn set_free_offset(b: &mut [u8], v: usize) {
    wr16(b, HDR_FREE_SPACE, v as u16);
}
fn heap_start(b: &[u8]) -> usize {
    free_offset(b)
}
/// Zeroes the page and writes id, kind and level.
pub(crate) fn format(b: &mut [u8], id: u64, kind: u8, level: u8) {
    crate::port::binding::store_pages_format(b, id, u64::from(kind), u64::from(level));
}

#[cfg(test)]
pub(crate) fn format_reference(b: &mut [u8], id: u64, kind: u8, level: u8) {
    b.fill(0);
    wr64(b, HDR_PAGE_ID, id);
    b[HDR_KIND] = kind;
    b[HDR_LEVEL] = level;
}
/// Writes the checksum field (done only when a page goes to the device).
pub(crate) fn seal(b: &mut Page) {
    crate::port::binding::store_pages_seal(b);
}
#[cfg(test)]
pub(crate) fn seal_reference(b: &mut Page) {
    let crc = page_crc32c(b).expect("page size");
    wr32(b, HDR_CHECKSUM, crc);
}
/// Byte ranges excluded from logged diffs: page LSN and checksum.
#[cfg(test)]
pub(crate) fn diff_skips(at: usize) -> bool {
    LSN_BYTES.contains(&at) || CHECKSUM_BYTES.contains(&at)
}

/// Validates a page read from the device: checksum, id and structure.
pub(crate) fn check_disk(b: &Page, id: u64) -> StoreResult<()> {
    let mut detail = [0u64; 1];
    let route = crate::port::binding::store_pages_check_disk_route(b, id, &mut detail);
    dispatch_structure_route(b, id, route, detail[0])
}
#[cfg(test)]
pub(crate) fn check_disk_reference(b: &Page, id: u64) -> StoreResult<()> {
    let crc = page_crc32c(b).expect("page size");
    if crc != rd32(b, HDR_CHECKSUM) {
        return Err(corrupt(format!("page {id} failed its checksum")));
    }
    check_structure(b, id)
}
const STRUCT_ROUTE_META: u64 = 0;
const STRUCT_ROUTE_FSM: u64 = 1;
const STRUCT_ROUTE_INTERNAL: u64 = 2;
const STRUCT_ROUTE_LEAF: u64 = 3;
const STRUCT_ROUTE_UNUSED: u64 = 4;
const STRUCT_ROUTE_BAD_ID: u64 = 5;
const STRUCT_ROUTE_BAD_CHECKSUM: u64 = 7;

fn dispatch_structure_route(b: &Page, id: u64, route: u64, detail: u64) -> StoreResult<()> {
    match route {
        STRUCT_ROUTE_META => Meta::decode(b).map(drop),
        STRUCT_ROUTE_FSM => decode_fsm(b).map(drop),
        STRUCT_ROUTE_INTERNAL => check_internal(b),
        STRUCT_ROUTE_LEAF => leaf_decode(b).map(drop),
        STRUCT_ROUTE_UNUSED => Ok(()),
        STRUCT_ROUTE_BAD_ID => Err(corrupt(format!("page {id} holds page id {detail}"))),
        STRUCT_ROUTE_BAD_CHECKSUM => Err(corrupt(format!("page {id} failed its checksum"))),
        _ => Err(corrupt(format!("page {id} has unexpected kind {detail}"))),
    }
}

/// Structural validation independent of the checksum (also applied to
/// logged page images and after every redo).
pub(crate) fn check_structure(b: &Page, id: u64) -> StoreResult<()> {
    let mut detail = [0u64; 1];
    let route = crate::port::binding::page_structure_route(b, id, &mut detail);
    dispatch_structure_route(b, id, route, detail[0])
}

// ---- meta page -----------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TableMeta {
    pub id: u32,
    pub root: u64,
    pub next_rowid: u64,
    pub columns: Vec<ColumnDef>,
}
/// A secondary index over one column of a table: a B+Tree keyed by
/// `(order-preserving value prefix, row id)` whose leaves hold the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IndexMeta {
    pub id: u32,
    pub table: String,
    pub column: usize,
    pub root: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Meta {
    pub last_ts: u64,
    pub page_count: u64,
    pub catalog_revision: u64,
    /// Next id for a table or an index (one id space).
    pub next_table_id: u32,
    pub tables: BTreeMap<String, TableMeta>,
    pub indexes: BTreeMap<String, IndexMeta>,
}
#[cfg(test)]
const META_MAGIC: &[u8; 8] = b"QRYSTORE";
/// Format 2 adds leaf right-sibling links and secondary indexes; format 1
/// stores (no links) are rejected.
#[cfg(test)]
const META_FORMAT: u32 = 2;
// The meta body: its u32 length, then the body, after the page header.
#[cfg(test)]
const META_LEN_AT: usize = HEADER_SIZE;
#[cfg(test)]
const META_BODY_AT: usize = META_LEN_AT + size_of::<u32>();
/// Initial capacity of an encoded meta body.
#[cfg(test)]
const META_BODY_CAPACITY: usize = 256;

// Column type tags of the meta page and of leaves.
#[cfg(test)]
const TAG_U64: u8 = 1;
#[cfg(test)]
const TAG_I64: u8 = 2;
#[cfg(test)]
const TAG_F64: u8 = 3;
#[cfg(test)]
const TAG_BOOL: u8 = 4;
#[cfg(test)]
const TAG_TEXT: u8 = 5;
#[cfg(test)]
const TAG_BYTES: u8 = 6;

const SCALAR_U64: u64 = 0;
const SCALAR_I64: u64 = 1;
const SCALAR_F64: u64 = 2;
const SCALAR_BOOL: u64 = 3;
const SCALAR_TEXT: u64 = 4;
const SCALAR_BYTES: u64 = 5;

const TYPE_TAG_U64: u64 = 1;
const TYPE_TAG_I64: u64 = 2;
const TYPE_TAG_F64: u64 = 3;
const TYPE_TAG_BOOL: u64 = 4;
const TYPE_TAG_TEXT: u64 = 5;
const TYPE_TAG_BYTES: u64 = 6;

pub(crate) fn type_tag(t: ScalarType) -> u8 {
    let code = match t {
        ScalarType::U64 => SCALAR_U64,
        ScalarType::I64 => SCALAR_I64,
        ScalarType::F64 => SCALAR_F64,
        ScalarType::Bool => SCALAR_BOOL,
        ScalarType::Text => SCALAR_TEXT,
        ScalarType::Bytes => SCALAR_BYTES,
    };
    crate::port::binding::store_pages_type_tag(code) as u8
}
pub(crate) fn tag_type(t: u8) -> Option<ScalarType> {
    Some(
        match crate::port::binding::store_pages_tag_type(u64::from(t)) {
            TYPE_TAG_U64 => ScalarType::U64,
            TYPE_TAG_I64 => ScalarType::I64,
            TYPE_TAG_F64 => ScalarType::F64,
            TYPE_TAG_BOOL => ScalarType::Bool,
            TYPE_TAG_TEXT => ScalarType::Text,
            TYPE_TAG_BYTES => ScalarType::Bytes,
            _ => return None,
        },
    )
}
#[cfg(test)]
pub(crate) fn type_tag_reference(t: ScalarType) -> u8 {
    match t {
        ScalarType::U64 => TAG_U64,
        ScalarType::I64 => TAG_I64,
        ScalarType::F64 => TAG_F64,
        ScalarType::Bool => TAG_BOOL,
        ScalarType::Text => TAG_TEXT,
        ScalarType::Bytes => TAG_BYTES,
    }
}
#[cfg(test)]
pub(crate) fn tag_type_reference(t: u8) -> Option<ScalarType> {
    Some(match t {
        TAG_U64 => ScalarType::U64,
        TAG_I64 => ScalarType::I64,
        TAG_F64 => ScalarType::F64,
        TAG_BOOL => ScalarType::Bool,
        TAG_TEXT => ScalarType::Text,
        TAG_BYTES => ScalarType::Bytes,
        _ => return None,
    })
}

const META_HDR_LEN: usize = 7;
const META_HDR_LAST_TS: usize = 0;
const META_HDR_PAGE_COUNT: usize = 1;
const META_HDR_CATALOG_REV: usize = 2;
const META_HDR_NEXT_TABLE_ID: usize = 3;
const META_HDR_NTABLES: usize = 4;
const META_HDR_NCOLS: usize = 5;
const META_HDR_NINDEXES: usize = 6;

const META_TABLE_STRIDE: usize = 7;
const META_TABLE_NAME_OFF: usize = 0;
const META_TABLE_NAME_LEN: usize = 1;
const META_TABLE_ID: usize = 2;
const META_TABLE_ROOT: usize = 3;
const META_TABLE_NEXT_ROWID: usize = 4;
const META_TABLE_COL_START: usize = 5;
const META_TABLE_NCOLS: usize = 6;

const META_COL_STRIDE: usize = 4;
const META_COL_NAME_OFF: usize = 0;
const META_COL_NAME_LEN: usize = 1;
const META_COL_TYPE_TAG: usize = 2;
const META_COL_NULLABLE: usize = 3;

const META_INDEX_STRIDE: usize = 7;
const META_INDEX_NAME_OFF: usize = 0;
const META_INDEX_NAME_LEN: usize = 1;
const META_INDEX_ID: usize = 2;
const META_INDEX_TNAME_OFF: usize = 3;
const META_INDEX_TNAME_LEN: usize = 4;
const META_INDEX_COLUMN: usize = 5;
const META_INDEX_ROOT: usize = 6;

const META_STACK_TABLES: usize = 16;
const META_STACK_COLS: usize = 64;
const META_STACK_INDEXES: usize = 16;

const META_STATUS_OK: u64 = 0;
const META_STATUS_GROW: u64 = 14;
const META_ERRORS: [&str; 13] = [
    "meta page kind",
    "meta page length",
    "meta page overrun",
    "meta page magic or format",
    "meta name is not a normalized identifier",
    "meta column type",
    "meta nullability",
    "duplicate meta column",
    "meta table entry",
    "duplicate meta table",
    "meta index entry",
    "duplicate meta index",
    "meta page trailer",
];

fn meta_slice_str(b: &[u8], off: u64, len: u64) -> String {
    let start = off as usize;
    let end = start + len as usize;
    // Validated as ASCII normalized identifier by `@vesper/quarry::meta`.
    std::str::from_utf8(&b[start..end])
        .expect("validated ASCII identifier")
        .to_string()
}

impl Meta {
    pub fn new() -> Self {
        Self {
            last_ts: 0,
            page_count: FIXED_PAGES,
            catalog_revision: 0,
            next_table_id: 1,
            tables: BTreeMap::new(),
            indexes: BTreeMap::new(),
        }
    }
    /// Writes the meta body into `b` (already formatted as the meta page).
    pub fn encode(&self, b: &mut [u8]) -> StoreResult<()> {
        const META_ENC_TBL_STRIDE: usize = 6;
        const META_ENC_IX_STRIDE: usize = 7;

        let hdr = [
            self.last_ts,
            self.page_count,
            self.catalog_revision,
            u64::from(self.next_table_id),
            self.tables.len() as u64,
            self.indexes.len() as u64,
        ];
        const META_STACK_NAMES: usize = 512;
        const META_ENC_COL_STRIDE: usize = 4;
        let total_cols: usize = self.tables.values().map(|t| t.columns.len()).sum();
        let total_names: usize = self
            .tables
            .iter()
            .map(|(n, t)| n.len() + t.columns.iter().map(|c| c.name.len()).sum::<usize>())
            .sum::<usize>()
            + self
                .indexes
                .iter()
                .map(|(n, ix)| n.len() + ix.table.len())
                .sum::<usize>();
        let mut s_tables = [0u64; META_STACK_TABLES * META_ENC_TBL_STRIDE];
        let mut h_tables = Vec::new();
        let tables: &mut [u64] = if self.tables.len() <= META_STACK_TABLES {
            &mut s_tables[..self.tables.len() * META_ENC_TBL_STRIDE]
        } else {
            h_tables.resize(self.tables.len() * META_ENC_TBL_STRIDE, 0);
            &mut h_tables
        };
        let mut s_cols = [0u64; META_STACK_COLS * META_ENC_COL_STRIDE];
        let mut h_cols = Vec::new();
        let cols: &mut [u64] = if total_cols <= META_STACK_COLS {
            &mut s_cols[..total_cols * META_ENC_COL_STRIDE]
        } else {
            h_cols.resize(total_cols * META_ENC_COL_STRIDE, 0);
            &mut h_cols
        };
        let mut s_indexes = [0u64; META_STACK_INDEXES * META_ENC_IX_STRIDE];
        let mut h_indexes = Vec::new();
        let indexes: &mut [u64] = if self.indexes.len() <= META_STACK_INDEXES {
            &mut s_indexes[..self.indexes.len() * META_ENC_IX_STRIDE]
        } else {
            h_indexes.resize(self.indexes.len() * META_ENC_IX_STRIDE, 0);
            &mut h_indexes
        };
        let mut s_names = [0u8; META_STACK_NAMES];
        let mut h_names = Vec::new();
        let names: &mut [u8] = if total_names <= META_STACK_NAMES {
            &mut s_names[..total_names]
        } else {
            h_names.resize(total_names, 0);
            &mut h_names
        };
        let mut noff_cur = 0usize;
        let mut ci = 0usize;
        for (ti, (name, t)) in self.tables.iter().enumerate() {
            let noff = noff_cur as u64;
            names[noff_cur..noff_cur + name.len()].copy_from_slice(name.as_bytes());
            noff_cur += name.len();
            let tb = ti * META_ENC_TBL_STRIDE;
            tables[tb] = noff;
            tables[tb + 1] = name.len() as u64;
            tables[tb + 2] = u64::from(t.id);
            tables[tb + 3] = t.root;
            tables[tb + 4] = t.next_rowid;
            tables[tb + 5] = t.columns.len() as u64;
            for c in &t.columns {
                let coff = noff_cur as u64;
                names[noff_cur..noff_cur + c.name.len()].copy_from_slice(c.name.as_bytes());
                noff_cur += c.name.len();
                let cb = ci * META_ENC_COL_STRIDE;
                cols[cb] = coff;
                cols[cb + 1] = c.name.len() as u64;
                cols[cb + 2] = u64::from(type_tag(c.ty));
                cols[cb + 3] = u64::from(c.nullable);
                ci += 1;
            }
        }
        for (ii, (name, ix)) in self.indexes.iter().enumerate() {
            let noff = noff_cur as u64;
            names[noff_cur..noff_cur + name.len()].copy_from_slice(name.as_bytes());
            noff_cur += name.len();
            let toff = noff_cur as u64;
            names[noff_cur..noff_cur + ix.table.len()].copy_from_slice(ix.table.as_bytes());
            noff_cur += ix.table.len();
            let ib = ii * META_ENC_IX_STRIDE;
            indexes[ib] = noff;
            indexes[ib + 1] = name.len() as u64;
            indexes[ib + 2] = u64::from(ix.id);
            indexes[ib + 3] = toff;
            indexes[ib + 4] = ix.table.len() as u64;
            indexes[ib + 5] = ix.column as u64;
            indexes[ib + 6] = ix.root;
        }
        if crate::port::binding::meta_encode(b, &hdr, tables, cols, indexes, names) != 0 {
            return Err(limit("catalog does not fit the meta page"));
        }
        Ok(())
    }
    pub fn decode(b: &[u8]) -> StoreResult<Self> {
        let mut hdr = [0u64; META_HDR_LEN];
        let mut s_tables = [0u64; META_STACK_TABLES * META_TABLE_STRIDE];
        let mut s_cols = [0u64; META_STACK_COLS * META_COL_STRIDE];
        let mut s_indexes = [0u64; META_STACK_INDEXES * META_INDEX_STRIDE];

        let mut h_tables = Vec::new();
        let mut h_cols = Vec::new();
        let mut h_indexes = Vec::new();

        let status = loop {
            let tables_buf: &mut [u64] = if h_tables.is_empty() {
                &mut s_tables
            } else {
                &mut h_tables
            };
            let cols_buf: &mut [u64] = if h_cols.is_empty() {
                &mut s_cols
            } else {
                &mut h_cols
            };
            let indexes_buf: &mut [u64] = if h_indexes.is_empty() {
                &mut s_indexes
            } else {
                &mut h_indexes
            };
            let st =
                crate::port::binding::meta_decode(b, &mut hdr, tables_buf, cols_buf, indexes_buf);
            if st != META_STATUS_GROW {
                break st;
            }
            let need_t = (hdr[META_HDR_NTABLES] as usize) * META_TABLE_STRIDE;
            if need_t > tables_buf.len() {
                h_tables.resize(need_t, 0);
            }
            let need_c = (hdr[META_HDR_NCOLS] as usize) * META_COL_STRIDE;
            if need_c > cols_buf.len() {
                h_cols.resize(need_c, 0);
            }
            let need_i = (hdr[META_HDR_NINDEXES] as usize) * META_INDEX_STRIDE;
            if need_i > indexes_buf.len() {
                h_indexes.resize(need_i, 0);
            }
        };

        if status != META_STATUS_OK {
            let msg = META_ERRORS
                .get((status as usize).saturating_sub(1))
                .copied()
                .unwrap_or("meta page corrupt");
            return Err(corrupt(msg));
        }

        let tables_buf: &[u64] = if h_tables.is_empty() {
            &s_tables
        } else {
            &h_tables
        };
        let cols_buf: &[u64] = if h_cols.is_empty() { &s_cols } else { &h_cols };
        let indexes_buf: &[u64] = if h_indexes.is_empty() {
            &s_indexes
        } else {
            &h_indexes
        };

        let ntables = hdr[META_HDR_NTABLES] as usize;
        let mut tables = BTreeMap::new();
        for ti in 0..ntables {
            let tb = ti * META_TABLE_STRIDE;
            let name = meta_slice_str(
                b,
                tables_buf[tb + META_TABLE_NAME_OFF],
                tables_buf[tb + META_TABLE_NAME_LEN],
            );
            let col_start = tables_buf[tb + META_TABLE_COL_START] as usize;
            let ncols = tables_buf[tb + META_TABLE_NCOLS] as usize;
            let mut columns = Vec::with_capacity(ncols);
            for ci in 0..ncols {
                let cb = (col_start + ci) * META_COL_STRIDE;
                let cname = meta_slice_str(
                    b,
                    cols_buf[cb + META_COL_NAME_OFF],
                    cols_buf[cb + META_COL_NAME_LEN],
                );
                let ty = tag_type(cols_buf[cb + META_COL_TYPE_TAG] as u8)
                    .expect("validated column type");
                let nullable = cols_buf[cb + META_COL_NULLABLE] != 0;
                columns.push(ColumnDef {
                    name: cname,
                    ty,
                    nullable,
                });
            }
            tables.insert(
                name,
                TableMeta {
                    id: tables_buf[tb + META_TABLE_ID] as u32,
                    root: tables_buf[tb + META_TABLE_ROOT],
                    next_rowid: tables_buf[tb + META_TABLE_NEXT_ROWID],
                    columns,
                },
            );
        }

        let nindexes = hdr[META_HDR_NINDEXES] as usize;
        let mut indexes = BTreeMap::new();
        for ii in 0..nindexes {
            let ib = ii * META_INDEX_STRIDE;
            let name = meta_slice_str(
                b,
                indexes_buf[ib + META_INDEX_NAME_OFF],
                indexes_buf[ib + META_INDEX_NAME_LEN],
            );
            let table = meta_slice_str(
                b,
                indexes_buf[ib + META_INDEX_TNAME_OFF],
                indexes_buf[ib + META_INDEX_TNAME_LEN],
            );
            indexes.insert(
                name,
                IndexMeta {
                    id: indexes_buf[ib + META_INDEX_ID] as u32,
                    table,
                    column: indexes_buf[ib + META_INDEX_COLUMN] as usize,
                    root: indexes_buf[ib + META_INDEX_ROOT],
                },
            );
        }

        Ok(Self {
            last_ts: hdr[META_HDR_LAST_TS],
            page_count: hdr[META_HDR_PAGE_COUNT],
            catalog_revision: hdr[META_HDR_CATALOG_REV],
            next_table_id: hdr[META_HDR_NEXT_TABLE_ID] as u32,
            tables,
            indexes,
        })
    }
}

// ---- free-space map ------------------------------------------------------

const FSM_STACK_PAGES: usize = 256;
const FSM_STATUS_OK: u64 = 0;
const FSM_STATUS_KIND: u64 = 1;
const FSM_STATUS_FIXED: u64 = 2;
const FSM_STATUS_GROW: u64 = 3;

pub(crate) fn encode_fsm(b: &mut [u8], free: &BTreeSet<u64>) {
    let mut stack = [0u64; FSM_STACK_PAGES];
    if free.len() <= FSM_STACK_PAGES {
        for (slot, &p) in stack.iter_mut().zip(free.iter()) {
            *slot = p;
        }
        crate::port::binding::fsm_encode(b, &stack[..free.len()]);
    } else {
        let pages: Vec<u64> = free.iter().copied().collect();
        crate::port::binding::fsm_encode(b, &pages);
    }
}
pub(crate) fn decode_fsm(b: &[u8]) -> StoreResult<BTreeSet<u64>> {
    let mut stack = [0u64; FSM_STACK_PAGES];
    let mut heap = Vec::new();
    let mut count = [0u64; 1];
    let st = crate::port::binding::fsm_decode(b, &mut stack, &mut count);
    let pages: &[u64] = match st {
        FSM_STATUS_OK => &stack[..count[0] as usize],
        FSM_STATUS_GROW => {
            heap.resize(count[0] as usize, 0);
            let st2 = crate::port::binding::fsm_decode(b, &mut heap, &mut count);
            if st2 != FSM_STATUS_OK {
                return Err(corrupt("free-space map"));
            }
            &heap[..count[0] as usize]
        }
        FSM_STATUS_KIND => return Err(corrupt("free-space map kind")),
        FSM_STATUS_FIXED => return Err(corrupt("free-space map frees a fixed page")),
        _ => return Err(corrupt("free-space map")),
    };
    Ok(pages.iter().copied().collect())
}

// ---- keys and entries ----------------------------------------------------

/// An encoded key: the row id, then the inverted timestamp (u64 each).
const KEY_BYTES: usize = 2 * size_of::<u64>();
#[cfg(test)]
const KEY_INV_TS_AT: usize = size_of::<u64>();

/// A row-version key: `(row id, !commit_ts)`, so a row's newest version
/// sorts first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Key {
    pub rowid: u64,
    pub inv_ts: u64,
}
impl Key {
    pub fn version(rowid: u64, ts: u64) -> Self {
        Self { rowid, inv_ts: !ts }
    }
    pub fn ts(self) -> u64 {
        !self.inv_ts
    }
    pub const MIN: Key = Key {
        rowid: 0,
        inv_ts: 0,
    };
    pub const MAX: Key = Key {
        rowid: u64::MAX,
        inv_ts: u64::MAX,
    };
    #[cfg(test)]
    fn read(b: &[u8], at: usize) -> Self {
        Self {
            rowid: rd64(b, at),
            inv_ts: rd64(b, at + KEY_INV_TS_AT),
        }
    }
    #[cfg(test)]
    fn write(self, b: &mut [u8], at: usize) {
        wr64(b, at, self.rowid);
        wr64(b, at + KEY_INV_TS_AT, self.inv_ts);
    }
}
/// One row version in a leaf. A tombstone (a committed delete) has no values.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub key: Key,
    pub tomb: bool,
    pub values: Vec<Value>,
}

// ---- internal nodes ------------------------------------------------------

/// Hard capacity of an internal node in keys (children = keys + 1).
pub(crate) const INTERNAL_CAP: usize =
    (PAGE_SIZE - HEADER_SIZE - CHILD_BYTES) / (KEY_BYTES + CHILD_BYTES);
/// A child page id (u32).
const CHILD_BYTES: usize = size_of::<u32>();
#[cfg(test)]
const CHILD_OFF: usize = HEADER_SIZE;
#[cfg(test)]
const KEY_OFF: usize = CHILD_OFF + CHILD_BYTES * (INTERNAL_CAP + 1);

pub(crate) fn child(b: &[u8], i: usize) -> u64 {
    crate::port::binding::internal_child(b, i as u64)
}
#[cfg(test)]
pub(crate) fn child_reference(b: &[u8], i: usize) -> u64 {
    u64::from(rd32(b, CHILD_OFF + CHILD_BYTES * i))
}
pub(crate) fn internal_key(b: &[u8], i: usize) -> Key {
    let mut out = [0u64; 2];
    crate::port::binding::internal_key(b, i as u64, &mut out);
    Key {
        rowid: out[0],
        inv_ts: out[1],
    }
}
#[cfg(test)]
pub(crate) fn internal_key_reference(b: &[u8], i: usize) -> Key {
    Key::read(b, KEY_OFF + KEY_BYTES * i)
}
/// Child index whose subtree holds `key`: the number of separators <= key.
pub(crate) fn route(b: &[u8], key: Key) -> usize {
    crate::port::binding::internal_route(b, key.rowid, key.inv_ts) as usize
}
pub(crate) fn internal_build(b: &mut [u8], id: u64, lvl: u8, children: &[u64], keys: &[Key]) {
    debug_assert_eq!(children.len(), keys.len() + 1);
    const KEY_WORDS: usize = 2;
    const STACK_KEYS: usize = 32;
    let needed = keys.len() * KEY_WORDS;
    let mut stack_words = [0u64; STACK_KEYS * KEY_WORDS];
    let mut heap_words = Vec::new();
    let key_words: &mut [u64] = if keys.len() <= STACK_KEYS {
        &mut stack_words[..needed]
    } else {
        heap_words.resize(needed, 0);
        &mut heap_words
    };
    for (i, &k) in keys.iter().enumerate() {
        let base = i * KEY_WORDS;
        key_words[base] = k.rowid;
        key_words[base + 1] = k.inv_ts;
    }
    crate::port::binding::internal_build(b, id, u64::from(lvl), children, key_words);
}
/// Replaces separator `i` (the caller keeps the key order).
pub(crate) fn internal_set_key(b: &mut [u8], i: usize, key: Key) {
    debug_assert!(i < count(b));
    crate::port::binding::internal_set_key(b, i as u64, key.rowid, key.inv_ts);
}
pub(crate) fn internal_parts(b: &[u8]) -> (Vec<u64>, Vec<Key>) {
    let words = crate::port::binding::internal_parts(b);
    let n = words[0] as usize;
    let nc = n + 1;
    let children = words[1..1 + nc].to_vec();
    let keys = words[1 + nc..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Key {
            rowid: pair[0],
            inv_ts: pair[1],
        })
        .collect();
    (children, keys)
}

#[cfg(test)]
fn internal_parts_reference(b: &[u8]) -> (Vec<u64>, Vec<Key>) {
    let n = count(b);
    (
        (0..=n).map(|i| child(b, i)).collect(),
        (0..n).map(|i| internal_key(b, i)).collect(),
    )
}
/// Inserts separator `key` at `pos` with `right` as child `pos + 1`.
pub(crate) fn internal_insert(b: &mut [u8], pos: usize, key: Key, right: u64) {
    crate::port::binding::internal_insert(b, pos as u64, key.rowid, key.inv_ts, right);
}
/// Removes child `i` and one adjacent separator (requires at least one key).
pub(crate) fn internal_remove(b: &mut [u8], i: usize) {
    crate::port::binding::internal_remove(b, i as u64);
}
// `internal_check` codes (0 is a valid node; any other code is bad padding).
const INTERNAL_BAD_HEADER: u64 = 1;
const INTERNAL_KEY_ORDER: u64 = 2;
const INTERNAL_FIXED_CHILD: u64 = 3;
fn check_internal(b: &[u8]) -> StoreResult<()> {
    match crate::port::binding::internal_check(b) {
        0 => Ok(()),
        INTERNAL_BAD_HEADER => Err(corrupt("internal node header")),
        INTERNAL_KEY_ORDER => Err(corrupt("internal keys out of order")),
        INTERNAL_FIXED_CHILD => Err(corrupt("internal child names a fixed page")),
        _ => Err(corrupt("internal node padding")),
    }
}

// ---- PAX leaves ----------------------------------------------------------

/// Column kind of a PAX minipage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Store {
    Fixed(usize),
    Var,
}
fn store_of(t: ScalarType) -> Store {
    match t {
        ScalarType::U64 | ScalarType::I64 | ScalarType::F64 => Store::Fixed(size_of::<u64>()),
        ScalarType::Bool => Store::Fixed(size_of::<bool>()),
        ScalarType::Text | ScalarType::Bytes => Store::Var,
    }
}

/// Byte layout of a PAX leaf with physical capacity `c` (header `flags`):
///
/// ```text
/// 32        ncols: u16, then one type tag per column
/// dir       c × u16: physical slots in key order (first `slot_count` used)
/// used      ceil(c/8): occupied physical slots
/// keys      c × 16: (row id, !ts)
/// tomb      c × 1: 1 for a delete version
/// per column: nulls ceil(c/8), then c × width (fixed) or c × (u16 off, u16 len)
/// heap      [free_space_offset, 16384): variable-width values, growing down
/// ```
///
/// Each column is one contiguous minipage, so a scan reads a column of a
/// page as one slice (Ailamaki et al.'s PAX layout).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeafLayout {
    pub c: usize,
    pub types: Vec<ScalarType>,
    dir: usize,
    used: usize,
    keys: usize,
    tomb: usize,
    cols: Vec<(usize, usize, Store)>,
    pub end: usize,
}
// PAX leaf layout (see [`LeafLayout`]): the column count, then its type
// tags, sit right after the page header; the physical capacity lives in
// the header's flags field.
#[cfg(test)]
const LEAF_NCOLS_AT: usize = HEADER_SIZE;
#[cfg(test)]
const LEAF_TYPES_AT: usize = LEAF_NCOLS_AT + size_of::<u16>();
const LEAF_CAPACITY_AT: usize = HDR_FLAGS;
/// Leaves are the tree's level 0.
pub(crate) const LEAF_LEVEL: u8 = 0;
/// A directory entry: one u16 physical slot.
#[cfg(test)]
const DIR_ENTRY_BYTES: usize = size_of::<u16>();
/// A tombstone flag: one byte per slot.
#[cfg(test)]
const TOMB_BYTES: usize = 1;
/// A variable-width cell: u16 heap offset and u16 length.
const VAR_CELL_BYTES: usize = 2 * size_of::<u16>();
/// Slots a rebuilt leaf gets beyond one and a half times its entries.
#[cfg(test)]
const LEAF_BUILD_SPARE: usize = 4;

#[cfg(test)]
fn bitmap(c: usize) -> usize {
    c.div_ceil(BYTE_BITS)
}

const LAYOUT_DIR_OFF: usize = 0;
const LAYOUT_USED_OFF: usize = 1;
const LAYOUT_KEYS_OFF: usize = 2;
const LAYOUT_TOMB_OFF: usize = 3;
const LAYOUT_END_OFF: usize = 4;
const LAYOUT_COLS_OFF: usize = 5;
const LAYOUT_COL_PAIR: usize = 2;
const LAYOUT_MAX_WORDS: usize = LAYOUT_COLS_OFF + LEAF_MAX_COLS * LAYOUT_COL_PAIR;

pub(crate) fn leaf_layout(types: &[ScalarType], c: usize) -> LeafLayout {
    let n = types.len();
    let mut tags_stack = [0u8; LEAF_MAX_COLS];
    let mut words_stack = [0u64; LAYOUT_MAX_WORDS];
    let mut tags_heap = Vec::new();
    let mut words_heap = Vec::new();
    let (tags, words) = if n <= LEAF_MAX_COLS {
        (
            &mut tags_stack[..n],
            &mut words_stack[..LAYOUT_COLS_OFF + n * LAYOUT_COL_PAIR],
        )
    } else {
        tags_heap.resize(n, 0);
        words_heap.resize(LAYOUT_COLS_OFF + n * LAYOUT_COL_PAIR, 0);
        (tags_heap.as_mut_slice(), words_heap.as_mut_slice())
    };
    for (slot, &t) in tags.iter_mut().zip(types.iter()) {
        *slot = type_tag(t);
    }
    crate::port::binding::leaf_layout(tags, c as u64, words);
    let mut cols = Vec::with_capacity(n);
    for (i, &t) in types.iter().enumerate() {
        let base = LAYOUT_COLS_OFF + i * LAYOUT_COL_PAIR;
        cols.push((words[base] as usize, words[base + 1] as usize, store_of(t)));
    }
    LeafLayout {
        c,
        types: types.to_vec(),
        dir: words[LAYOUT_DIR_OFF] as usize,
        used: words[LAYOUT_USED_OFF] as usize,
        keys: words[LAYOUT_KEYS_OFF] as usize,
        tomb: words[LAYOUT_TOMB_OFF] as usize,
        cols,
        end: words[LAYOUT_END_OFF] as usize,
    }
}
const LEAF_MAX_COLS: usize = 128;
const LEAF_COL_TRIPLE: usize = 3;
const LEAF_VAR_WIDTH: u64 = VAR_CELL_BYTES as u64;

/// Largest physical capacity whose fixed area fits a page.
pub(crate) fn max_capacity(types: &[ScalarType]) -> usize {
    let mut tags = [0u8; LEAF_MAX_COLS];
    let n = types.len();
    for (slot, &t) in tags[..n].iter_mut().zip(types.iter()) {
        *slot = type_tag(t);
    }
    crate::port::binding::leaf_max_capacity(&tags[..n]) as usize
}
/// Variable-width payload bytes of an entry.
pub(crate) fn var_bytes(e: &Entry) -> usize {
    e.values
        .iter()
        .map(|v| match v {
            Value::Text(s) => s.len(),
            Value::Bytes(b) => b.len(),
            _ => 0,
        })
        .sum()
}
/// Bytes one entry adds to a page with a tight capacity (for split choice).
pub(crate) fn entry_bytes(types: &[ScalarType], e: &Entry) -> usize {
    let mut tags_stack = [0u8; LEAF_MAX_COLS];
    let n = types.len();
    let mut tags_heap = Vec::new();
    let tags = if n <= LEAF_MAX_COLS {
        &mut tags_stack[..n]
    } else {
        tags_heap.resize(n, 0);
        tags_heap.as_mut_slice()
    };
    for (slot, &t) in tags.iter_mut().zip(types.iter()) {
        *slot = type_tag(t);
    }
    crate::port::binding::leaf_entry_bytes(tags, var_bytes(e) as u64) as usize
}

pub(crate) fn leaf_types(b: &[u8]) -> StoreResult<Vec<ScalarType>> {
    const LEAF_BAD_NCOLS: u64 = u64::MAX;
    const LEAF_BAD_TYPE: u64 = u64::MAX - 1;
    let mut tags = [0u8; LEAF_MAX_COLS];
    let n = match crate::port::binding::leaf_read_types(b, &mut tags) {
        LEAF_BAD_NCOLS => return Err(corrupt("leaf column count")),
        LEAF_BAD_TYPE => return Err(corrupt("leaf column type")),
        n => n as usize,
    };
    Ok(tags[..n]
        .iter()
        .map(|&t| tag_type(t).expect("validated tag"))
        .collect())
}

#[cfg(test)]
fn leaf_types_reference(b: &[u8]) -> StoreResult<Vec<ScalarType>> {
    let n = rd16(b, LEAF_NCOLS_AT) as usize;
    if n == 0 || n > LEAF_MAX_COLS {
        return Err(corrupt("leaf column count"));
    }
    (0..n)
        .map(|i| tag_type(b[LEAF_TYPES_AT + i]).ok_or_else(|| corrupt("leaf column type")))
        .collect()
}
pub(crate) fn layout_of(b: &[u8]) -> StoreResult<LeafLayout> {
    if kind(b) != KIND_LEAF || level(b) != LEAF_LEVEL {
        return Err(corrupt("not a leaf"));
    }
    let types = leaf_types(b)?;
    let c = rd16(b, LEAF_CAPACITY_AT) as usize;
    let lay = leaf_layout(&types, c);
    if c == 0 || lay.end > PAGE_SIZE || count(b) > c {
        return Err(corrupt("leaf capacity"));
    }
    Ok(lay)
}
#[cfg(test)]
fn bit(b: &[u8], base: usize, i: usize) -> bool {
    b[base + i / BYTE_BITS] & (1 << (i % BYTE_BITS)) != 0
}
#[cfg(test)]
fn set_bit(b: &mut [u8], base: usize, i: usize, on: bool) {
    if on {
        b[base + i / 8] |= 1 << (i % 8);
    } else {
        b[base + i / 8] &= !(1 << (i % 8));
    }
}
#[cfg(test)]
pub(crate) fn leaf_slot(b: &[u8], lay: &LeafLayout, pos: usize) -> usize {
    rd16(b, lay.dir + DIR_ENTRY_BYTES * pos) as usize
}
#[cfg(test)]
pub(crate) fn leaf_key(b: &[u8], lay: &LeafLayout, pos: usize) -> Key {
    Key::read(b, lay.keys + KEY_BYTES * leaf_slot(b, lay, pos))
}
const LEAF_SEARCH_FOUND_BIT: u64 = 1;
const LEAF_MAX_VAR_COLS: usize = LEAF_MAX_COLS;
const LEAF_VAR_COL_PAIR: usize = 2;

/// Binary search over the key-ordered directory.
pub(crate) fn leaf_search(b: &[u8], lay: &LeafLayout, key: Key) -> Result<usize, usize> {
    let encoded = crate::port::binding::leaf_search(
        b,
        lay.dir as u64,
        lay.keys as u64,
        key.rowid,
        key.inv_ts,
    );
    let idx = (encoded >> 1) as usize;
    if (encoded & LEAF_SEARCH_FOUND_BIT) != 0 {
        Ok(idx)
    } else {
        Err(idx)
    }
}
#[cfg(test)]
fn read_value(b: &[u8], lay: &LeafLayout, col: usize, slot: usize) -> StoreResult<Value> {
    let (nulls, data, s) = lay.cols[col];
    if bit(b, nulls, slot) {
        return Ok(Value::Null);
    }
    Ok(match (lay.types[col], s) {
        (ScalarType::U64, _) => Value::U64(rd64(b, data + 8 * slot)),
        (ScalarType::I64, _) => Value::I64(rd64(b, data + 8 * slot) as i64),
        (ScalarType::F64, _) => {
            let v = f64::from_bits(rd64(b, data + 8 * slot));
            if !v.is_finite() {
                return Err(corrupt("non-finite float in leaf"));
            }
            Value::F64(v)
        }
        (ScalarType::Bool, _) => match b[data + slot] {
            0 => Value::Bool(false),
            1 => Value::Bool(true),
            _ => return Err(corrupt("leaf boolean")),
        },
        (t, _) => {
            let off = rd16(b, data + 4 * slot) as usize;
            let len = rd16(b, data + 4 * slot + 2) as usize;
            let bytes = var_slice(b, lay, off, len)?;
            if t == ScalarType::Text {
                Value::Text(
                    std::str::from_utf8(bytes)
                        .map_err(|_| corrupt("leaf text is not UTF-8"))?
                        .to_string(),
                )
            } else {
                Value::Bytes(bytes.to_vec())
            }
        }
    })
}
#[cfg(test)]
fn var_slice<'a>(b: &'a [u8], _lay: &LeafLayout, off: usize, len: usize) -> StoreResult<&'a [u8]> {
    if len == 0 {
        return Ok(&[]);
    }
    if off < heap_start(b) || off + len > PAGE_SIZE {
        return Err(corrupt("leaf value outside the heap"));
    }
    Ok(&b[off..off + len])
}
#[cfg(test)]
fn read_entry(b: &[u8], lay: &LeafLayout, slot: usize) -> StoreResult<Entry> {
    let key = Key::read(b, lay.keys + 16 * slot);
    let tomb = match b[lay.tomb + slot] {
        0 => false,
        1 => true,
        _ => return Err(corrupt("leaf tombstone flag")),
    };
    let values = if tomb {
        Vec::new()
    } else {
        (0..lay.types.len())
            .map(|c| read_value(b, lay, c, slot))
            .collect::<StoreResult<_>>()?
    };
    Ok(Entry { key, tomb, values })
}
/// Status messages of the Vesper leaf check (`leaf_check`,
/// packages/vesper-quarry-tree/src/leaf.ves), by status code.
const LEAF_CHECK: [&str; 13] = [
    "leaf heap offset",
    "leaf right sibling",
    "leaf directory",
    "leaf occupancy bitmap",
    "leaf tombstone flag",
    "non-finite float in leaf",
    "leaf boolean",
    "leaf value outside the heap",
    "leaf text is not UTF-8",
    "leaf keys out of order",
    "tombstone with values",
    "leaf heap values overlap",
    "free leaf slot is not zeroed",
];
/// Decodes and fully validates a leaf: directory permutation, occupancy
/// bitmap, key order, values, disjoint heap ranges and zeroed free slots.
/// The checks run in the Vesper port (`leaf_check`); the entries are read
/// here once they pass.
pub(crate) fn leaf_decode(b: &[u8]) -> StoreResult<(LeafLayout, Vec<Entry>)> {
    let lay = layout_of(b)?;
    let mut seen = vec![0u8; lay.c];
    let mut mask = [0u64; PAGE_SIZE / u64::BITS as usize];
    let mut cols = vec![0u64; LEAF_COL_TRIPLE * lay.types.len()];
    let status = crate::port::binding::leaf_check(b, &mut seen, &mut mask, &mut cols);
    if status != 0 {
        let msg = LEAF_CHECK
            .get(status as usize - 1)
            .copied()
            .unwrap_or("leaf check");
        return Err(corrupt(msg));
    }
    let entries = read_entries(b, &lay)?;
    Ok((lay, entries))
}
const ENTRY_HEAD_WORDS: usize = 3;
const ENTRY_ROWID: usize = 0;
const ENTRY_INV_TS: usize = 1;
const ENTRY_TOMB: usize = 2;
const ENTRY_COL_WORDS: usize = 3;
const COL_NULL: u64 = 0;
const COL_FIXED: u64 = 1;
const COL_VAR: u64 = 2;

/// `(nulls, data, width)` per column, as the Vesper leaf functions take them.
fn leaf_col_words(lay: &LeafLayout) -> Vec<u64> {
    let mut cols = Vec::with_capacity(lay.cols.len() * LEAF_COL_TRIPLE);
    for &(nulls, data, st) in &lay.cols {
        cols.push(nulls as u64);
        cols.push(data as u64);
        cols.push(match st {
            Store::Fixed(w) => w as u64,
            Store::Var => LEAF_VAR_WIDTH,
        });
    }
    cols
}

fn pack_entry(ncols: usize, e: &Entry, flat: &mut Vec<u64>, pool: &mut Vec<u8>) {
    flat.extend([e.key.rowid, e.key.inv_ts, u64::from(e.tomb)]);
    for c in 0..ncols {
        let v = if e.tomb { &Value::Null } else { &e.values[c] };
        let (kind, a, n) = match v {
            Value::Null => (COL_NULL, 0, 0),
            Value::U64(x) => (COL_FIXED, *x, 0),
            Value::I64(x) => (COL_FIXED, *x as u64, 0),
            Value::F64(x) => (COL_FIXED, x.to_bits(), 0),
            Value::Bool(x) => (COL_FIXED, u64::from(*x), 0),
            Value::Text(s) => (COL_VAR, pool.len() as u64, push_bytes(pool, s.as_bytes())),
            Value::Bytes(x) => (COL_VAR, pool.len() as u64, push_bytes(pool, x)),
        };
        flat.extend([kind, a, n]);
    }
}

/// Writes `entries[i]` into physical slot `slots[i]` in Vesper, growing the
/// heap down from `top`; returns the new heap top.
#[cfg(test)]
fn write_entries(
    b: &mut [u8],
    lay: &LeafLayout,
    slots: &[u64],
    entries: &[&Entry],
    top: usize,
) -> usize {
    let mut flat =
        Vec::with_capacity(entries.len() * (ENTRY_HEAD_WORDS + ENTRY_COL_WORDS * lay.cols.len()));
    let mut pool = Vec::new();
    for e in entries {
        pack_entry(lay.cols.len(), e, &mut flat, &mut pool);
    }
    crate::port::binding::leaf_write_entries(
        b,
        lay.used as u64,
        lay.keys as u64,
        lay.tomb as u64,
        &leaf_col_words(lay),
        slots,
        &flat,
        &pool,
        top as u64,
    ) as usize
}
fn push_bytes(pool: &mut Vec<u8>, bytes: &[u8]) -> u64 {
    pool.extend_from_slice(bytes);
    bytes.len() as u64
}

/// Reads every entry of a validated leaf in key order (Vesper reads the
/// words; the values are built here).
fn read_entries(b: &[u8], lay: &LeafLayout) -> StoreResult<Vec<Entry>> {
    let n = count(b);
    let ncols = lay.types.len();
    let stride = ENTRY_HEAD_WORDS + ENTRY_COL_WORDS * ncols;
    let mut words = vec![0u64; n * stride];
    crate::port::binding::leaf_read_entries(
        b,
        lay.dir as u64,
        lay.keys as u64,
        lay.tomb as u64,
        &leaf_col_words(lay),
        n as u64,
        &mut words,
    );
    let mut entries = Vec::with_capacity(n);
    for w in words.chunks_exact(stride) {
        let tomb = w[ENTRY_TOMB] != 0;
        let mut values = Vec::new();
        if !tomb {
            values.reserve(ncols);
            for (c, &ty) in lay.types.iter().enumerate() {
                let [kind, a, len] = w[ENTRY_HEAD_WORDS + ENTRY_COL_WORDS * c..][..ENTRY_COL_WORDS]
                else {
                    unreachable!()
                };
                values.push(match (kind, ty) {
                    (COL_NULL, _) => Value::Null,
                    (_, ScalarType::U64) => Value::U64(a),
                    (_, ScalarType::I64) => Value::I64(a as i64),
                    (_, ScalarType::F64) => Value::F64(f64::from_bits(a)),
                    (_, ScalarType::Bool) => Value::Bool(a != 0),
                    (_, t) => {
                        let bytes: &[u8] = if len == 0 {
                            &[]
                        } else {
                            &b[a as usize..(a + len) as usize]
                        };
                        if t == ScalarType::Text {
                            Value::Text(String::from_utf8_lossy(bytes).into_owned())
                        } else {
                            Value::Bytes(bytes.to_vec())
                        }
                    }
                });
            }
        }
        entries.push(Entry {
            key: Key {
                rowid: w[ENTRY_ROWID],
                inv_ts: w[ENTRY_INV_TS],
            },
            tomb,
            values,
        });
    }
    Ok(entries)
}
#[cfg(test)]
fn slot_is_zero(b: &[u8], lay: &LeafLayout, s: usize) -> bool {
    b[lay.keys + 16 * s..lay.keys + 16 * s + 16]
        .iter()
        .all(|&x| x == 0)
        && b[lay.tomb + s] == 0
        && lay.cols.iter().all(|&(nulls, data, st)| {
            let w = match st {
                Store::Fixed(w) => w,
                Store::Var => 4,
            };
            !bit(b, nulls, s) && b[data + w * s..data + w * (s + 1)].iter().all(|&x| x == 0)
        })
}
fn pack_var_cols(
    lay: &LeafLayout,
    buf: &mut [u64; LEAF_MAX_VAR_COLS * LEAF_VAR_COL_PAIR],
) -> usize {
    let mut n = 0;
    for &(nulls, data, st) in &lay.cols {
        if st == Store::Var {
            buf[n] = nulls as u64;
            buf[n + 1] = data as u64;
            n += LEAF_VAR_COL_PAIR;
        }
    }
    n
}

/// Rewrites the heap without holes left by removed versions.
pub(crate) fn leaf_compact(b: &mut [u8], lay: &LeafLayout) {
    let mut var_cols = [0u64; LEAF_MAX_VAR_COLS * LEAF_VAR_COL_PAIR];
    let nvar = pack_var_cols(lay, &mut var_cols);
    let mut scratch = [0u8; PAGE_SIZE];
    crate::port::binding::leaf_compact(
        b,
        lay.dir as u64,
        lay.end as u64,
        &var_cols[..nvar],
        &mut scratch,
    );
}
/// Heap bytes held by removed versions (reclaimed by [`leaf_compact`]).
pub(crate) fn leaf_garbage(b: &[u8], lay: &LeafLayout) -> usize {
    let mut var_cols = [0u64; LEAF_MAX_VAR_COLS * LEAF_VAR_COL_PAIR];
    let nvar = pack_var_cols(lay, &mut var_cols);
    crate::port::binding::leaf_garbage(b, lay.dir as u64, &var_cols[..nvar]) as usize
}
/// The Rust entry writer the port replaced; the differential reference.
#[cfg(test)]
fn write_entry(b: &mut [u8], lay: &LeafLayout, slot: usize, e: &Entry, top: &mut usize) {
    e.key.write(b, lay.keys + 16 * slot);
    b[lay.tomb + slot] = u8::from(e.tomb);
    for (c, &(nulls, data, st)) in lay.cols.iter().enumerate() {
        let v = if e.tomb { &Value::Null } else { &e.values[c] };
        set_bit(b, nulls, slot, *v == Value::Null);
        match (st, v) {
            (_, Value::Null) => {}
            (Store::Fixed(_), Value::U64(x)) => wr64(b, data + 8 * slot, *x),
            (Store::Fixed(_), Value::I64(x)) => wr64(b, data + 8 * slot, *x as u64),
            (Store::Fixed(_), Value::F64(x)) => wr64(b, data + 8 * slot, x.to_bits()),
            (Store::Fixed(_), Value::Bool(x)) => b[data + slot] = u8::from(*x),
            (Store::Var, Value::Text(_) | Value::Bytes(_)) => {
                let bytes: &[u8] = match v {
                    Value::Text(s) => s.as_bytes(),
                    Value::Bytes(x) => x,
                    _ => unreachable!(),
                };
                if bytes.is_empty() {
                    wr16(b, data + 4 * slot, 0);
                    wr16(b, data + 4 * slot + 2, 0);
                } else {
                    *top -= bytes.len();
                    b[*top..*top + bytes.len()].copy_from_slice(bytes);
                    wr16(b, data + 4 * slot, *top as u16);
                    wr16(b, data + 4 * slot + 2, bytes.len() as u16);
                }
            }
            _ => unreachable!("rows are validated against the schema before storage"),
        }
    }
}
/// Builds a leaf holding `entries` (sorted). Chooses a physical capacity
/// with some free slots when room allows. `false` when they do not fit.
/// A leaf keeps its right-sibling link; any other page starts without one.
pub(crate) fn leaf_build(
    b: &mut [u8],
    id: u64,
    types: &[ScalarType],
    entries: &[Entry],
    max_entries: usize,
) -> bool {
    let n = entries.len();
    let var: usize = entries.iter().map(var_bytes).sum();
    let mut tags = [0u8; LEAF_MAX_COLS];
    let ncols = types.len();
    for (slot, &t) in tags[..ncols].iter_mut().zip(types.iter()) {
        *slot = type_tag(t);
    }
    let mut flat = Vec::with_capacity(n * (ENTRY_HEAD_WORDS + ENTRY_COL_WORDS * ncols));
    let mut pool = Vec::with_capacity(var);
    for e in entries {
        pack_entry(ncols, e, &mut flat, &mut pool);
    }
    let mut cols = [0u64; LEAF_MAX_COLS * LEAF_COL_TRIPLE];
    crate::port::binding::leaf_build(
        b,
        id,
        &tags[..ncols],
        n as u64,
        max_entries as u64,
        var as u64,
        &flat,
        &pool,
        &mut cols[..ncols * LEAF_COL_TRIPLE],
    ) != 0
}
/// Inserts `e` at directory position `pos` in place: reuses the lowest free
/// physical slot and compacts the heap first when holes would make room.
/// `false` when there is no free slot or heap space.
pub(crate) fn leaf_insert(b: &mut [u8], lay: &LeafLayout, pos: usize, e: &Entry) -> bool {
    let mut stack_flat = [0u64; ENTRY_HEAD_WORDS + ENTRY_COL_WORDS * LEAF_MAX_COLS];
    let mut heap_flat = Vec::new();
    let flat_len = ENTRY_HEAD_WORDS + ENTRY_COL_WORDS * lay.cols.len();
    let flat: &mut [u64] = if flat_len <= stack_flat.len() {
        &mut stack_flat[..flat_len]
    } else {
        heap_flat.resize(flat_len, 0);
        &mut heap_flat
    };
    flat[0] = e.key.rowid;
    flat[1] = e.key.inv_ts;
    flat[2] = u64::from(e.tomb);

    let mut pool = Vec::new();
    let mut cols = [0u64; LEAF_MAX_COLS * LEAF_COL_TRIPLE];
    let mut var_cols = [0u64; LEAF_MAX_COLS * 2];
    let mut vc = 0usize;
    for c in 0..lay.cols.len() {
        let (nulls, data, st) = lay.cols[c];
        let cb = c * LEAF_COL_TRIPLE;
        cols[cb] = nulls as u64;
        cols[cb + 1] = data as u64;
        cols[cb + 2] = match st {
            Store::Fixed(w) => w as u64,
            Store::Var => {
                var_cols[vc] = nulls as u64;
                var_cols[vc + 1] = data as u64;
                vc += 2;
                LEAF_VAR_WIDTH
            }
        };
        let v = if e.tomb { &Value::Null } else { &e.values[c] };
        let (kind, a, n) = match v {
            Value::Null => (COL_NULL, 0, 0),
            Value::U64(x) => (COL_FIXED, *x, 0),
            Value::I64(x) => (COL_FIXED, *x as u64, 0),
            Value::F64(x) => (COL_FIXED, x.to_bits(), 0),
            Value::Bool(x) => (COL_FIXED, u64::from(*x), 0),
            Value::Text(s) => (
                COL_VAR,
                pool.len() as u64,
                push_bytes(&mut pool, s.as_bytes()),
            ),
            Value::Bytes(x) => (COL_VAR, pool.len() as u64, push_bytes(&mut pool, x)),
        };
        let fb = ENTRY_HEAD_WORDS + c * ENTRY_COL_WORDS;
        flat[fb] = kind;
        flat[fb + 1] = a;
        flat[fb + 2] = n;
    }
    let need = var_bytes(e);
    let mut scratch_vec = Vec::new();
    let scratch: &mut [u8] = if heap_start(b).saturating_sub(lay.end) < need {
        scratch_vec.resize(PAGE_SIZE, 0);
        &mut scratch_vec
    } else {
        &mut []
    };
    crate::port::binding::leaf_insert(
        b,
        lay.c as u64,
        lay.dir as u64,
        lay.used as u64,
        lay.keys as u64,
        lay.tomb as u64,
        lay.end as u64,
        &cols[..lay.cols.len() * LEAF_COL_TRIPLE],
        &var_cols[..vc],
        scratch,
        pos as u64,
        need as u64,
        flat,
        &pool,
    ) != 0
}
/// Removes the entry at directory position `pos`; its heap bytes become a
/// hole and its physical slot is zeroed for reuse.
pub(crate) fn leaf_remove(b: &mut [u8], lay: &LeafLayout, pos: usize) {
    let mut cols = [0u64; LEAF_MAX_COLS * LEAF_COL_TRIPLE];
    let n = lay.cols.len();
    for (i, &(nulls, data, st)) in lay.cols.iter().enumerate() {
        let base = i * LEAF_COL_TRIPLE;
        cols[base] = nulls as u64;
        cols[base + 1] = data as u64;
        cols[base + 2] = match st {
            Store::Fixed(w) => w as u64,
            Store::Var => LEAF_VAR_WIDTH,
        };
    }
    crate::port::binding::leaf_remove(
        b,
        lay.dir as u64,
        lay.used as u64,
        lay.keys as u64,
        lay.tomb as u64,
        lay.end as u64,
        &cols[..n * LEAF_COL_TRIPLE],
        pos as u64,
    );
}

#[cfg(test)]
mod leaf_differential {
    use super::*;

    /// `leaf_build` as the Rust build ran it before the entry writer moved to
    /// Vesper, with `write_entry` as the reference.
    fn leaf_build_reference(
        b: &mut [u8],
        id: u64,
        types: &[ScalarType],
        entries: &[Entry],
        max_entries: usize,
    ) -> bool {
        let n = entries.len();
        let var: usize = entries.iter().map(var_bytes).sum();
        let ceiling = max_capacity(types).min(max_entries);
        if n > ceiling {
            return false;
        }
        let mut c = (n + n / 2 + 4).min(ceiling).max(n.max(1));
        while c > n.max(1) && leaf_layout(types, c).end + var > PAGE_SIZE {
            c -= 1;
        }
        let lay = leaf_layout(types, c);
        if lay.end + var > PAGE_SIZE {
            return false;
        }
        let sib = if kind(b) == KIND_LEAF { sibling(b) } else { 0 };
        format(b, id, KIND_LEAF, 0);
        set_sibling(b, sib);
        wr16(b, 32, types.len() as u16);
        for (i, &t) in types.iter().enumerate() {
            b[34 + i] = type_tag(t);
        }
        wr16(b, 26, c as u16);
        let mut top = PAGE_SIZE;
        for (pos, e) in entries.iter().enumerate() {
            write_entry(b, &lay, pos, e, &mut top);
            wr16(b, lay.dir + 2 * pos, pos as u16);
            set_bit(b, lay.used, pos, true);
        }
        set_count(b, n);
        set_free_offset(b, top);
        true
    }

    const WRITE_CASES: u64 = 400;
    const WRITE_ROWS: u64 = 40;
    const TEXT_POOL: [&str; 5] = ["", "ada", "Zürich", "a longer text value", "x"];

    #[test]
    fn vesper_entry_writer_matches_the_rust_writer() {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let all = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::F64,
            ScalarType::Bool,
            ScalarType::Text,
            ScalarType::Bytes,
        ];
        for case in 0..WRITE_CASES {
            let types: Vec<ScalarType> = (0..1 + next() % 6)
                .map(|_| all[(next() % 6) as usize])
                .collect();
            let mut rowid = 0u64;
            let entries: Vec<Entry> = (0..next() % WRITE_ROWS)
                .map(|_| {
                    rowid += 1 + next() % 3;
                    let tomb = next() % 8 == 0;
                    let values = if tomb {
                        Vec::new()
                    } else {
                        types
                            .iter()
                            .map(|t| {
                                if next() % 5 == 0 {
                                    return Value::Null;
                                }
                                match t {
                                    ScalarType::U64 => Value::U64(next()),
                                    ScalarType::I64 => Value::I64(next() as i64),
                                    ScalarType::F64 => Value::F64((next() % 1000) as f64 / 8.0),
                                    ScalarType::Bool => Value::Bool(next() % 2 == 0),
                                    ScalarType::Text => {
                                        Value::Text(TEXT_POOL[(next() % 5) as usize].to_string())
                                    }
                                    ScalarType::Bytes => Value::Bytes(
                                        (0..next() % 20).map(|_| next() as u8).collect(),
                                    ),
                                }
                            })
                            .collect()
                    };
                    Entry {
                        key: Key::version(rowid, next() % 100),
                        tomb,
                        values,
                    }
                })
                .collect();
            let mut want = vec![0u8; PAGE_SIZE];
            let mut got = vec![0u8; PAGE_SIZE];
            let fits = leaf_build_reference(&mut want, 5, &types, &entries, usize::MAX);
            assert_eq!(
                fits,
                leaf_build(&mut got, 5, &types, &entries, usize::MAX),
                "case {case}"
            );
            assert_eq!(want, got, "case {case}: built pages differ");
            if !fits {
                continue;
            }
            let (_, back) = leaf_decode(&got).expect("decode");
            assert_eq!(back, entries, "case {case}: round trip");
        }
    }

    /// The Rust leaf decoder the port replaced (#1401), the differential
    /// reference. Decodes and fully validates a leaf: directory permutation, occupancy
    /// bitmap, key order, values, disjoint heap ranges and zeroed free slots.
    fn leaf_decode_reference(b: &[u8]) -> StoreResult<(LeafLayout, Vec<Entry>)> {
        let lay = layout_of(b)?;
        let n = count(b);
        let heap = heap_start(b);
        if heap < lay.end || heap > PAGE_SIZE {
            return Err(corrupt("leaf heap offset"));
        }
        let sib = sibling(b);
        if sib != 0 && (sib <= FSM_PAGE || sib == page_id(b)) {
            return Err(corrupt("leaf right sibling"));
        }
        let mut seen = vec![false; lay.c];
        for pos in 0..n {
            let s = leaf_slot(b, &lay, pos);
            if s >= lay.c || seen[s] {
                return Err(corrupt("leaf directory"));
            }
            seen[s] = true;
        }
        for (s, &live) in seen.iter().enumerate() {
            if bit(b, lay.used, s) != live {
                return Err(corrupt("leaf occupancy bitmap"));
            }
        }
        let mut ranges = Vec::new();
        let mut entries = Vec::with_capacity(n);
        for pos in 0..n {
            let s = leaf_slot(b, &lay, pos);
            let e = read_entry(b, &lay, s)?;
            if let Some(prev) = entries.last().map(|p: &Entry| p.key) {
                if prev >= e.key {
                    return Err(corrupt("leaf keys out of order"));
                }
            }
            for &(nulls, data, st) in &lay.cols {
                if e.tomb && !bit(b, nulls, s) {
                    return Err(corrupt("tombstone with values"));
                }
                if st == Store::Var && !bit(b, nulls, s) {
                    let len = rd16(b, data + 4 * s + 2) as usize;
                    if len > 0 {
                        ranges.push((rd16(b, data + 4 * s) as usize, len));
                    }
                }
            }
            entries.push(e);
        }
        ranges.sort_unstable();
        for w in ranges.windows(2) {
            if w[0].0 + w[0].1 > w[1].0 {
                return Err(corrupt("leaf heap values overlap"));
            }
        }
        for (s, &live) in seen.iter().enumerate() {
            if !live && !slot_is_zero(b, &lay, s) {
                return Err(corrupt("free leaf slot is not zeroed"));
            }
        }
        Ok((lay, entries))
    }

    fn rng(seed: u64) -> impl FnMut() -> u64 {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        }
    }

    const TYPES: [ScalarType; 6] = [
        ScalarType::U64,
        ScalarType::I64,
        ScalarType::F64,
        ScalarType::Bool,
        ScalarType::Text,
        ScalarType::Bytes,
    ];

    fn value(t: ScalarType, next: &mut dyn FnMut() -> u64) -> Value {
        if next().is_multiple_of(5) {
            return Value::Null;
        }
        match t {
            ScalarType::U64 => Value::U64(next()),
            ScalarType::I64 => Value::I64(next() as i64),
            ScalarType::F64 => Value::F64((next() % 1_000_000) as f64 / 7.0),
            ScalarType::Bool => Value::Bool(next().is_multiple_of(2)),
            ScalarType::Text => {
                let words = [
                    "",
                    "a",
                    "quarry",
                    "żółw",
                    "日本語",
                    "🦀x",
                    "plain ascii text!",
                ];
                Value::Text(
                    (0..next() % 4)
                        .map(|_| words[(next() % words.len() as u64) as usize])
                        .collect(),
                )
            }
            ScalarType::Bytes => Value::Bytes((0..next() % 40).map(|_| next() as u8).collect()),
        }
    }

    /// A valid leaf: random column types, entries with tombstones, then
    /// some removals so free slots and heap holes appear.
    fn leaf(next: &mut dyn FnMut() -> u64) -> Box<Page> {
        let ncols = 1 + (next() % 6) as usize;
        let types: Vec<_> = (0..ncols).map(|_| TYPES[(next() % 6) as usize]).collect();
        let n = (next() % 60) as usize;
        let mut rowid = 1u64;
        let mut entries = Vec::new();
        for _ in 0..n {
            rowid += 1 + next() % 3;
            let tomb = next().is_multiple_of(6);
            let values = if tomb {
                Vec::new()
            } else {
                types.iter().map(|&t| value(t, next)).collect()
            };
            entries.push(Entry {
                key: Key::version(rowid, next() % 100),
                tomb,
                values,
            });
        }
        let mut b = new_page();
        assert!(leaf_build(&mut b[..], 7, &types, &entries, 4096));
        set_sibling(&mut b[..], if next().is_multiple_of(2) { 0 } else { 9 });
        let lay = layout_of(&b[..]).unwrap();
        for _ in 0..next() % 4 {
            if count(&b[..]) > 0 {
                let pos = (next() % count(&b[..]) as u64) as usize;
                leaf_remove(&mut b[..], &lay, pos);
            }
        }
        b
    }

    #[test]
    fn leaf_check_matches_the_rust_decoder() {
        let mut next = rng(1401);
        let mut errors = std::collections::BTreeMap::new();
        for case in 0..20_000u64 {
            let mut b = leaf(&mut next);
            // Most cases flip a few bytes or bits: in the header, the
            // fixed area or anywhere on the page.
            let mutations = if case.is_multiple_of(4) {
                0
            } else {
                1 + next() % 3
            };
            let end = layout_of(&b[..]).map(|l| l.end).unwrap_or(PAGE_SIZE);
            for _ in 0..mutations {
                let at = match next() % 3 {
                    0 => 20 + (next() % 16) as usize,
                    1 => 32 + (next() % (end as u64 - 32)) as usize,
                    _ => (next() % PAGE_SIZE as u64) as usize,
                };
                if next().is_multiple_of(2) {
                    b[at] ^= 1 << (next() % 8);
                } else {
                    b[at] = next() as u8;
                }
            }
            let got = leaf_decode(&b[..]);
            let want = leaf_decode_reference(&b[..]);
            match (&got, &want) {
                (Ok((gl, ge)), Ok((wl, we))) => {
                    assert_eq!(gl, wl, "case {case}");
                    assert_eq!(ge, we, "case {case}");
                }
                (Err(g), Err(w)) => {
                    assert_eq!(g.to_string(), w.to_string(), "case {case}");
                    *errors.entry(w.to_string()).or_insert(0) += 1;
                }
                _ => panic!("case {case}: port {got:?}, Rust {want:?}"),
            }
        }
        // The mutations reach most of the checks.
        assert!(errors.len() >= 12, "{errors:?}");
    }

    #[test]
    fn non_finite_floats_fail_like_the_rust_decoder() {
        let types = [ScalarType::I64, ScalarType::F64];
        let entries: Vec<_> = (0..5)
            .map(|i| Entry {
                key: Key::version(i + 1, 3),
                tomb: false,
                values: vec![Value::I64(i as i64), Value::F64(i as f64 * 0.5)],
            })
            .collect();
        for bits in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1.0e300].map(f64::to_bits) {
            for slot in 0..5 {
                let mut b = new_page();
                assert!(leaf_build(&mut b[..], 7, &types, &entries, 4096));
                let lay = layout_of(&b[..]).unwrap();
                wr64(&mut b[..], lay.cols[1].1 + 8 * slot, bits);
                let got = leaf_decode(&b[..]).map_err(|e| e.to_string());
                let want = leaf_decode_reference(&b[..]).map_err(|e| e.to_string());
                assert_eq!(got, want, "bits {bits:#x}, slot {slot}");
            }
        }
    }

    struct RefCursor<'a> {
        b: &'a [u8],
        at: usize,
    }
    impl RefCursor<'_> {
        fn take(&mut self, n: usize) -> StoreResult<&[u8]> {
            let end = self.at.checked_add(n).filter(|&e| e <= self.b.len());
            let end = end.ok_or_else(|| corrupt("meta page overrun"))?;
            let s = &self.b[self.at..end];
            self.at = end;
            Ok(s)
        }
        fn u8(&mut self) -> StoreResult<u8> {
            Ok(self.take(1)?[0])
        }
        fn u16(&mut self) -> StoreResult<u16> {
            Ok(rd16(self.take(2)?, 0))
        }
        fn u32(&mut self) -> StoreResult<u32> {
            Ok(rd32(self.take(4)?, 0))
        }
        fn u64(&mut self) -> StoreResult<u64> {
            Ok(rd64(self.take(8)?, 0))
        }
        fn name(&mut self) -> StoreResult<String> {
            let n = self.u8()? as usize;
            let s = std::str::from_utf8(self.take(n)?).map_err(|_| corrupt("meta name"))?;
            crate::identifier(s)
                .ok()
                .filter(|x| x == s)
                .ok_or_else(|| corrupt("meta name is not a normalized identifier"))
        }
    }

    fn meta_decode_reference(b: &[u8]) -> StoreResult<Meta> {
        if kind(b) != KIND_META || level(b) != 0 {
            return Err(corrupt("meta page kind"));
        }
        let len = rd32(b, 32) as usize;
        if 36 + len > PAGE_SIZE || b[36 + len..].iter().any(|&x| x != 0) {
            return Err(corrupt("meta page length"));
        }
        let mut c = RefCursor {
            b: &b[36..36 + len],
            at: 0,
        };
        if c.take(8)? != META_MAGIC || c.u32()? != META_FORMAT {
            return Err(corrupt("meta page magic or format"));
        }
        let last_ts = c.u64()?;
        let page_count = c.u64()?;
        let catalog_revision = c.u64()?;
        let next_table_id = c.u32()?;
        let n = c.u16()? as usize;
        let mut tables = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for _ in 0..n {
            let name = c.name()?;
            let id = c.u32()?;
            let root = c.u64()?;
            let next_rowid = c.u64()?;
            let ncols = c.u16()? as usize;
            let mut columns = Vec::with_capacity(ncols.min(128));
            let mut names = BTreeSet::new();
            for _ in 0..ncols {
                let cname = c.name()?;
                let ty = tag_type(c.u8()?).ok_or_else(|| corrupt("meta column type"))?;
                let nullable = match c.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(corrupt("meta nullability")),
                };
                if !names.insert(cname.clone()) {
                    return Err(corrupt("duplicate meta column"));
                }
                columns.push(ColumnDef {
                    name: cname,
                    ty,
                    nullable,
                });
            }
            if id == 0
                || id >= next_table_id
                || !ids.insert(id)
                || root <= FSM_PAGE
                || root >= page_count
                || next_rowid == 0
                || columns.is_empty()
            {
                return Err(corrupt("meta table entry"));
            }
            if tables
                .insert(
                    name,
                    TableMeta {
                        id,
                        root,
                        next_rowid,
                        columns,
                    },
                )
                .is_some()
            {
                return Err(corrupt("duplicate meta table"));
            }
        }
        let ni = c.u16()? as usize;
        let mut indexes = BTreeMap::new();
        for _ in 0..ni {
            let name = c.name()?;
            let id = c.u32()?;
            let table = c.name()?;
            let column = c.u16()? as usize;
            let root = c.u64()?;
            let ok = tables
                .get(&table)
                .is_some_and(|t: &TableMeta| column < t.columns.len());
            if !ok
                || id == 0
                || id >= next_table_id
                || !ids.insert(id)
                || root <= FSM_PAGE
                || root >= page_count
                || tables.contains_key(&name)
            {
                return Err(corrupt("meta index entry"));
            }
            let ix = IndexMeta {
                id,
                table,
                column,
                root,
            };
            if indexes.insert(name, ix).is_some() {
                return Err(corrupt("duplicate meta index"));
            }
        }
        if c.at != len || page_count < 2 || count(b) != n {
            return Err(corrupt("meta page trailer"));
        }
        Ok(Meta {
            last_ts,
            page_count,
            catalog_revision,
            next_table_id,
            tables,
            indexes,
        })
    }

    fn sample_meta(ntables: usize, nindexes: usize) -> Meta {
        let mut m = Meta::new();
        m.last_ts = 42;
        m.page_count = 1000;
        m.catalog_revision = 7;
        let mut next_id = 1u32;
        for t in 0..ntables {
            let id = next_id;
            next_id += 1;
            let tname = format!("tbl_{t}");
            m.tables.insert(
                tname,
                TableMeta {
                    id,
                    root: 2 + t as u64,
                    next_rowid: 10 + t as u64,
                    columns: vec![
                        ColumnDef {
                            name: "id".to_string(),
                            ty: ScalarType::U64,
                            nullable: false,
                        },
                        ColumnDef {
                            name: "val".to_string(),
                            ty: ScalarType::Text,
                            nullable: true,
                        },
                        ColumnDef {
                            name: "score".to_string(),
                            ty: ScalarType::F64,
                            nullable: true,
                        },
                    ],
                },
            );
        }
        for ix in 0..nindexes {
            let id = next_id;
            next_id += 1;
            let tname = format!("tbl_{}", ix % ntables.max(1));
            m.indexes.insert(
                format!("idx_{ix}"),
                IndexMeta {
                    id,
                    table: tname,
                    column: ix % 3,
                    root: 500 + ix as u64,
                },
            );
        }
        m.next_table_id = next_id;
        m
    }

    #[test]
    fn meta_decode_matches_reference() {
        const DIFF_CASES: usize = 512;
        let mut state: u64 = 0x6d65_7461_cafe_babe;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            state >> 32
        };

        let mut ok_count = 0usize;
        let mut err_count = 0usize;
        for case in 0..DIFF_CASES {
            let ntables = if case == 0 {
                20
            } else {
                1 + (next() % 5) as usize
            };
            let nindexes = if case == 0 { 20 } else { (next() % 4) as usize };
            let meta = sample_meta(ntables, nindexes);
            let mut b = new_page();
            format(&mut b[..], META_PAGE, KIND_META, 0);
            meta.encode(&mut b[..]).unwrap();

            if case >= 16 {
                let len = rd32(&b[..], 32) as usize;
                let mutations = 1 + (next() % 3) as usize;
                for _ in 0..mutations {
                    let at = match next() % 3 {
                        0 => 20 + (next() % 20) as usize,
                        1 => 36 + (next() % len.max(1) as u64) as usize,
                        _ => (next() % PAGE_SIZE as u64) as usize,
                    };
                    if next() % 2 == 0 {
                        b[at] ^= 1 << (next() % 8);
                    } else {
                        b[at] = next() as u8;
                    }
                }
            }
            let got = Meta::decode(&b[..]);
            let want = meta_decode_reference(&b[..]);
            match (&got, &want) {
                (Ok(gm), Ok(wm)) => {
                    assert_eq!(gm, wm, "case {case}");
                    ok_count += 1;
                }
                (Err(_), Err(_)) => {
                    err_count += 1;
                }
                _ => panic!("case {case}: port {got:?}, Rust {want:?}"),
            }
        }
        assert!(ok_count >= 16 && err_count >= 100);
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_meta_decode() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 200;
        const SIGN_ALPHA_HALF: f64 = 0.025;
        const FLIP_LIMIT: f64 = 1.50;

        let meta = sample_meta(6, 4);
        let mut b = new_page();
        format(&mut b[..], META_PAGE, KIND_META, 0);
        meta.encode(&mut b[..]).unwrap();

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(meta_decode_reference(black_box(&b[..])).unwrap());
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(Meta::decode(black_box(&b[..])).unwrap());
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(Meta::decode(black_box(&b[..])).unwrap());
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(meta_decode_reference(black_box(&b[..])).unwrap());
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        let mid = ratios.len() / 2;
        let mut cdf = 0.0;
        let mut choose = 1.0;
        let mut k = 0usize;
        for j in 0..ratios.len() {
            cdf += choose * 0.5f64.powi(ratios.len() as i32);
            if cdf > SIGN_ALPHA_HALF {
                break;
            }
            k = j + 1;
            choose = choose * (ratios.len() - j) as f64 / (j + 1) as f64;
        }
        let i = k.saturating_sub(1).min(mid);
        let (ci_lo, ci_hi) = (ratios[i], ratios[ratios.len() - 1 - i]);
        println!(
            "ABBA meta_decode: median {:.3}x [{ci_lo:.3}x, {ci_hi:.3}x]",
            ratios[mid]
        );
        assert!(
            ci_hi <= FLIP_LIMIT,
            "ABBA 95% upper bound {ci_hi:.3}x exceeds {FLIP_LIMIT:.2}x"
        );
    }

    fn meta_encode_reference(m: &Meta, b: &mut [u8]) -> StoreResult<()> {
        let mut out = Vec::with_capacity(META_BODY_CAPACITY);
        out.extend_from_slice(META_MAGIC);
        out.extend_from_slice(&META_FORMAT.to_le_bytes());
        for v in [m.last_ts, m.page_count, m.catalog_revision] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&m.next_table_id.to_le_bytes());
        out.extend_from_slice(&(m.tables.len() as u16).to_le_bytes());
        for (name, t) in &m.tables {
            out.push(name.len() as u8);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&t.id.to_le_bytes());
            out.extend_from_slice(&t.root.to_le_bytes());
            out.extend_from_slice(&t.next_rowid.to_le_bytes());
            out.extend_from_slice(&(t.columns.len() as u16).to_le_bytes());
            for c in &t.columns {
                out.push(c.name.len() as u8);
                out.extend_from_slice(c.name.as_bytes());
                out.push(type_tag(c.ty));
                out.push(u8::from(c.nullable));
            }
        }
        out.extend_from_slice(&(m.indexes.len() as u16).to_le_bytes());
        for (name, ix) in &m.indexes {
            out.push(name.len() as u8);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&ix.id.to_le_bytes());
            out.push(ix.table.len() as u8);
            out.extend_from_slice(ix.table.as_bytes());
            out.extend_from_slice(&(ix.column as u16).to_le_bytes());
            out.extend_from_slice(&ix.root.to_le_bytes());
        }
        if META_BODY_AT + out.len() > PAGE_SIZE {
            return Err(limit("catalog does not fit the meta page"));
        }
        b[META_LEN_AT..PAGE_SIZE].fill(0);
        wr32(b, META_LEN_AT, out.len() as u32);
        b[META_BODY_AT..META_BODY_AT + out.len()].copy_from_slice(&out);
        set_count(b, m.tables.len());
        Ok(())
    }

    #[test]
    fn meta_encode_matches_reference() {
        let mut m = Meta::new();
        m.last_ts = 99;
        m.page_count = 42;
        m.catalog_revision = 5;
        m.next_table_id = 3;
        m.tables.insert(
            "users".into(),
            TableMeta {
                id: 1,
                root: 4,
                next_rowid: 100,
                columns: vec![
                    ColumnDef {
                        name: "id".into(),
                        ty: ScalarType::U64,
                        nullable: false,
                    },
                    ColumnDef {
                        name: "name".into(),
                        ty: ScalarType::Text,
                        nullable: true,
                    },
                ],
            },
        );
        m.indexes.insert(
            "idx_users_name".into(),
            IndexMeta {
                id: 2,
                table: "users".into(),
                column: 1,
                root: 5,
            },
        );
        let mut bp = new_page();
        let mut br = new_page();
        format(&mut bp[..], META_PAGE, KIND_META, 0);
        format(&mut br[..], META_PAGE, KIND_META, 0);
        m.encode(&mut bp[..]).unwrap();
        meta_encode_reference(&m, &mut br[..]).unwrap();
        assert_eq!(&bp[..], &br[..]);
        assert_eq!(Meta::decode(&bp[..]).unwrap(), m);
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_meta_encode() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 1000;

        let mut m = Meta::new();
        m.last_ts = 99;
        m.page_count = 42;
        m.catalog_revision = 5;
        m.next_table_id = 3;
        m.tables.insert(
            "users".into(),
            TableMeta {
                id: 1,
                root: 4,
                next_rowid: 100,
                columns: vec![
                    ColumnDef {
                        name: "id".into(),
                        ty: ScalarType::U64,
                        nullable: false,
                    },
                    ColumnDef {
                        name: "name".into(),
                        ty: ScalarType::Text,
                        nullable: true,
                    },
                ],
            },
        );
        let mut bp = new_page();
        let mut br = new_page();
        format(&mut bp[..], META_PAGE, KIND_META, 0);
        format(&mut br[..], META_PAGE, KIND_META, 0);

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                meta_encode_reference(&m, black_box(&mut br[..])).unwrap();
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                m.encode(black_box(&mut bp[..])).unwrap();
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                m.encode(black_box(&mut bp[..])).unwrap();
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                meta_encode_reference(&m, black_box(&mut br[..])).unwrap();
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!("ABBA meta_encode: median {:.3}x", ratios[ratios.len() / 2]);
    }

    fn leaf_search_reference(b: &[u8], lay: &LeafLayout, key: Key) -> Result<usize, usize> {
        let (mut lo, mut hi) = (0, count(b));
        while lo < hi {
            let mid = (lo + hi) / 2;
            match leaf_key(b, lay, mid).cmp(&key) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Ok(mid),
            }
        }
        Err(lo)
    }

    fn leaf_garbage_reference(b: &[u8], lay: &LeafLayout) -> usize {
        let mut live = 0;
        for pos in 0..count(b) {
            let s = leaf_slot(b, lay, pos);
            for &(nulls, data, st) in &lay.cols {
                if st == Store::Var && !bit(b, nulls, s) {
                    live += rd16(b, data + 4 * s + 2) as usize;
                }
            }
        }
        PAGE_SIZE - heap_start(b) - live
    }

    fn leaf_compact_reference(b: &mut [u8], lay: &LeafLayout) {
        let mut values: Vec<(usize, usize, Vec<u8>)> = Vec::new();
        for pos in 0..count(b) {
            let s = leaf_slot(b, lay, pos);
            for &(nulls, data, st) in &lay.cols {
                if st == Store::Var && !bit(b, nulls, s) {
                    let off = rd16(b, data + 4 * s) as usize;
                    let len = rd16(b, data + 4 * s + 2) as usize;
                    values.push((s, data, b[off..off + len].to_vec()));
                }
            }
        }
        b[lay.end..].fill(0);
        let mut top = PAGE_SIZE;
        for (s, data, bytes) in values {
            top -= bytes.len();
            b[top..top + bytes.len()].copy_from_slice(&bytes);
            let off = if bytes.is_empty() { 0 } else { top as u16 };
            wr16(b, data + 4 * s, off);
        }
        set_free_offset(b, top);
    }

    fn sample_fragmented_leaf(seed: u64) -> (Box<Page>, LeafLayout, Vec<Key>) {
        let mut state = seed;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            state >> 32
        };
        let types = [
            ScalarType::U64,
            ScalarType::Text,
            ScalarType::Bytes,
            ScalarType::Bool,
        ];
        let mut entries = Vec::new();
        let n = 16 + (next() % 24) as usize;
        for i in 0..n {
            let key = Key::version((i as u64) * 2 + 1, 10 + (next() % 5));
            let tomb = next() % 7 == 0;
            let values = if tomb {
                Vec::new()
            } else {
                let text = if next() % 5 == 0 {
                    Value::Null
                } else {
                    let len = (next() % 48) as usize;
                    Value::Text("a".repeat(len))
                };
                let bytes = if next() % 4 == 0 {
                    Value::Null
                } else {
                    let len = (next() % 32) as usize;
                    Value::Bytes(vec![(i as u8).wrapping_add(1); len])
                };
                vec![
                    Value::U64(i as u64),
                    text,
                    bytes,
                    Value::Bool(next() % 2 == 0),
                ]
            };
            entries.push(Entry { key, tomb, values });
        }
        let mut b = new_page();
        assert!(leaf_build(&mut b[..], 7, &types, &entries, 4096));
        let lay = layout_of(&b[..]).unwrap();
        // Remove every 3rd entry to create heap fragmentation.
        let mut kept_keys = Vec::new();
        for (idx, e) in entries.iter().enumerate() {
            if idx % 3 == 0 {
                let pos = leaf_search(&b[..], &lay, e.key).unwrap();
                leaf_remove(&mut b[..], &lay, pos);
            } else {
                kept_keys.push(e.key);
            }
        }
        (b, lay, kept_keys)
    }

    #[test]
    fn leaf_ops_match_reference() {
        const LEAF_DIFF_CASES: u64 = 128;
        for case in 0..LEAF_DIFF_CASES {
            let (b0, lay, keys) = sample_fragmented_leaf(0x6c65_6166_0000 + case);
            // Check leaf_search on both present and absent keys.
            for &k in &keys {
                assert_eq!(
                    leaf_search(&b0[..], &lay, k),
                    leaf_search_reference(&b0[..], &lay, k),
                    "case {case} present"
                );
                let miss = Key {
                    rowid: k.rowid + 1,
                    inv_ts: k.inv_ts,
                };
                assert_eq!(
                    leaf_search(&b0[..], &lay, miss),
                    leaf_search_reference(&b0[..], &lay, miss),
                    "case {case} miss"
                );
            }
            // Check leaf_garbage.
            assert_eq!(
                leaf_garbage(&b0[..], &lay),
                leaf_garbage_reference(&b0[..], &lay),
                "case {case} garbage"
            );
            // Check leaf_compact byte-for-byte.
            let mut bp = b0.clone();
            let mut br = b0;
            leaf_compact(&mut bp[..], &lay);
            leaf_compact_reference(&mut br[..], &lay);
            assert_eq!(&bp[..], &br[..], "case {case} compact");
            assert_eq!(leaf_garbage(&bp[..], &lay), 0, "case {case} post-compact");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_leaf_compact() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 100;
        const SIGN_ALPHA_HALF: f64 = 0.025;
        const FLIP_LIMIT: f64 = 1.50;

        let (b0, lay, _) = sample_fragmented_leaf(0x6c65_6166_abba);
        let mut bp = b0.clone();
        let mut br = b0.clone();

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br.copy_from_slice(&b0[..]);
                leaf_compact_reference(black_box(&mut br[..]), &lay);
                black_box(br[22]);
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp.copy_from_slice(&b0[..]);
                leaf_compact(black_box(&mut bp[..]), &lay);
                black_box(bp[22]);
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp.copy_from_slice(&b0[..]);
                leaf_compact(black_box(&mut bp[..]), &lay);
                black_box(bp[22]);
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br.copy_from_slice(&b0[..]);
                leaf_compact_reference(black_box(&mut br[..]), &lay);
                black_box(br[22]);
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        let mid = ratios.len() / 2;
        let mut cdf = 0.0;
        let mut choose = 1.0;
        let mut k = 0usize;
        for j in 0..ratios.len() {
            cdf += choose * 0.5f64.powi(ratios.len() as i32);
            if cdf > SIGN_ALPHA_HALF {
                break;
            }
            k = j + 1;
            choose = choose * (ratios.len() - j) as f64 / (j + 1) as f64;
        }
        let i = k.saturating_sub(1).min(mid);
        let (ci_lo, ci_hi) = (ratios[i], ratios[ratios.len() - 1 - i]);
        println!(
            "ABBA leaf_compact: median {:.3}x [{ci_lo:.3}x, {ci_hi:.3}x]",
            ratios[mid]
        );
        assert!(
            ci_hi <= FLIP_LIMIT,
            "ABBA 95% upper bound {ci_hi:.3}x exceeds {FLIP_LIMIT:.2}x"
        );
    }

    fn encode_fsm_reference(b: &mut [u8], free: &BTreeSet<u64>) {
        b[32..].fill(0);
        for &p in free {
            let bit = p as usize;
            b[32 + bit / 8] |= 1 << (bit % 8);
        }
        set_count(b, free.len().min(u16::MAX as usize));
    }

    fn decode_fsm_reference(b: &[u8]) -> StoreResult<BTreeSet<u64>> {
        if kind(b) != KIND_FSM || level(b) != 0 {
            return Err(corrupt("free-space map kind"));
        }
        let mut free = BTreeSet::new();
        for (i, &byte) in b[32..].iter().enumerate() {
            for bit in 0..8 {
                if byte & (1 << bit) != 0 {
                    free.insert((i * 8 + bit) as u64);
                }
            }
        }
        if free.contains(&META_PAGE) || free.contains(&FSM_PAGE) {
            return Err(corrupt("free-space map frees a fixed page"));
        }
        Ok(free)
    }

    #[test]
    fn fsm_matches_reference() {
        const FSM_DIFF_CASES: usize = 64;
        let mut state: u64 = 0x6673_6d5f_dead_beef;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            state >> 32
        };
        for case in 0..FSM_DIFF_CASES {
            let mut set = BTreeSet::new();
            let count = if case == 0 {
                400
            } else {
                (next() % 120) as usize
            };
            for _ in 0..count {
                set.insert(2 + (next() % (FSM_CAPACITY - 2)));
            }
            let mut bp = new_page();
            let mut br = new_page();
            format(&mut bp[..], FSM_PAGE, KIND_FSM, 0);
            format(&mut br[..], FSM_PAGE, KIND_FSM, 0);
            encode_fsm(&mut bp[..], &set);
            encode_fsm_reference(&mut br[..], &set);
            assert_eq!(&bp[..], &br[..], "case {case} encode");
            assert_eq!(
                decode_fsm(&bp[..]).unwrap(),
                decode_fsm_reference(&br[..]).unwrap(),
                "case {case} decode"
            );
        }
        // Corrupt kind + fixed page bits.
        let mut bad = new_page();
        format(&mut bad[..], FSM_PAGE, KIND_META, 0);
        assert_eq!(
            decode_fsm(&bad[..]).unwrap_err().to_string(),
            decode_fsm_reference(&bad[..]).unwrap_err().to_string()
        );
        format(&mut bad[..], FSM_PAGE, KIND_FSM, 0);
        bad[32] = 1;
        assert_eq!(
            decode_fsm(&bad[..]).unwrap_err().to_string(),
            decode_fsm_reference(&bad[..]).unwrap_err().to_string()
        );
        bad[32] = 2;
        assert_eq!(
            decode_fsm(&bad[..]).unwrap_err().to_string(),
            decode_fsm_reference(&bad[..]).unwrap_err().to_string()
        );
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_fsm_decode() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 200;
        const SIGN_ALPHA_HALF: f64 = 0.025;
        const FLIP_LIMIT: f64 = 1.50;

        let mut set = BTreeSet::new();
        for i in 0..64u64 {
            set.insert(2 + i * 97);
        }
        let mut b = new_page();
        format(&mut b[..], FSM_PAGE, KIND_FSM, 0);
        encode_fsm(&mut b[..], &set);

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(decode_fsm_reference(black_box(&b[..])).unwrap());
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(decode_fsm(black_box(&b[..])).unwrap());
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(decode_fsm(black_box(&b[..])).unwrap());
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(decode_fsm_reference(black_box(&b[..])).unwrap());
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        let mid = ratios.len() / 2;
        let mut cdf = 0.0;
        let mut choose = 1.0;
        let mut k = 0usize;
        for j in 0..ratios.len() {
            cdf += choose * 0.5f64.powi(ratios.len() as i32);
            if cdf > SIGN_ALPHA_HALF {
                break;
            }
            k = j + 1;
            choose = choose * (ratios.len() - j) as f64 / (j + 1) as f64;
        }
        let i = k.saturating_sub(1).min(mid);
        let (ci_lo, ci_hi) = (ratios[i], ratios[ratios.len() - 1 - i]);
        println!(
            "ABBA fsm_decode: median {:.3}x [{ci_lo:.3}x, {ci_hi:.3}x]",
            ratios[mid]
        );
        assert!(
            ci_hi <= FLIP_LIMIT,
            "ABBA 95% upper bound {ci_hi:.3}x exceeds {FLIP_LIMIT:.2}x"
        );
    }

    fn max_capacity_reference(types: &[ScalarType]) -> usize {
        let (mut lo, mut hi) = (1usize, 4096usize);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if leaf_layout(types, mid).end <= PAGE_SIZE {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }

    fn leaf_remove_reference(b: &mut [u8], lay: &LeafLayout, pos: usize) {
        let n = count(b);
        let s = leaf_slot(b, lay, pos);
        b[lay.keys + 16 * s..lay.keys + 16 * s + 16].fill(0);
        b[lay.tomb + s] = 0;
        for &(nulls, data, st) in &lay.cols {
            set_bit(b, nulls, s, false);
            let w = match st {
                Store::Fixed(w) => w,
                Store::Var => 4,
            };
            b[data + w * s..data + w * (s + 1)].fill(0);
        }
        set_bit(b, lay.used, s, false);
        b.copy_within(lay.dir + 2 * (pos + 1)..lay.dir + 2 * n, lay.dir + 2 * pos);
        wr16(b, lay.dir + 2 * (n - 1), 0);
        set_count(b, n - 1);
        if count(b) == 0 {
            b[lay.end..].fill(0);
            set_free_offset(b, PAGE_SIZE);
        }
    }

    #[test]
    fn leaf_max_capacity_and_remove_match_reference() {
        let all_types = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::F64,
            ScalarType::Bool,
            ScalarType::Text,
            ScalarType::Bytes,
        ];
        for ncols in 1..=32usize {
            let schema: Vec<ScalarType> = (0..ncols)
                .map(|i| all_types[(i * 7 + ncols) % all_types.len()])
                .collect();
            assert_eq!(
                max_capacity(&schema),
                max_capacity_reference(&schema),
                "ncols {ncols}"
            );
        }

        let (b0, lay, _) = sample_fragmented_leaf(0x7265_6d6f_0001);
        let mut bp = b0.clone();
        let mut br = b0;
        while count(&bp[..]) > 0 {
            let pos = count(&bp[..]) / 2;
            leaf_remove(&mut bp[..], &lay, pos);
            leaf_remove_reference(&mut br[..], &lay, pos);
            assert_eq!(&bp[..], &br[..], "remaining {}", count(&bp[..]));
        }
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_leaf_max_capacity() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 2_000;
        const SIGN_ALPHA_HALF: f64 = 0.025;
        const FLIP_LIMIT: f64 = 1.50;

        let schema = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::F64,
            ScalarType::Bool,
            ScalarType::Text,
            ScalarType::Bytes,
            ScalarType::U64,
            ScalarType::Text,
        ];

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(max_capacity_reference(black_box(&schema)));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(max_capacity(black_box(&schema)));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(max_capacity(black_box(&schema)));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(max_capacity_reference(black_box(&schema)));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        let mid = ratios.len() / 2;
        let mut cdf = 0.0;
        let mut choose = 1.0;
        let mut k = 0usize;
        for j in 0..ratios.len() {
            cdf += choose * 0.5f64.powi(ratios.len() as i32);
            if cdf > SIGN_ALPHA_HALF {
                break;
            }
            k = j + 1;
            choose = choose * (ratios.len() - j) as f64 / (j + 1) as f64;
        }
        let i = k.saturating_sub(1).min(mid);
        let (ci_lo, ci_hi) = (ratios[i], ratios[ratios.len() - 1 - i]);
        println!(
            "ABBA leaf_max_capacity: median {:.3}x [{ci_lo:.3}x, {ci_hi:.3}x]",
            ratios[mid]
        );
        assert!(
            ci_hi <= FLIP_LIMIT,
            "ABBA 95% upper bound {ci_hi:.3}x exceeds {FLIP_LIMIT:.2}x"
        );
    }

    fn leaf_insert_reference(b: &mut [u8], lay: &LeafLayout, pos: usize, e: &Entry) -> bool {
        let n = count(b);
        if n >= lay.c {
            return false;
        }
        let need = var_bytes(e);
        if heap_start(b) - lay.end < need {
            if heap_start(b) - lay.end + leaf_garbage(b, lay) < need {
                return false;
            }
            leaf_compact(b, lay);
        }
        let Some(slot) = (0..lay.c).find(|&s| !bit(b, lay.used, s)) else {
            return false;
        };
        let top = write_entries(b, lay, &[slot as u64], &[e], heap_start(b));
        set_free_offset(b, top);
        b.copy_within(
            lay.dir + DIR_ENTRY_BYTES * pos..lay.dir + DIR_ENTRY_BYTES * n,
            lay.dir + DIR_ENTRY_BYTES * (pos + 1),
        );
        wr16(b, lay.dir + DIR_ENTRY_BYTES * pos, slot as u16);
        set_count(b, n + 1);
        true
    }

    #[test]
    fn leaf_insert_matches_rust() {
        let types = [ScalarType::U64, ScalarType::Text, ScalarType::Bytes];
        let mut entries = Vec::new();
        for i in 0..8u64 {
            entries.push(Entry {
                key: Key {
                    rowid: i * 10,
                    inv_ts: 100 - i,
                },
                tomb: false,
                values: vec![
                    Value::U64(i * 3),
                    Value::Text(format!("row-{i}")),
                    Value::Bytes(vec![i as u8; (i as usize % 5) + 1]),
                ],
            });
        }
        let mut bp = new_page();
        assert!(leaf_build(&mut bp[..], 1, &types, &entries, 16));
        let lay = layout_of(&bp[..]).unwrap();
        // Remove a couple entries to exercise slot reuse and compaction.
        leaf_remove(&mut bp[..], &lay, 2);
        leaf_remove(&mut bp[..], &lay, 4);
        let mut br = bp.clone();

        for i in 0..6u64 {
            let e = Entry {
                key: Key {
                    rowid: i * 10 + 5,
                    inv_ts: 50,
                },
                tomb: i == 3,
                values: vec![
                    Value::U64(99 + i),
                    Value::Text("inserted-text".into()),
                    Value::Bytes(vec![0xab; 12]),
                ],
            };
            let pos = (i as usize * 3) % (count(&bp[..]) + 1);
            let rp = leaf_insert(&mut bp[..], &lay, pos, &e);
            let rr = leaf_insert_reference(&mut br[..], &lay, pos, &e);
            assert_eq!(rp, rr);
            assert_eq!(&bp[..], &br[..], "step {i}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_leaf_insert() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 500;

        let types = [ScalarType::U64, ScalarType::Text, ScalarType::Bytes];
        let seed_entries: Vec<Entry> = (0..6u64)
            .map(|i| Entry {
                key: Key {
                    rowid: i * 10,
                    inv_ts: 100,
                },
                tomb: false,
                values: vec![
                    Value::U64(i),
                    Value::Text(format!("item-{i}")),
                    Value::Bytes(vec![i as u8; 8]),
                ],
            })
            .collect();
        let mut base = new_page();
        assert!(leaf_build(&mut base[..], 1, &types, &seed_entries, 32));
        let lay = layout_of(&base[..]).unwrap();
        let ins = Entry {
            key: Key {
                rowid: 25,
                inv_ts: 99,
            },
            tomb: false,
            values: vec![
                Value::U64(42),
                Value::Text("hello-world".into()),
                Value::Bytes(vec![1, 2, 3, 4]),
            ],
        };

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let mut bp = base.clone();
            let mut br = base.clone();

            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br[..].copy_from_slice(&base[..]);
                black_box(leaf_insert_reference(black_box(&mut br[..]), &lay, 3, &ins));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp[..].copy_from_slice(&base[..]);
                black_box(leaf_insert(black_box(&mut bp[..]), &lay, 3, &ins));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp[..].copy_from_slice(&base[..]);
                black_box(leaf_insert(black_box(&mut bp[..]), &lay, 3, &ins));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br[..].copy_from_slice(&base[..]);
                black_box(leaf_insert_reference(black_box(&mut br[..]), &lay, 3, &ins));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        let mid = ratios.len() / 2;
        println!("ABBA leaf_insert: median {:.3}x", ratios[mid]);
    }

    fn leaf_build_rust_reference(
        b: &mut [u8],
        id: u64,
        types: &[ScalarType],
        entries: &[Entry],
        max_entries: usize,
    ) -> bool {
        let n = entries.len();
        let var: usize = entries.iter().map(var_bytes).sum();
        let ceiling = max_capacity(types).min(max_entries);
        if n > ceiling {
            return false;
        }
        let mut c = (n + n / 2 + LEAF_BUILD_SPARE).min(ceiling).max(n.max(1));
        while c > n.max(1) && leaf_layout(types, c).end + var > PAGE_SIZE {
            c -= 1;
        }
        let lay = leaf_layout(types, c);
        if lay.end + var > PAGE_SIZE {
            return false;
        }
        let sib = if kind(b) == KIND_LEAF { sibling(b) } else { 0 };
        format(b, id, KIND_LEAF, LEAF_LEVEL);
        set_sibling(b, sib);
        wr16(b, LEAF_NCOLS_AT, types.len() as u16);
        for (i, &t) in types.iter().enumerate() {
            b[LEAF_TYPES_AT + i] = type_tag(t);
        }
        wr16(b, LEAF_CAPACITY_AT, c as u16);
        let slots: Vec<u64> = (0..n as u64).collect();
        let refs: Vec<&Entry> = entries.iter().collect();
        let top = write_entries(b, &lay, &slots, &refs, PAGE_SIZE);
        for pos in 0..n {
            wr16(b, lay.dir + DIR_ENTRY_BYTES * pos, pos as u16);
        }
        set_count(b, n);
        set_free_offset(b, top);
        true
    }

    #[test]
    fn leaf_build_matches_rust() {
        let types = [ScalarType::U64, ScalarType::Text, ScalarType::Bytes];
        let entries: Vec<Entry> = (0..8u64)
            .map(|i| Entry {
                key: Key {
                    rowid: i * 10,
                    inv_ts: 100 - i,
                },
                tomb: i == 5,
                values: vec![
                    Value::U64(i * 3),
                    Value::Text(format!("row-{i}")),
                    Value::Bytes(vec![i as u8; 6]),
                ],
            })
            .collect();
        let mut bp = new_page();
        let mut br = new_page();
        assert!(leaf_build(&mut bp[..], 42, &types, &entries, 32));
        assert!(leaf_build_rust_reference(
            &mut br[..],
            42,
            &types,
            &entries,
            32
        ));
        assert_eq!(&bp[..], &br[..], "initial build");

        // Rebuild preserving existing right sibling.
        set_sibling(&mut bp[..], 77);
        set_sibling(&mut br[..], 77);
        assert!(leaf_build(&mut bp[..], 42, &types, &entries[..3], 32));
        assert!(leaf_build_rust_reference(
            &mut br[..],
            42,
            &types,
            &entries[..3],
            32
        ));
        assert_eq!(&bp[..], &br[..], "rebuild preserving sibling");

        // Overflow returns false.
        assert!(!leaf_build(&mut bp[..], 42, &types, &entries, 4));
        assert!(!leaf_build_rust_reference(
            &mut br[..],
            42,
            &types,
            &entries,
            4
        ));
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_leaf_build() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 500;

        let types = [ScalarType::U64, ScalarType::Text, ScalarType::Bytes];
        let entries: Vec<Entry> = (0..8u64)
            .map(|i| Entry {
                key: Key {
                    rowid: i * 10,
                    inv_ts: 100,
                },
                tomb: false,
                values: vec![
                    Value::U64(i),
                    Value::Text(format!("item-{i}")),
                    Value::Bytes(vec![i as u8; 8]),
                ],
            })
            .collect();
        let mut bp = new_page();
        let mut br = new_page();
        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(leaf_build_rust_reference(
                    black_box(&mut br[..]),
                    1,
                    &types,
                    &entries,
                    32,
                ));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(leaf_build(black_box(&mut bp[..]), 1, &types, &entries, 32));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(leaf_build(black_box(&mut bp[..]), 1, &types, &entries, 32));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(leaf_build_rust_reference(
                    black_box(&mut br[..]),
                    1,
                    &types,
                    &entries,
                    32,
                ));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!("ABBA leaf_build: median {:.3}x", ratios[ratios.len() / 2]);
    }
}

#[cfg(test)]
mod internal_differential {
    use super::*;

    fn internal_insert_reference(b: &mut [u8], pos: usize, key: Key, right: u64) {
        let n = count(b);
        let ks = KEY_OFF + KEY_BYTES * pos;
        b.copy_within(ks..KEY_OFF + KEY_BYTES * n, ks + KEY_BYTES);
        key.write(b, ks);
        let cs = CHILD_OFF + CHILD_BYTES * (pos + 1);
        b.copy_within(cs..CHILD_OFF + CHILD_BYTES * (n + 1), cs + CHILD_BYTES);
        wr32(b, cs, right as u32);
        set_count(b, n + 1);
    }

    fn internal_remove_reference(b: &mut [u8], i: usize) {
        let n = count(b);
        let k = i.saturating_sub(1);
        b.copy_within(
            KEY_OFF + KEY_BYTES * (k + 1)..KEY_OFF + KEY_BYTES * n,
            KEY_OFF + KEY_BYTES * k,
        );
        b[KEY_OFF + KEY_BYTES * (n - 1)..KEY_OFF + KEY_BYTES * n].fill(0);
        b.copy_within(
            CHILD_OFF + CHILD_BYTES * (i + 1)..CHILD_OFF + CHILD_BYTES * (n + 1),
            CHILD_OFF + CHILD_BYTES * i,
        );
        b[CHILD_OFF + CHILD_BYTES * n..CHILD_OFF + CHILD_BYTES * (n + 1)].fill(0);
        set_count(b, n - 1);
    }

    #[test]
    fn internal_insert_remove_matches_rust() {
        let mut bp = new_page();
        let children = [10u64, 20, 30, 40];
        let keys = [
            Key {
                rowid: 100,
                inv_ts: 50,
            },
            Key {
                rowid: 200,
                inv_ts: 40,
            },
            Key {
                rowid: 300,
                inv_ts: 30,
            },
        ];
        internal_build(&mut bp[..], 7, 1, &children, &keys);
        let mut br = bp.clone();

        for &(pos, rowid, inv_ts, right) in &[
            (0usize, 50u64, 60u64, 15u64),
            (2, 150, 45, 25),
            (5, 400, 10, 50),
        ] {
            let k = Key { rowid, inv_ts };
            internal_insert(&mut bp[..], pos, k, right);
            internal_insert_reference(&mut br[..], pos, k, right);
            assert_eq!(&bp[..], &br[..], "insert pos={pos}");
        }

        for &idx in &[0usize, 2, 3, 1, 0, 0] {
            internal_remove(&mut bp[..], idx);
            internal_remove_reference(&mut br[..], idx);
            assert_eq!(&bp[..], &br[..], "remove idx={idx}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_internal_insert() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 2000;

        let mut base = new_page();
        let children: Vec<u64> = (0..17u64).map(|i| i + 100).collect();
        let keys: Vec<Key> = (0..16u64)
            .map(|i| Key {
                rowid: i * 10,
                inv_ts: 100,
            })
            .collect();
        internal_build(&mut base[..], 7, 1, &children, &keys);
        let ins_key = Key {
            rowid: 85,
            inv_ts: 99,
        };

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let mut bp = base.clone();
            let mut br = base.clone();

            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br[..].copy_from_slice(&base[..]);
                internal_insert_reference(black_box(&mut br[..]), 8, ins_key, 999);
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp[..].copy_from_slice(&base[..]);
                internal_insert(black_box(&mut bp[..]), 8, ins_key, 999);
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp[..].copy_from_slice(&base[..]);
                internal_insert(black_box(&mut bp[..]), 8, ins_key, 999);
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br[..].copy_from_slice(&base[..]);
                internal_insert_reference(black_box(&mut br[..]), 8, ins_key, 999);
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA internal_insert: median {:.3}x",
            ratios[ratios.len() / 2]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_internal_remove() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 2000;

        let mut base = new_page();
        let children: Vec<u64> = (0..17u64).map(|i| i + 100).collect();
        let keys: Vec<Key> = (0..16u64)
            .map(|i| Key {
                rowid: i * 10,
                inv_ts: 100,
            })
            .collect();
        internal_build(&mut base[..], 7, 1, &children, &keys);

        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let mut bp = base.clone();
            let mut br = base.clone();

            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br[..].copy_from_slice(&base[..]);
                internal_remove_reference(black_box(&mut br[..]), 8);
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp[..].copy_from_slice(&base[..]);
                internal_remove(black_box(&mut bp[..]), 8);
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                bp[..].copy_from_slice(&base[..]);
                internal_remove(black_box(&mut bp[..]), 8);
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                br[..].copy_from_slice(&base[..]);
                internal_remove_reference(black_box(&mut br[..]), 8);
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA internal_remove: median {:.3}x",
            ratios[ratios.len() / 2]
        );
    }

    fn internal_build_reference(b: &mut [u8], id: u64, lvl: u8, children: &[u64], keys: &[Key]) {
        format(b, id, KIND_INTERNAL, lvl);
        for (i, &c) in children.iter().enumerate() {
            wr32(b, CHILD_OFF + CHILD_BYTES * i, c as u32);
        }
        for (i, &k) in keys.iter().enumerate() {
            k.write(b, KEY_OFF + KEY_BYTES * i);
        }
        set_count(b, keys.len());
    }

    fn internal_set_key_reference(b: &mut [u8], i: usize, key: Key) {
        key.write(b, KEY_OFF + KEY_BYTES * i);
    }

    #[test]
    fn internal_build_and_set_key_match_rust() {
        let mut bp = new_page();
        let mut br = new_page();
        let children = [10u64, 20, 30, 40, 50];
        let keys = [
            Key {
                rowid: 100,
                inv_ts: 50,
            },
            Key {
                rowid: 200,
                inv_ts: 40,
            },
            Key {
                rowid: 300,
                inv_ts: 30,
            },
            Key {
                rowid: 400,
                inv_ts: 20,
            },
        ];
        internal_build(&mut bp[..], 7, 2, &children, &keys);
        internal_build_reference(&mut br[..], 7, 2, &children, &keys);
        assert_eq!(&bp[..], &br[..], "internal_build");

        let new_key = Key {
            rowid: 250,
            inv_ts: 35,
        };
        internal_set_key(&mut bp[..], 2, new_key);
        internal_set_key_reference(&mut br[..], 2, new_key);
        assert_eq!(&bp[..], &br[..], "internal_set_key");
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_internal_build() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 500;

        let children: Vec<u64> = (0..17u64).map(|i| i + 100).collect();
        let keys: Vec<Key> = (0..16u64)
            .map(|i| Key {
                rowid: i * 10,
                inv_ts: 100,
            })
            .collect();
        let mut bp = new_page();
        let mut br = new_page();
        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_build_reference(black_box(&mut br[..]), 7, 1, &children, &keys);
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_build(black_box(&mut bp[..]), 7, 1, &children, &keys);
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_build(black_box(&mut bp[..]), 7, 1, &children, &keys);
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_build_reference(black_box(&mut br[..]), 7, 1, &children, &keys);
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA internal_build: median {:.3}x",
            ratios[ratios.len() / 2]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_internal_set_key() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 50_000;

        let children: Vec<u64> = (0..17u64).map(|i| i + 100).collect();
        let keys: Vec<Key> = (0..16u64)
            .map(|i| Key {
                rowid: i * 10,
                inv_ts: 100,
            })
            .collect();
        let mut bp = new_page();
        internal_build(&mut bp[..], 7, 1, &children, &keys);
        let mut br = bp.clone();
        let k = Key {
            rowid: 85,
            inv_ts: 99,
        };
        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_set_key_reference(black_box(&mut br[..]), 8, k);
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_set_key(black_box(&mut bp[..]), 8, k);
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_set_key(black_box(&mut bp[..]), 8, k);
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                internal_set_key_reference(black_box(&mut br[..]), 8, k);
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA internal_set_key: median {:.3}x",
            ratios[ratios.len() / 2]
        );
    }

    fn leaf_layout_reference(types: &[ScalarType], c: usize) -> LeafLayout {
        let mut at = LEAF_TYPES_AT + types.len();
        at += at % DIR_ENTRY_BYTES;
        let dir = at;
        at += DIR_ENTRY_BYTES * c;
        let used = at;
        at += bitmap(c);
        let keys = at;
        at += KEY_BYTES * c;
        let tomb = at;
        at += TOMB_BYTES * c;
        let mut cols = Vec::with_capacity(types.len());
        for &t in types {
            let nulls = at;
            at += bitmap(c);
            let s = store_of(t);
            let data = at;
            at += c * match s {
                Store::Fixed(w) => w,
                Store::Var => VAR_CELL_BYTES,
            };
            cols.push((nulls, data, s));
        }
        LeafLayout {
            c,
            types: types.to_vec(),
            dir,
            used,
            keys,
            tomb,
            cols,
            end: at,
        }
    }

    #[test]
    fn vesper_leaf_layout_matches_reference() {
        let all_types = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::F64,
            ScalarType::Bool,
            ScalarType::Text,
            ScalarType::Bytes,
        ];
        for ncols in 1..=all_types.len() {
            let types = &all_types[..ncols];
            for c in [1usize, 7, 8, 9, 16, 63, 64, 250] {
                let port = leaf_layout(types, c);
                let ref_lay = leaf_layout_reference(types, c);
                assert_eq!(port.c, ref_lay.c);
                assert_eq!(port.types, ref_lay.types);
                assert_eq!(port.dir, ref_lay.dir);
                assert_eq!(port.used, ref_lay.used);
                assert_eq!(port.keys, ref_lay.keys);
                assert_eq!(port.tomb, ref_lay.tomb);
                assert_eq!(port.cols, ref_lay.cols);
                assert_eq!(port.end, ref_lay.end);
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_leaf_layout() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        const WARMUP: usize = 3;
        let types = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::Bool,
            ScalarType::Text,
        ];
        let mut ratios = Vec::with_capacity(EPOCHS);
        for epoch in 0..(WARMUP + EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ITERS {
                black_box(leaf_layout_reference(black_box(&types), 64));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ITERS {
                black_box(leaf_layout(black_box(&types), 64));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ITERS {
                black_box(leaf_layout(black_box(&types), 64));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ITERS {
                black_box(leaf_layout_reference(black_box(&types), 64));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA leaf_layout: median {:.3}x [{:.3}, {:.3}]",
            ratios[ratios.len() / 2],
            ratios[0],
            ratios[ratios.len() - 1]
        );
    }

    fn entry_bytes_reference(types: &[ScalarType], e: &Entry) -> usize {
        let fixed: usize = types
            .iter()
            .map(|&t| match store_of(t) {
                Store::Fixed(w) => w,
                Store::Var => VAR_CELL_BYTES,
            })
            .sum();
        DIR_ENTRY_BYTES + KEY_BYTES + TOMB_BYTES + fixed + 1 + types.len() + var_bytes(e)
    }

    #[test]
    fn vesper_entry_bytes_matches_reference() {
        let types = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::F64,
            ScalarType::Bool,
            ScalarType::Text,
            ScalarType::Bytes,
        ];
        let e = Entry {
            key: Key::version(1, 2),
            tomb: false,
            values: vec![
                Value::U64(10),
                Value::I64(-5),
                Value::F64(1.5),
                Value::Bool(true),
                Value::Text("hello".into()),
                Value::Bytes(vec![1, 2, 3]),
            ],
        };
        assert_eq!(entry_bytes(&types, &e), entry_bytes_reference(&types, &e));
        let empty = Entry {
            key: Key::version(2, 3),
            tomb: true,
            values: Vec::new(),
        };
        assert_eq!(
            entry_bytes(&[ScalarType::U64], &empty),
            entry_bytes_reference(&[ScalarType::U64], &empty)
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_entry_bytes() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        const WARMUP: usize = 3;
        let types = [
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::Bool,
            ScalarType::Text,
        ];
        let e = Entry {
            key: Key::version(1, 2),
            tomb: false,
            values: vec![
                Value::U64(10),
                Value::I64(-5),
                Value::Bool(true),
                Value::Text("hello".into()),
            ],
        };
        let mut ratios = Vec::with_capacity(EPOCHS);
        for epoch in 0..(WARMUP + EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ITERS {
                black_box(entry_bytes_reference(black_box(&types), black_box(&e)));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ITERS {
                black_box(entry_bytes(black_box(&types), black_box(&e)));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ITERS {
                black_box(entry_bytes(black_box(&types), black_box(&e)));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ITERS {
                black_box(entry_bytes_reference(black_box(&types), black_box(&e)));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA entry_bytes: median {:.3}x [{:.3}, {:.3}]",
            ratios[ratios.len() / 2],
            ratios[0],
            ratios[ratios.len() - 1]
        );
    }

    fn check_structure_reference(b: &Page, id: u64) -> StoreResult<()> {
        if page_id(b) != id {
            return Err(corrupt(format!("page {id} holds page id {}", page_id(b))));
        }
        match kind(b) {
            KIND_META if id == META_PAGE => Meta::decode(b).map(drop),
            KIND_FSM if id == FSM_PAGE => decode_fsm(b).map(drop),
            KIND_INTERNAL if id > FSM_PAGE => check_internal(b),
            KIND_LEAF if id > FSM_PAGE => leaf_decode(b).map(drop),
            KIND_UNUSED if id > FSM_PAGE => Ok(()),
            k => Err(corrupt(format!("page {id} has unexpected kind {k}"))),
        }
    }

    #[test]
    fn vesper_check_structure_matches_reference() {
        let mut p = new_page();
        format(&mut *p, 2, KIND_UNUSED, 0);
        assert_eq!(
            check_structure(&p, 2).is_ok(),
            check_structure_reference(&p, 2).is_ok()
        );
        assert_eq!(
            check_structure(&p, 3).err().map(|e| e.to_string()),
            check_structure_reference(&p, 3)
                .err()
                .map(|e| e.to_string())
        );
        format(&mut *p, 0, KIND_LEAF, 0);
        assert_eq!(
            check_structure(&p, 0).err().map(|e| e.to_string()),
            check_structure_reference(&p, 0)
                .err()
                .map(|e| e.to_string())
        );
        format(&mut *p, 5, KIND_INTERNAL, 1);
        internal_build(&mut *p, 5, 1, &[6, 7], &[Key::version(1, 10)]);
        assert_eq!(
            check_structure(&p, 5).is_ok(),
            check_structure_reference(&p, 5).is_ok()
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_check_structure() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        const WARMUP: usize = 3;
        let mut p = new_page();
        format(&mut *p, 2, KIND_UNUSED, 0);
        let mut ratios = Vec::with_capacity(EPOCHS);
        for epoch in 0..(WARMUP + EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ITERS {
                let _ = black_box(check_structure_reference(black_box(&p), 2));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ITERS {
                let _ = black_box(check_structure(black_box(&p), 2));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ITERS {
                let _ = black_box(check_structure(black_box(&p), 2));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ITERS {
                let _ = black_box(check_structure_reference(black_box(&p), 2));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA check_structure: median {:.3}x [{:.3}, {:.3}]",
            ratios[ratios.len() / 2],
            ratios[0],
            ratios[ratios.len() - 1]
        );
    }

    #[test]
    fn vesper_leaf_types_matches_reference() {
        let mut p = new_page();
        assert_eq!(leaf_types(&*p).is_err(), leaf_types_reference(&*p).is_err());
        wr16(&mut *p, LEAF_NCOLS_AT, (LEAF_MAX_COLS + 1) as u16);
        assert_eq!(leaf_types(&*p).is_err(), leaf_types_reference(&*p).is_err());
        wr16(&mut *p, LEAF_NCOLS_AT, 4);
        p[LEAF_TYPES_AT] = TAG_U64;
        p[LEAF_TYPES_AT + 1] = TAG_I64;
        p[LEAF_TYPES_AT + 2] = TAG_TEXT;
        p[LEAF_TYPES_AT + 3] = TAG_BYTES;
        assert_eq!(leaf_types(&*p).unwrap(), leaf_types_reference(&*p).unwrap());
        p[LEAF_TYPES_AT + 2] = 99;
        assert_eq!(leaf_types(&*p).is_err(), leaf_types_reference(&*p).is_err());
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_leaf_types() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let mut p = new_page();
        wr16(&mut *p, LEAF_NCOLS_AT, 6);
        for (i, t) in [TAG_U64, TAG_I64, TAG_F64, TAG_BOOL, TAG_TEXT, TAG_BYTES]
            .into_iter()
            .enumerate()
        {
            p[LEAF_TYPES_AT + i] = t;
        }
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(leaf_types(black_box(&*p)));
        };
        let rust = || {
            let _ = black_box(leaf_types_reference(black_box(&*p)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::leaf_types port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_internal_parts_matches_reference() {
        let mut p = new_page();
        let children = [10u64, 20, 30, 40, 50];
        let keys = [
            Key::version(1, 100),
            Key::version(2, 200),
            Key::version(3, 300),
            Key::version(4, 400),
        ];
        internal_build(&mut *p, 7, 1, &children, &keys);
        assert_eq!(internal_parts(&*p), internal_parts_reference(&*p));
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_internal_parts() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 2000;
        const EPOCHS: usize = 15;
        let mut p = new_page();
        let children: Vec<u64> = (10..35).collect();
        let keys: Vec<Key> = (0..24).map(|i| Key::version(i + 1, 1000 - i)).collect();
        internal_build(&mut *p, 7, 1, &children, &keys);
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(internal_parts(black_box(&*p)));
        };
        let rust = || {
            let _ = black_box(internal_parts_reference(black_box(&*p)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::internal_parts port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_format_matches_reference() {
        for &(id, k, lvl) in &[
            (0, KIND_META, 0),
            (1, KIND_FSM, 0),
            (42, KIND_LEAF, 0),
            (u64::MAX, KIND_INTERNAL, 3),
        ] {
            let mut a = vec![0xAAu8; PAGE_SIZE];
            let mut b = vec![0x55u8; PAGE_SIZE];
            format(&mut a, id, k, lvl);
            format_reference(&mut b, id, k, lvl);
            assert_eq!(a, b);
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_format() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 5000;
        const EPOCHS: usize = 11;
        let mut p_port = new_page();
        let mut p_rust = new_page();
        let time = |f: &mut dyn FnMut()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let a1 = time(&mut || format(black_box(&mut *p_port), 42, KIND_INTERNAL, 2));
            let b1 = time(&mut || format_reference(black_box(&mut *p_rust), 42, KIND_INTERNAL, 2));
            let b2 = time(&mut || format_reference(black_box(&mut *p_rust), 42, KIND_INTERNAL, 2));
            let a2 = time(&mut || format(black_box(&mut *p_port), 42, KIND_INTERNAL, 2));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::format port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_internal_child_and_key_match_reference() {
        let mut p = new_page();
        let children = [10u64, 20, 30, 40, 50];
        let keys = [
            Key::version(1, 100),
            Key::version(5, 200),
            Key::version(5, 50),
            Key::version(99, u64::MAX - 1),
        ];
        internal_build(&mut *p, 7, 1, &children, &keys);
        for i in 0..children.len() {
            assert_eq!(child(&*p, i), child_reference(&*p, i));
        }
        for i in 0..keys.len() {
            assert_eq!(internal_key(&*p, i), internal_key_reference(&*p, i));
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_internal_child() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut p = new_page();
        let children: Vec<u64> = (10..210).collect();
        let keys: Vec<Key> = (0..199).map(|i| Key::version(i as u64, 1000)).collect();
        internal_build(&mut *p, 7, 1, &children, &keys);
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(child(black_box(&*p), 100));
        };
        let rust = || {
            let _ = black_box(child_reference(black_box(&*p), 100));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::child port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_internal_key() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut p = new_page();
        let children: Vec<u64> = (10..210).collect();
        let keys: Vec<Key> = (0..199).map(|i| Key::version(i as u64, 1000)).collect();
        internal_build(&mut *p, 7, 1, &children, &keys);
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(internal_key(black_box(&*p), 100));
        };
        let rust = || {
            let _ = black_box(internal_key_reference(black_box(&*p), 100));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::internal_key port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_seal_and_check_disk_match_reference() {
        let mut p1 = new_page();
        let mut p2 = new_page();
        format(&mut *p1, 5, KIND_INTERNAL, 1);
        internal_build(&mut *p1, 5, 1, &[6, 7], &[Key::version(1, 10)]);
        *p2 = *p1;
        seal(&mut p1);
        seal_reference(&mut p2);
        assert_eq!(*p1, *p2);
        assert_eq!(
            check_disk(&p1, 5).is_ok(),
            check_disk_reference(&p1, 5).is_ok()
        );
        assert_eq!(
            check_disk(&p1, 6).err().map(|e| e.to_string()),
            check_disk_reference(&p1, 6).err().map(|e| e.to_string())
        );
        p1[100] ^= 1;
        assert_eq!(
            check_disk(&p1, 5).err().map(|e| e.to_string()),
            check_disk_reference(&p1, 5).err().map(|e| e.to_string())
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_seal() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 2000;
        const EPOCHS: usize = 11;
        let mut p_port = new_page();
        let mut p_rust = new_page();
        format(&mut *p_port, 5, KIND_INTERNAL, 1);
        *p_rust = *p_port;
        let time = |f: &mut dyn FnMut()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let a1 = time(&mut || seal(black_box(&mut p_port)));
            let b1 = time(&mut || seal_reference(black_box(&mut p_rust)));
            let b2 = time(&mut || seal_reference(black_box(&mut p_rust)));
            let a2 = time(&mut || seal(black_box(&mut p_port)));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::seal port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_check_disk() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 2000;
        const EPOCHS: usize = 11;
        let mut p = new_page();
        format(&mut *p, 5, KIND_INTERNAL, 1);
        internal_build(&mut *p, 5, 1, &[6, 7], &[Key::version(1, 10)]);
        seal(&mut p);
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(check_disk(black_box(&p), 5));
        };
        let rust = || {
            let _ = black_box(check_disk_reference(black_box(&p), 5));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::check_disk port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_type_tag_and_tag_type_match_reference() {
        for &s in &[
            ScalarType::U64,
            ScalarType::I64,
            ScalarType::F64,
            ScalarType::Bool,
            ScalarType::Text,
            ScalarType::Bytes,
        ] {
            assert_eq!(type_tag(s), type_tag_reference(s));
        }
        for t in 0u8..=10u8 {
            assert_eq!(tag_type(t), tag_type_reference(t));
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_type_tag() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(type_tag(black_box(ScalarType::Text)));
        };
        let rust = || {
            let _ = black_box(type_tag_reference(black_box(ScalarType::Text)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::type_tag port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_tag_type() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box(tag_type(black_box(TAG_TEXT)));
        };
        let rust = || {
            let _ = black_box(tag_type_reference(black_box(TAG_TEXT)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::tag_type port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_header_accessors_match_reference() {
        let mut p1 = new_page();
        let mut p2 = new_page();
        format(&mut *p1, 42, KIND_LEAF, 2);
        *p2 = *p1;
        set_page_lsn(&mut *p1, 987654321);
        set_page_lsn_reference(&mut *p2, 987654321);
        set_sibling(&mut *p1, 123);
        set_sibling_reference(&mut *p2, 123);
        assert_eq!(*p1, *p2);
        assert_eq!(page_lsn(&*p1), page_lsn_reference(&*p1));
        assert_eq!(kind(&*p1), kind_reference(&*p1));
        assert_eq!(level(&*p1), level_reference(&*p1));
        assert_eq!(sibling(&*p1), sibling_reference(&*p1));
        assert_eq!(count(&*p1), count_reference(&*p1));
        assert_eq!(free_offset(&*p1), free_offset_reference(&*p1));
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_header_accessors() {
        use std::hint::black_box;
        use std::time::Instant;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut p = new_page();
        format(&mut *p, 42, KIND_LEAF, 2);
        set_page_lsn(&mut *p, 987654321);
        set_sibling(&mut *p, 123);
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = black_box((
                page_lsn(black_box(&*p)),
                kind(black_box(&*p)),
                sibling(black_box(&*p)),
                free_offset(black_box(&*p)),
            ));
        };
        let rust = || {
            let _ = black_box((
                page_lsn_reference(black_box(&*p)),
                kind_reference(black_box(&*p)),
                sibling_reference(black_box(&*p)),
                free_offset_reference(black_box(&*p)),
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "store_pages::hdr_accessors port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod vesper_catalog_differential;

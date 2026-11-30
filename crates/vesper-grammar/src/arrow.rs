//! Actual Arrow primitive signed-i64 values/validity validation. This accepts
//! explicit FieldNode/Buffer descriptors over a borrowed body, not IPC envelopes,
//! compression, dictionaries, child arrays, offsets, DMA or typed pointer casts.
use crate::Result;
use crate::port;
use core::ops::Range;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferDesc {
    pub offset_bytes: i64,
    pub byte_length: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldNode {
    pub row_length: i64,
    pub null_count: i64,
}
fn pair(bytes: &[u8]) -> Result<(i64, i64)> {
    let p = port::vesper::ar_from_wire(bytes).map_err(port::error)?;
    Ok((p.a as i64, p.b as i64))
}
impl BufferDesc {
    pub fn from_wire(bytes: &[u8]) -> Result<Self> {
        let (offset_bytes, byte_length) = pair(bytes)?;
        Ok(Self {
            offset_bytes,
            byte_length,
        })
    }
}
impl FieldNode {
    pub fn from_wire(bytes: &[u8]) -> Result<Self> {
        let (row_length, null_count) = pair(bytes)?;
        Ok(Self {
            row_length,
            null_count,
        })
    }
}

/// Explicit host validation profiles. Relative offsets do not imply actual host
/// pointer alignment. HostAddress64 checks both, but establishes no DMA capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlignmentProfile {
    ByteCopy,
    Relative8,
    Relative64,
    HostAddress64,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_body_bytes: usize,
    pub max_rows: usize,
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: 16 * 1024 * 1024,
            max_rows: 1024 * 1024,
            max_work: 16 * 1024 * 1024,
        }
    }
}
/// Descriptor arithmetic helper; it cannot publish a validated column.
pub fn checked_buffer_range(
    total_body_bytes: u64,
    descriptor: BufferDesc,
    alignment: usize,
) -> Result<Range<usize>> {
    let p = port::vesper::ar_checked_buffer_range(
        total_body_bytes,
        descriptor.offset_bytes as u64,
        descriptor.byte_length as u64,
        alignment as u64,
    )
    .map_err(port::error)?;
    Ok(p.a as usize..p.b as usize)
}

#[derive(Clone, Copy, Debug)]
pub struct I64Column<'a> {
    values: &'a [u8],
    validity: Option<&'a [u8]>,
    rows: usize,
    nulls: usize,
}
impl<'a> I64Column<'a> {
    /// Requires known null count (negative/unknown counts unsupported). Values
    /// length is exactly rows*8. A present bitmap may have padding bytes/bits;
    /// only row bits count. Empty bitmap is permitted iff null_count is zero.
    pub fn validate(
        body: &'a [u8],
        node: FieldNode,
        validity: BufferDesc,
        values: BufferDesc,
        profile: AlignmentProfile,
        limits: Limits,
    ) -> Result<Self> {
        let request = port::vesper::ArReq {
            row_length: node.row_length as u64,
            null_count: node.null_count as u64,
            validity_offset: validity.offset_bytes as u64,
            validity_length: validity.byte_length as u64,
            values_offset: values.offset_bytes as u64,
            values_length: values.byte_length as u64,
            profile: profile as u64,
            body_address: body.as_ptr() as usize as u64,
            max_body_bytes: limits.max_body_bytes as u64,
            max_rows: limits.max_rows as u64,
            max_work: limits.max_work as u64,
        };
        let c = port::vesper::ar_validate(body, request).map_err(port::error)?;
        Ok(Self::from_parts(body, c))
    }
    /// A column the port validated, from its ranges of `body`.
    pub(crate) fn from_parts(body: &'a [u8], c: port::vesper::ArCol) -> Self {
        Self {
            values: &body[c.values_start as usize..c.values_end as usize],
            validity: c
                .has_validity
                .then(|| &body[c.validity_start as usize..c.validity_end as usize]),
            rows: c.rows as usize,
            nulls: c.nulls as usize,
        }
    }
    pub fn len(self) -> usize {
        self.rows
    }
    pub fn is_empty(self) -> bool {
        self.rows == 0
    }
    pub fn null_count(self) -> usize {
        self.nulls
    }
    pub fn values_bytes(self) -> &'a [u8] {
        self.values
    }
    pub fn validity_bytes(self) -> Option<&'a [u8]> {
        self.validity
    }
    pub fn get(self, row: usize) -> Option<Option<i64>> {
        let p = port::vesper::ar_get(
            self.values,
            self.validity.unwrap_or(&[]),
            self.validity.is_some(),
            self.rows as u64,
            row as u64,
        );
        match p.a {
            0 => None,
            1 => Some(None),
            _ => Some(Some(p.b as i64)),
        }
    }
    /// Sequential checked arithmetic; intermediate overflow fails even if a later
    /// value could cancel it. Empty/all-null columns produce None, not zero.
    pub fn checked_sum(self, max_work: usize) -> Result<Option<i64>> {
        let p = port::vesper::ar_checked_sum(
            self.values,
            self.validity.unwrap_or(&[]),
            self.validity.is_some(),
            self.rows as u64,
            max_work as u64,
        )
        .map_err(port::error)?;
        Ok((p.a == 1).then_some(p.b as i64))
    }
}

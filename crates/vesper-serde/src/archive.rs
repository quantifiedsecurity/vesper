//! Versioned scalar relative-pointer archive, schema 1 (ordered rooted trees).
//!
//! Wire integers are little-endian. Signed offsets are relative to the address
//! of the offset field, not the object or end of the field. Alignment concerns
//! archive-relative offsets, not the host address: all reads copy bytes safely.
//! See the crate README for the complete canonical format and scope.
use crate::binary::{Error, ErrorKind, Result, add, bound, mul, work};
use core::ops::Range;

pub const MAGIC: [u8; 4] = *b"VSPA";
pub const VERSION: u16 = 1;
pub const TREE_SCHEMA: u16 = 1;
pub const HEADER_LEN: usize = 32;
pub const NODE_LEN: usize = 32;

/// Unvalidated wire displacement. Resolving checks a range, not a schema/type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelPtr32 {
    pub offset: i32,
}
impl RelPtr32 {
    pub fn between(field_offset: usize, target_offset: usize) -> Result<Self> {
        crate::port::vspa_between(field_offset, target_offset)
    }
    pub fn resolve(
        self,
        field_offset: usize,
        size: usize,
        alignment: usize,
        archive_len: usize,
    ) -> Result<Range<usize>> {
        crate::port::vspa_resolve(self, field_offset, size, alignment, archive_len)
    }
}

/// Unvalidated offset/count pair. Empty slices canonically have offset zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelSlice32 {
    pub offset: i32,
    pub count: u32,
}
impl RelSlice32 {
    pub fn resolve(
        self,
        field_offset: usize,
        item_size: usize,
        alignment: usize,
        archive_len: usize,
    ) -> Result<Range<usize>> {
        crate::port::vspa_resolve_slice(self, field_offset, item_size, alignment, archive_len)
    }
}
fn alignment_valid(alignment: usize) -> Result<()> {
    if !alignment.is_power_of_two() {
        return Err(error(ErrorKind::Alignment, 0));
    }
    Ok(())
}
fn field(offset: usize, size: usize, len: usize) -> Result<()> {
    if !offset.is_multiple_of(4) {
        return Err(error(ErrorKind::Alignment, offset));
    }
    if add(offset, size)? > len {
        return Err(error(ErrorKind::Offset, offset));
    }
    Ok(())
}
fn error(kind: ErrorKind, offset: usize) -> Error {
    Error::new(kind, offset)
}
fn aligned(n: usize) -> Result<usize> {
    Ok(add(n, 3)? & !3)
}
fn node_offset(index: usize) -> Result<usize> {
    add(HEADER_LEN, mul(index, NODE_LEN)?)
}
fn get_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let word = bytes
        .get(offset..add(offset, 4)?)
        .ok_or(error(ErrorKind::Truncated, offset))?;
    Ok(u32::from_le_bytes(word.try_into().expect("four bytes")))
}
fn get_i32(bytes: &[u8], offset: usize) -> Result<i32> {
    Ok(get_u32(bytes, offset)? as i32)
}
fn get_slice(bytes: &[u8], offset: usize) -> Result<RelSlice32> {
    Ok(RelSlice32 {
        offset: get_i32(bytes, offset)?,
        count: get_u32(bytes, add(offset, 4)?)?,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_archive_bytes: usize,
    pub max_nodes: usize,
    pub max_children_per_node: usize,
    pub max_edges: usize,
    /// Root depth is one. Validation is iterative, never graph-recursive.
    pub max_depth: usize,
    pub max_label_bytes: usize,
    pub max_total_label_bytes: usize,
    /// Requested payload bytes for the temporary metadata vector, not allocator overhead.
    pub max_validation_bytes: usize,
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 4 * 1024 * 1024,
            max_nodes: 4096,
            max_children_per_node: 4095,
            max_edges: 4095,
            max_depth: 128,
            max_label_bytes: 65_536,
            max_total_label_bytes: 1024 * 1024,
            max_validation_bytes: 128 * 1024,
            max_work: 16 * 1024 * 1024,
        }
    }
}

/// Encoding input: child indices address this same node slice. Root is index
/// zero; every other node must have exactly one parent with a smaller index.
/// This canonical topological tree schema forbids cycles, sharing and orphans.
#[derive(Clone, Copy, Debug)]
pub struct TreeNode<'a> {
    pub value: u32,
    pub label: &'a str,
    pub children: &'a [u32],
}
/// Requested metadata payload for encoding preflight or validation. This does
/// not include allocator bookkeeping. No memory is allocated by this calculator.
pub fn validation_bytes(count: usize) -> Result<usize> {
    crate::port::vspa_validation_bytes(count)
}

#[derive(Clone, Copy, Default)]
struct Meta {
    parents: u32,
    depth: usize,
}
struct Check {
    limits: Limits,
    remaining: usize,
    edges: usize,
    labels: usize,
    meta: Vec<Meta>,
}
impl Check {
    fn new(count: usize, limits: Limits) -> Result<Self> {
        if count == 0 {
            return Err(error(ErrorKind::Tree, 12));
        }
        bound(count, limits.max_nodes, ErrorKind::CountLimit)?;
        bound(count, u32::MAX as usize, ErrorKind::Overflow)?;
        bound(1, limits.max_depth, ErrorKind::DepthLimit)?;
        let bytes = validation_bytes(count)?;
        bound(
            bytes,
            limits.max_validation_bytes,
            ErrorKind::AllocationLimit,
        )?;
        let mut remaining = limits.max_work;
        work(&mut remaining, count)?;
        let mut meta = Vec::new();
        meta.try_reserve_exact(count)
            .map_err(|_| error(ErrorKind::AllocationFailed, 0))?;
        meta.resize(count, Meta::default());
        meta[0].depth = 1;
        Ok(Self {
            limits,
            remaining,
            edges: 0,
            labels: 0,
            meta,
        })
    }
    fn label(&mut self, len: usize) -> Result<()> {
        bound(len, self.limits.max_label_bytes, ErrorKind::StringLimit)?;
        self.labels = add(self.labels, len)?;
        bound(
            self.labels,
            self.limits.max_total_label_bytes,
            ErrorKind::StringLimit,
        )?;
        work(&mut self.remaining, len)
    }
    fn node(&mut self, index: usize, children: usize) -> Result<()> {
        work(&mut self.remaining, NODE_LEN)?;
        if self.meta[index].depth == 0 {
            return Err(error(ErrorKind::Tree, node_offset(index)?));
        }
        bound(
            children,
            self.limits.max_children_per_node,
            ErrorKind::CountLimit,
        )?;
        self.edges = add(self.edges, children)?;
        bound(self.edges, self.limits.max_edges, ErrorKind::CountLimit)
    }
    fn edge(&mut self, parent: usize, child: usize) -> Result<()> {
        work(&mut self.remaining, 8)?;
        if child <= parent || child >= self.meta.len() {
            return Err(error(ErrorKind::Tree, node_offset(parent)?));
        }
        if self.meta[child].parents != 0 {
            return Err(error(ErrorKind::Tree, node_offset(child)?));
        }
        let depth = add(self.meta[parent].depth, 1)?;
        bound(depth, self.limits.max_depth, ErrorKind::DepthLimit)?;
        self.meta[child] = Meta { parents: 1, depth };
        Ok(())
    }
    fn size(&self, bytes: usize) -> Result<()> {
        bound(bytes, self.limits.max_archive_bytes, ErrorKind::ByteLimit)?;
        // This V1 subset keeps the entire archive within a signed displacement span.
        bound(bytes, i32::MAX as usize, ErrorKind::Overflow)
    }
}

/// Full preflight, including schema/tree/limits; no caller buffer is modified.
/// One bounded, fallible temporary metadata allocation is made and then dropped.
pub fn encoded_size(nodes: &[TreeNode<'_>], limits: Limits) -> Result<usize> {
    crate::port::vspa_size(nodes, limits)
}

/// Writes the canonical V1/tree archive only after complete preflight and one
/// output capacity check. All Result failures preserve every output byte.
pub fn encode_into(nodes: &[TreeNode<'_>], output: &mut [u8], limits: Limits) -> Result<usize> {
    crate::port::vspa_encode(nodes, output, limits)
}
fn put_u32(output: &mut [u8], offset: usize, value: u32) {
    output[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn put_i32(output: &mut [u8], offset: usize, value: i32) {
    output[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn put_relative(output: &mut [u8], field: usize, target: usize) {
    put_i32(
        output,
        field,
        RelPtr32::between(field, target)
            .expect("preflight signed span")
            .offset,
    );
}

/// Fully validated borrowed archive. No pointer/view can be published by a raw
/// byte slice without successful validation. The temporary index is not retained.
#[derive(Clone, Copy, Debug)]
pub struct Archive<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) count: usize,
}
impl<'a> Archive<'a> {
    pub fn validate(bytes: &'a [u8], limits: Limits) -> Result<Self> {
        crate::port::vspa_validate(bytes, limits)
    }
    pub fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }
    pub fn len(self) -> usize {
        self.count
    }
    /// Valid V1 archives always have a root, so this is always false.
    pub fn is_empty(self) -> bool {
        self.count == 0
    }
    pub fn root(self) -> NodeView<'a> {
        NodeView {
            archive: self,
            index: 0,
        }
    }
    pub fn node(self, index: usize) -> Option<NodeView<'a>> {
        (index < self.count).then_some(NodeView {
            archive: self,
            index,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NodeView<'a> {
    archive: Archive<'a>,
    index: usize,
}
impl<'a> NodeView<'a> {
    fn offset(self) -> usize {
        HEADER_LEN + self.index * NODE_LEN
    }
    pub fn index(self) -> usize {
        self.index
    }
    pub fn value(self) -> u32 {
        get_u32(self.archive.bytes, self.offset()).expect("validated node")
    }
    /// Constant-size checked range computation, borrowing the original bytes.
    pub fn label_bytes(self) -> &'a [u8] {
        let slice = get_slice(self.archive.bytes, self.offset() + 4).expect("validated label");
        let range = slice
            .resolve(self.offset() + 4, 1, 1, self.archive.bytes.len())
            .expect("validated label range");
        &self.archive.bytes[range]
    }
    /// Rechecks UTF-8 safely when creating a str; this is O(label bytes), with
    /// no allocation or copying. label_bytes() avoids that repeated scan.
    pub fn label(self) -> &'a str {
        core::str::from_utf8(self.label_bytes()).expect("validated UTF-8 label")
    }
    pub fn children(self) -> Children<'a> {
        let slice = get_slice(self.archive.bytes, self.offset() + 12).expect("validated children");
        let range = slice
            .resolve(self.offset() + 12, 4, 4, self.archive.bytes.len())
            .expect("validated children range");
        Children {
            archive: self.archive,
            pos: range.start,
            end: range.end,
        }
    }
}
pub struct Children<'a> {
    archive: Archive<'a>,
    pos: usize,
    end: usize,
}
impl<'a> Iterator for Children<'a> {
    type Item = NodeView<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.end {
            return None;
        }
        let ptr = RelPtr32 {
            offset: get_i32(self.archive.bytes, self.pos).expect("validated child"),
        };
        let target = ptr
            .resolve(self.pos, NODE_LEN, 4, self.archive.bytes.len())
            .expect("validated child target");
        self.pos += 4;
        Some(NodeView {
            archive: self.archive,
            index: (target.start - HEADER_LEN) / NODE_LEN,
        })
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = (self.end - self.pos) / 4;
        (n, Some(n))
    }
}
impl ExactSizeIterator for Children<'_> {}

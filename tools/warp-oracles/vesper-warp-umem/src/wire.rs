//! `XdpDesc`: the decoded form of the 16-byte Linux `struct xdp_desc`
//! (`__u64 addr; __u32 len; __u32 options`). Its wire layout and codec live in
//! the Vesper package `@vesper/warp-xdp-codec`.

/// A decoded AF_XDP descriptor (`struct xdp_desc { __u64 addr; __u32 len; __u32 options; }`).
///
/// `addr` is a byte offset into the UMEM (aligned-chunk mode: chunk base plus
/// data offset), not a pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct XdpDesc {
    pub addr: u64,
    pub len: u32,
    pub options: u32,
}

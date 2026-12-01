//! MicroVM device models: the VirtIO MMIO transport, virtio-blk, virtio-net,
//! virtio-vsock and the VM Generation ID device (§37.1.1, §37.1.4).
//!
//! These are host models tested against the device specifications without
//! KVM: a driver is simulated by writing transport registers and split- or
//! packed-ring descriptors into [`crate::guest_mem::GuestMemory`]. They are not wired to a
//! running KVM guest (no ioeventfd/irqfd), and Rust ownership of
//! [`mmio::Chain`] is not evidence that the Vesper `VirtqDescLease` typing
//! rules are implemented.
pub mod block;
pub mod mmio;
pub mod net;
pub mod queue;
pub mod vmgenid;
pub mod vsock;

/// The Vesper device ports answer many calls with one word: a result kind in
/// the low byte and its payload above it.
pub(crate) const PORT_PAYLOAD_SHIFT: u32 = u8::BITS;
/// The port's "no such slot / no answer" word (`BLK_NONE`, `NET_NONE`,
/// `VSOCK_NONE`).
pub(crate) const PORT_NONE: u64 = u64::MAX;

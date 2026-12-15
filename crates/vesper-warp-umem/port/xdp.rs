//! Linux xdp_desc encoding and checked mmap size without a privileged socket.
use vesper_warp_umem::{XDP_DESC_BYTES, XdpDesc, XdpDescWire};

const CASES: u64 = 4096;
const OFFSET: usize = 64;
const ADDRESS_STRIDE: u64 = size_of::<u64>() as u64;
const PACKET_STRIDE: u64 = XDP_DESC_BYTES as u64;
const STEP: u64 = 0x9e37_79b9_7f4a_7c15;

#[test]
fn descriptor_bytes_match_the_checked_wire_view() {
    let wire = XdpDescWire::new();
    for i in 0..CASES {
        let addr = STEP.wrapping_mul(i);
        let len = addr as u32;
        let options = (addr >> u32::BITS) as u32;
        let expected = wire.encode(XdpDesc { addr, len, options }).unwrap();
        let mut mapped = [0xaa; OFFSET + XDP_DESC_BYTES];
        assert!(xdp_codec::write_desc(
            &mut mapped,
            OFFSET as u64,
            addr,
            len,
            options
        ));
        assert_eq!(&mapped[..OFFSET], &[0xaa; OFFSET]);
        assert_eq!(&mapped[OFFSET..], &expected.0);
        let mut out = [0; 3];
        assert!(xdp_codec::read_desc(&mapped, OFFSET as u64, &mut out));
        assert_eq!(out, [addr, u64::from(len), u64::from(options)]);
    }
    for at in [1, XDP_DESC_BYTES as u64, u64::MAX] {
        let mut bytes = [0xaa; XDP_DESC_BYTES];
        assert!(!xdp_codec::write_desc(&mut bytes, at, 1, 2, 3));
        assert_eq!(bytes, [0xaa; XDP_DESC_BYTES]);
        assert!(!xdp_codec::read_desc(&bytes, at, &mut [0; 3]));
    }
}

#[test]
fn mapped_length_covers_every_slot_and_counter() {
    const HEADER: u64 = 320;
    const CONSUMER: u64 = 128;
    const FLAGS: u64 = 196;
    for stride in [ADDRESS_STRIDE, PACKET_STRIDE] {
        for shift in 0..u32::BITS {
            let entries = 1u32 << shift;
            let len = HEADER + u64::from(entries) * stride;
            assert_eq!(
                xdp_codec::ring_bytes(HEADER, stride, entries, 0, CONSUMER, FLAGS),
                len
            );
            for bad in [1, len, u64::MAX] {
                assert_eq!(
                    xdp_codec::ring_bytes(HEADER, stride, entries, 0, CONSUMER, bad),
                    0
                );
            }
        }
        let overflow = u64::MAX - (ADDRESS_STRIDE - 1);
        assert_eq!(
            xdp_codec::ring_bytes(overflow, stride, 1, 0, CONSUMER, FLAGS),
            0
        );
    }
}

//! `VIRTIO_F_RING_RESET` (virtio-v1.2 §2.6.1, §4.2.2): a driver resets one
//! queue through `QueueReset`, the other queues keep running, and the reset
//! queue comes back with another size and ring address, as Linux does when
//! `ethtool -G` resizes a virtio-net ring.
mod common;

use common::*;
use vesper_aether::devices::mmio::*;
use vesper_aether::devices::net::*;
use vesper_aether::guest_mem::GuestMemory;

const RX: u32 = 0;
const TX: u32 = 1;
/// Room for one full frame and its header in a receive buffer.
const RX_BUFFER_BYTES: u32 = 1526;
const NET_FEATURES: u64 =
    VIRTIO_F_VERSION_1 | VIRTIO_F_RING_PACKED | VIRTIO_NET_F_MAC | VIRTIO_NET_F_MTU;

fn net(
    features: u64,
) -> (
    MmioTransport<NetDevice>,
    GuestMemory,
    DriverQueue,
    DriverQueue,
) {
    let mut m = ram();
    let mut t = MmioTransport::new(NetDevice::new([2, 0, 0, 0, 0, 1], 1500).unwrap(), 3);
    let rx = DriverQueue::new(RX, 0x1000, 16);
    let tx = DriverQueue::new(TX, 0x2000, 16);
    assert_eq!(
        init(&mut t, &mut m, features, &[&rx, &tx]) & status::DRIVER_OK,
        status::DRIVER_OK
    );
    (t, m, rx, tx)
}

fn frame(n: usize, tag: u8) -> Vec<u8> {
    let mut f = vec![tag; n];
    // EtherType IPv4.
    f[12] = 0x08;
    f[13] = 0x00;
    f
}

fn transmit(t: &mut MmioTransport<NetDevice>, m: &mut GuestMemory, tx: &mut DriverQueue, tag: u8) {
    let f = frame(60, tag);
    m.write(0x1_0000, &[0u8; NET_HDR_BYTES]).unwrap();
    m.write(0x1_1000, &f).unwrap();
    let id = tx.post(
        m,
        &[
            (0x1_0000, NET_HDR_BYTES as u32, false),
            (0x1_1000, 60, false),
        ],
    );
    w32(t, m, reg::QUEUE_NOTIFY, TX);
    assert_eq!(tx.used(m), Some((id, 0)));
    assert_eq!(t.with_device(|d| d.take_tx()), Some(f));
}

fn reset(
    t: &mut MmioTransport<NetDevice>,
    m: &mut GuestMemory,
    index: u32,
    value: u32,
) -> Result<(), MmioError> {
    w32(t, m, reg::QUEUE_SEL, index);
    t.write(m, reg::QUEUE_RESET, &value.to_le_bytes())
}

/// Programs `q`'s registers and sets QueueReady, as `init` does per queue.
fn enable(t: &mut MmioTransport<NetDevice>, m: &mut GuestMemory, q: &DriverQueue) {
    q.clear(m);
    w32(t, m, reg::QUEUE_SEL, q.index);
    w32(t, m, reg::QUEUE_NUM, u32::from(q.size));
    w32(t, m, reg::QUEUE_DESC_LOW, q.desc as u32);
    w32(t, m, reg::QUEUE_DESC_HIGH, (q.desc >> 32) as u32);
    w32(t, m, reg::QUEUE_DRIVER_LOW, q.driver as u32);
    w32(t, m, reg::QUEUE_DRIVER_HIGH, (q.driver >> 32) as u32);
    w32(t, m, reg::QUEUE_DEVICE_LOW, q.device as u32);
    w32(t, m, reg::QUEUE_DEVICE_HIGH, (q.device >> 32) as u32);
    w32(t, m, reg::QUEUE_READY, 1);
}

#[test]
fn ring_reset_is_offered_and_needs_negotiation() {
    let (mut t, mut m, _rx, _tx) = net(NET_FEATURES);
    assert_eq!(
        t.offered_features() & VIRTIO_F_RING_RESET,
        VIRTIO_F_RING_RESET
    );
    assert_eq!(t.negotiated_features() & VIRTIO_F_RING_RESET, 0);
    let mut b = [0u8; 4];
    assert_eq!(
        t.read(reg::QUEUE_RESET, &mut b),
        Err(MmioError::UnsupportedRegister {
            offset: reg::QUEUE_RESET
        })
    );
    assert_eq!(
        reset(&mut t, &mut m, RX, QUEUE_RESET_REQUEST),
        Err(MmioError::UnsupportedRegister {
            offset: reg::QUEUE_RESET
        })
    );
    assert_eq!(r32(&mut t, reg::QUEUE_READY), 1, "the queue is untouched");
    // An embedder that narrows the ring features can leave it out.
    let narrowed = MmioTransport::with_ring_features(
        NetDevice::new([2, 0, 0, 0, 0, 1], 1500).unwrap(),
        3,
        RING_FEATURES & !VIRTIO_F_RING_RESET,
    );
    assert_eq!(narrowed.offered_features() & VIRTIO_F_RING_RESET, 0);
}

#[test]
fn queue_reset_rejects_bad_values_and_queues() {
    let (mut t, mut m, _rx, _tx) = net(NET_FEATURES | VIRTIO_F_RING_RESET);
    assert_eq!(
        reset(&mut t, &mut m, RX, 2),
        Err(MmioError::InvalidQueueReset { value: 2 })
    );
    assert_eq!(
        reset(&mut t, &mut m, RX, 0),
        Err(MmioError::InvalidQueueReset { value: 0 })
    );
    assert_eq!(
        r32(&mut t, reg::QUEUE_READY),
        1,
        "a rejected write resets nothing"
    );
    let missing = 7;
    assert_eq!(
        reset(&mut t, &mut m, missing, QUEUE_RESET_REQUEST),
        Err(MmioError::InvalidQueue { index: missing })
    );
    let mut b = [0u8; 4];
    assert_eq!(
        t.read(reg::QUEUE_RESET, &mut b),
        Err(MmioError::InvalidQueue { index: missing })
    );
    // A full device reset forgets the negotiated feature.
    w32(&mut t, &mut m, reg::STATUS, 0);
    assert_eq!(
        reset(&mut t, &mut m, RX, QUEUE_RESET_REQUEST),
        Err(MmioError::UnsupportedRegister {
            offset: reg::QUEUE_RESET
        })
    );
}

#[test]
fn a_reset_receive_queue_comes_back_resized_while_transmit_keeps_running() {
    let (mut t, mut m, mut rx, mut tx) = net(NET_FEATURES | VIRTIO_F_RING_RESET);
    transmit(&mut t, &mut m, &mut tx, 0x11);
    // Receive buffers with no frame to deliver: the device holds the chains.
    for i in 0..3 {
        rx.post(&mut m, &[(0x2_0000 + i * 0x1000, RX_BUFFER_BYTES, true)]);
    }
    w32(&mut t, &mut m, reg::QUEUE_NOTIFY, RX);
    assert_eq!(rx.used(&m), None);
    assert_eq!(t.queue_stats(RX).unwrap().chains, 3);

    reset(&mut t, &mut m, RX, QUEUE_RESET_REQUEST).unwrap();
    // The reset completed within the write: QueueReset and QueueReady read 0.
    assert_eq!(r32(&mut t, reg::QUEUE_RESET), 0);
    assert_eq!(r32(&mut t, reg::QUEUE_READY), 0);
    assert_eq!(r32(&mut t, reg::QUEUE_NUM_MAX), 256);
    assert!(t.queue_stats(RX).is_none(), "the live ring is gone");
    assert_eq!(
        t.write(&mut m, reg::QUEUE_NOTIFY, &RX.to_le_bytes()),
        Err(MmioError::QueueNotReady { index: RX })
    );
    // The device itself carries on: transmit still works, and the status is
    // unchanged.
    assert_eq!(t.status() & status::DEVICE_NEEDS_RESET, 0);
    assert_ne!(t.status() & status::DRIVER_OK, 0);
    transmit(&mut t, &mut m, &mut tx, 0x22);

    // Re-enable with twice the entries at another address. The held chains
    // were abandoned: the frame lands in the first buffer of the new ring.
    let mut rx = DriverQueue::new(RX, 0x4000, 32);
    enable(&mut t, &mut m, &rx);
    assert_eq!(r32(&mut t, reg::QUEUE_READY), 1);
    let id = rx.post(&mut m, &[(0x5_0000, RX_BUFFER_BYTES, true)]);
    w32(&mut t, &mut m, reg::QUEUE_NOTIFY, RX);
    let g = frame(100, 0x33);
    assert!(t.with_device(|d| d.inject_rx(&g)));
    t.poll(&mut m, RX).unwrap();
    assert_eq!(rx.used(&m), Some((id, (NET_HDR_BYTES + g.len()) as u32)));
    let mut got = vec![0u8; NET_HDR_BYTES + g.len()];
    m.read(0x5_0000, &mut got).unwrap();
    assert_eq!(&got[NET_HDR_BYTES..], &g[..]);
    assert_eq!(t.queue_stats(RX).unwrap().chains, 1);
    transmit(&mut t, &mut m, &mut tx, 0x44);
}

#[test]
fn reset_queue_registers_return_to_their_reset_values() {
    let (mut t, mut m, _rx, _tx) = net(NET_FEATURES | VIRTIO_F_RING_RESET);
    reset(&mut t, &mut m, TX, QUEUE_RESET_REQUEST).unwrap();
    // QueueNum is back to 0, so QueueReady=1 without a new size is refused.
    assert_eq!(
        t.write(&mut m, reg::QUEUE_READY, &1u32.to_le_bytes()),
        Err(MmioError::InvalidQueueSize { size: 0, max: 256 })
    );
    // A second reset of an already reset queue is harmless.
    reset(&mut t, &mut m, TX, QUEUE_RESET_REQUEST).unwrap();
    assert_eq!(r32(&mut t, reg::QUEUE_READY), 0);
    let mut tx = DriverQueue::new(TX, 0x6000, 8);
    enable(&mut t, &mut m, &tx);
    transmit(&mut t, &mut m, &mut tx, 0x55);
}

//! VM Generation ID device (Microsoft "Virtual Machine Generation ID", the
//! device Linux binds as `vmgenid`).
//!
//! The device exposes a 128-bit generation identifier at an 8-byte aligned
//! guest physical address that does not cross a page, and notifies the guest
//! after it changes (ACPI `Notify(…, 0x80)` or, under device tree,
//! `microsoft,vmgenid`'s interrupt). The host must write the new identifier
//! *before* signalling, and a restored or forked VM must never see the
//! identifier of a sibling. This model enforces both orderings: it refuses to
//! publish a generation it has already published, and [`VmGenIdDevice::regenerate`]
//! writes guest memory before it raises the notification.
//!
//! The identifier is the 16-byte little-endian `VmGenId` (`lo` then `hi`). The
//! ACPI `ADDR` package and a device-tree node description are produced as
//! plain values; no AML is assembled (the unikernel target boots without ACPI).
#![forbid(unsafe_code)]

use crate::PAGE_SIZE_4K;
use crate::fork::VmGenId;
use crate::guest_mem::{GuestMemory, MemError};
#[cfg(test)]
use std::collections::BTreeSet;

pub const VMGENID_BYTES: u64 = 16;
/// [`VMGENID_BYTES`] as a buffer length.
const VMGENID_LEN: usize = VMGENID_BYTES as usize;
/// The id's required alignment in guest memory.
const VMGENID_ALIGN: u64 = 8;
/// The encoded id: `lo` (LE u64), then `hi` from this offset.
const HI_OFFSET: usize = size_of::<u64>();
/// ACPI `_HID` and `_CID` of the device.
pub const ACPI_HID: &str = "VMGENCTR";
pub const ACPI_CID: &str = "VM_Gen_Counter";
/// Device-tree `compatible` string (Linux 6.10+).
pub const DT_COMPATIBLE: &str = "microsoft,vmgenid";
/// ACPI notification value for "generation changed".
pub const ACPI_NOTIFY_VALUE: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmGenIdError {
    /// The id must be 8-byte aligned and not cross a page (spec requirement).
    BadAddress,
    /// The all-zero id is reserved here as "never published".
    ZeroId,
    /// This generation was already published by this device.
    Reused,
    Memory(MemError),
}
impl From<MemError> for VmGenIdError {
    fn from(value: MemError) -> Self {
        Self::Memory(value)
    }
}

/// Device-tree node values for `microsoft,vmgenid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmGenIdDtNode {
    pub compatible: &'static str,
    pub reg_address: u64,
    pub reg_size: u64,
    pub interrupt: u32,
}

#[derive(Debug)]
pub struct VmGenIdDevice {
    gpa: u64,
    interrupt: u32,
    state: crate::binding::VmGenIdState,
}

#[cfg(test)]
#[derive(Debug, Default)]
struct RustState {
    current: Option<VmGenId>,
    published: BTreeSet<VmGenId>,
    notify_pending: bool,
    notifications: u64,
}

impl VmGenIdDevice {
    pub fn new(gpa: u64, interrupt: u32) -> Result<Self, VmGenIdError> {
        let valid = crate::binding::vmgenid_valid_addr(gpa);
        if !valid {
            return Err(VmGenIdError::BadAddress);
        }
        Ok(Self {
            gpa,
            interrupt,
            state: crate::binding::vmgenid_new(),
        })
    }
    #[doc(hidden)]
    pub fn valid_addr_reference(gpa: u64) -> bool {
        let Some(end_in_page) = (gpa % PAGE_SIZE_4K).checked_add(VMGENID_BYTES) else {
            return false;
        };
        gpa.is_multiple_of(VMGENID_ALIGN) && end_in_page <= PAGE_SIZE_4K
    }
    pub fn encode(id: VmGenId) -> [u8; VMGENID_LEN] {
        let mut b = [0u8; VMGENID_LEN];
        crate::binding::vmgenid_encode(id.lo, id.hi, &mut b);
        b
    }
    #[doc(hidden)]
    pub fn encode_reference(id: VmGenId) -> [u8; VMGENID_LEN] {
        let mut b = [0u8; VMGENID_LEN];
        b[..HI_OFFSET].copy_from_slice(&id.lo.to_le_bytes());
        b[HI_OFFSET..].copy_from_slice(&id.hi.to_le_bytes());
        b
    }
    pub fn current(&self) -> Option<VmGenId> {
        crate::binding::vmgenid_current(&self.state).map(|(lo, hi)| VmGenId { lo, hi })
    }
    pub fn notifications(&self) -> u64 {
        crate::binding::vmgenid_notifications(&self.state)
    }
    /// Takes the pending notification (the VMM injects the interrupt).
    pub fn take_notification(&mut self) -> bool {
        crate::binding::vmgenid_take(&mut self.state)
    }
    /// ACPI `ADDR` method result: low and high 32 bits of the id's address.
    pub fn acpi_addr_package(&self) -> [u32; 2] {
        [self.gpa as u32, (self.gpa >> 32) as u32]
    }
    pub fn device_tree_node(&self) -> VmGenIdDtNode {
        VmGenIdDtNode {
            compatible: DT_COMPATIBLE,
            reg_address: self.gpa,
            reg_size: VMGENID_BYTES,
            interrupt: self.interrupt,
        }
    }
    fn publish(
        &mut self,
        memory: &mut GuestMemory,
        id: VmGenId,
        notify: bool,
    ) -> Result<(), VmGenIdError> {
        use crate::port_types::VmGenIdFault;
        crate::binding::vmgenid_update(
            &mut self.state,
            id.lo,
            id.hi,
            notify,
            memory.device_range_mut(self.gpa, VMGENID_LEN),
        )
        .map_err(|fault| match fault {
            VmGenIdFault::ZeroId => VmGenIdError::ZeroId,
            VmGenIdFault::Reused => VmGenIdError::Reused,
            VmGenIdFault::Unmapped => VmGenIdError::Memory(MemError::OutOfBounds {
                gpa: self.gpa,
                len: VMGENID_BYTES,
            }),
        })
    }

    /// Initial id at boot: written, no notification.
    pub fn boot(&mut self, memory: &mut GuestMemory, id: VmGenId) -> Result<(), VmGenIdError> {
        self.publish(memory, id, false)
    }
    /// After a restore or fork: writes the new id, then raises the notification.
    pub fn regenerate(
        &mut self,
        memory: &mut GuestMemory,
        id: VmGenId,
    ) -> Result<(), VmGenIdError> {
        self.publish(memory, id, true)
    }
    /// What the guest reads at the id address.
    pub fn read_guest(&self, memory: &GuestMemory) -> Result<[u8; VMGENID_LEN], VmGenIdError> {
        let mut b = [0u8; VMGENID_LEN];
        memory.read(self.gpa, &mut b)?;
        Ok(b)
    }
}

#[cfg(test)]
impl RustState {
    fn take_notification(&mut self) -> bool {
        std::mem::take(&mut self.notify_pending)
    }

    fn publish(
        &mut self,
        gpa: u64,
        memory: &mut GuestMemory,
        id: VmGenId,
        notify: bool,
    ) -> Result<(), VmGenIdError> {
        if id.lo == 0 && id.hi == 0 {
            return Err(VmGenIdError::ZeroId);
        }
        if self.published.contains(&id) {
            return Err(VmGenIdError::Reused);
        }
        memory.write_reference(gpa, &VmGenIdDevice::encode_reference(id))?;
        self.published.insert(id);
        self.current = Some(id);
        if notify {
            self.notify_pending = true;
            self.notifications += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod publication {
    use super::*;
    #[cfg(feature = "vesper-port")]
    use std::hint::black_box;

    const GPA: u64 = PAGE_SIZE_4K - VMGENID_BYTES;

    #[test]
    fn publication_matches_across_mapped_and_missing_addresses() {
        let mut cases = 0;
        let layout = [(0, PAGE_SIZE_4K), (2 * PAGE_SIZE_4K, PAGE_SIZE_4K)];
        let mut guest = GuestMemory::new(&layout).unwrap();
        let mut reference = GuestMemory::new_reference(&layout).unwrap();
        for base in [
            0,
            PAGE_SIZE_4K,
            2 * PAGE_SIZE_4K,
            u64::MAX - (PAGE_SIZE_4K - 1),
        ] {
            for offset in (0..PAGE_SIZE_4K).step_by(VMGENID_ALIGN as usize) {
                let address = base + offset;
                let device = VmGenIdDevice::new(address, 5);
                if !VmGenIdDevice::valid_addr_reference(address) {
                    assert_eq!(device.unwrap_err(), VmGenIdError::BadAddress);
                    cases += 1;
                    continue;
                }
                let mut device = device.unwrap();
                let mut rust = RustState::default();
                for (lo, notify) in [(1, false), (2, true), (2, true), (3, false)] {
                    let id = VmGenId { lo, hi: address };
                    assert_eq!(
                        device.publish(&mut guest, id, notify),
                        rust.publish(address, &mut reference, id, notify)
                    );
                    assert_state(&device, &rust);
                    assert_eq!(guest.port_view(), reference.port_view());
                    cases += 1;
                }
                assert_eq!(device.take_notification(), rust.take_notification());
            }
        }
        assert_eq!(cases, 8_180);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn boot_restore_and_error_precedence_match_rust() {
        let mut device = VmGenIdDevice::new(GPA, 5).unwrap();
        let mut rust = RustState::default();
        let mut mapped = GuestMemory::new(&[(0, PAGE_SIZE_4K)]).unwrap();
        let mut reference = mapped.clone();
        let mut missing = GuestMemory::new(&[(PAGE_SIZE_4K, PAGE_SIZE_4K)]).unwrap();
        let mut hole = missing.clone();
        let zero = VmGenId { lo: 0, hi: 0 };
        let boot = VmGenId { lo: 1, hi: 0 };
        let next = VmGenId {
            lo: 0,
            hi: u64::MAX,
        };
        let third = VmGenId { lo: 5, hi: 6 };
        for (id, notify, unmapped, take) in [
            (zero, false, true, false),
            (boot, false, false, true),
            (boot, true, true, true),
            (next, true, true, false),
            (next, true, false, false),
            (boot, true, false, false),
            (third, false, false, true),
            (zero, true, false, true),
            (third, true, false, true),
        ] {
            let (guest, expected) = if unmapped {
                (&mut missing, &mut hole)
            } else {
                (&mut mapped, &mut reference)
            };
            let actual = if notify {
                device.regenerate(guest, id)
            } else {
                device.boot(guest, id)
            };
            assert_eq!(actual, rust.publish(GPA, expected, id, notify));
            assert_state(&device, &rust);
            assert_eq!(mapped.port_view(), reference.port_view());
            assert_eq!(missing.port_view(), hole.port_view());
            if take {
                assert_eq!(device.take_notification(), rust.take_notification());
                assert!(!device.take_notification());
            }
        }
        assert_eq!(device.notifications(), 1);
        assert_eq!(
            device.read_guest(&mapped).unwrap(),
            VmGenIdDevice::encode_reference(third)
        );
    }

    fn assert_state(device: &VmGenIdDevice, rust: &RustState) {
        assert_eq!(device.current(), rust.current);
        assert_eq!(device.notifications(), rust.notifications);
        assert_eq!(
            crate::binding::vmgenid_pending(&device.state),
            rust.notify_pending
        );
        for (index, id) in rust.published.iter().enumerate() {
            assert_eq!(
                crate::binding::vmgenid_at(&device.state, index as u64),
                Some((id.lo, id.hi))
            );
        }
        assert_eq!(
            crate::binding::vmgenid_at(&device.state, rust.published.len() as u64),
            None
        );
    }

    #[test]
    fn shuffled_history_matches_rust_across_authorities() {
        const EPOCHS: u64 = 512;
        const SHUFFLE: u64 = 239;
        let mut device = VmGenIdDevice::new(GPA, 5).unwrap();
        let mut rust = RustState::default();
        let mut guest = GuestMemory::new(&[(0, PAGE_SIZE_4K)]).unwrap();
        let mut reference = guest.clone();
        let mut cases = 0;
        for authority in [u64::MAX, 0, 1, u64::MAX, 1, 0] {
            for i in 0..EPOCHS {
                cases += 1;
                let id = VmGenId {
                    lo: (i * SHUFFLE) % EPOCHS,
                    hi: authority,
                };
                assert_eq!(
                    device.regenerate(&mut guest, id),
                    rust.publish(GPA, &mut reference, id, true)
                );
                assert_eq!(device.current(), rust.current);
                assert_eq!(device.take_notification(), rust.take_notification());
            }
            assert_state(&device, &rust);
            assert_eq!(guest.port_view(), reference.port_view());
        }
        assert_eq!(cases, 3_072);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    #[cfg(feature = "vesper-port")]
    #[ignore = "benchmark; run in release with --ignored --nocapture"]
    fn abba_vmgenid_publish() {
        fn run(memory: &mut GuestMemory, port: bool) -> u64 {
            let ids = (1..=256).map(|lo: u64| black_box(VmGenId { lo, hi: !lo }));
            let count = if port {
                let mut device = VmGenIdDevice::new(GPA, 5).unwrap();
                for id in ids {
                    device.regenerate(memory, id).unwrap();
                    assert!(device.take_notification());
                }
                device.notifications()
            } else {
                let mut rust = RustState::default();
                for id in ids {
                    rust.publish(GPA, memory, id, true).unwrap();
                    assert!(rust.take_notification());
                }
                rust.notifications
            };
            black_box(memory);
            count
        }

        let mut rust = GuestMemory::new_reference(&[(0, PAGE_SIZE_4K)]).unwrap();
        let mut guest = rust.clone();
        assert_eq!(run(&mut rust, false), run(&mut guest, true));
        crate::port_abba::gate(
            "vmgenid_publish",
            || run(&mut rust, false),
            || run(&mut guest, true),
        );
    }
}

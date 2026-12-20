//! Linux x86-64 adapter for built-in and caller-provided Vesper guests.
//! Keep the generated types private and rebuild a verified plan from
//! the returned region values. The guest mappings have been released.
#![deny(unsafe_code)]

use super::host_binding as binding;

use super::{GUEST_VM_ID, PVH_VM_ID};
use crate::devices::net::{MAC_BYTES, MAX_QUEUE_PAIRS};
use crate::host::{GuestRun, KvmError, PvhGuestRun, Unavailable};
use crate::slot_plan::{KvmHostLimits, KvmSlotPlan, PlanError, PlannedRegion, VerifiedKvmSlotPlan};
use binding::{
    vesper__aether_2boot__KvmHostLimits as Limits, vesper__aether_2boot__PlannedRegion as Region,
    vesper__aether_2boot__SlotError as Slot, vesper__aether_2kvm__BootOptions as BootOptions,
    vesper__aether_2kvm__error__KvmError as Error, vesper__aether_2kvm__error__Operation as Op,
    vesper__aether_2kvm__error__Refusal as Refusal,
    vesper__aether_2kvm__nic__NetworkBackend as NetworkBackend,
    vesper__aether_2kvm__uffd__Restore as Restore,
};
use std::os::fd::{AsRawFd, BorrowedFd};

// The host ABI returns only owned scalar counters. Re-export their
// generated types so a caller can keep or compare individual snapshots.
pub use binding::{
    HostCounters as PvhDeviceCounters, HostFaults as PvhFaultCounters,
    vesper__aether_2block__BlkStats as PvhBlockStats,
    vesper__aether_2kvm__record__UffdStats as PvhUffdStats,
    vesper__aether_2mmio__MmioStats as PvhMmioStats, vesper__aether_2net__NetStats as PvhNetStats,
    vesper__aether_2vsock__VsockStats as PvhVsockStats,
};

const PORT_SLOTS: usize = 2;
const PVH_BYTES: usize = 2;
const EMPTY_REGION: Region = Region {
    slot: 0,
    flags: 0,
    guest_phys_addr: 0,
    memory_size: 0,
    userspace_addr: 0,
};

fn limits(raw: Limits) -> KvmHostLimits {
    KvmHostLimits {
        max_slots: raw.max_slots,
        readonly_mem: raw.readonly_mem,
        guest_phys_bits: raw.guest_phys_bits,
    }
}

fn unavailable(reason: Refusal) -> Unavailable {
    match reason {
        Refusal::DeviceAbsent => Unavailable::DeviceAbsent { path: "/dev/kvm" },
        Refusal::OpenRefused(errno) => Unavailable::KernelRefused {
            op: "open /dev/kvm",
            errno: errno as i32,
        },
        Refusal::ApiVersion => Unavailable::MissingFeature("KVM API version 12"),
        Refusal::ReadOnlyMemory(_) => Unavailable::MissingFeature("KVM_CAP_READONLY_MEM"),
        Refusal::SlotLimit(_) => Unavailable::MissingFeature("KVM_CAP_NR_MEMSLOTS"),
        Refusal::RunMapping(_) => Unavailable::MissingFeature("KVM_GET_VCPU_MMAP_SIZE"),
    }
}

fn operation(op: Op) -> &'static str {
    match op {
        Op::MapGuest => "mmap",
        // kvm-ioctls groups the run-size query into create_vm and the
        // actual run mapping into create_vcpu. Keep the public labels.
        Op::CreateVm | Op::GetRunSize => "KVM_CREATE_VM",
        Op::SetRegion => "KVM_SET_USER_MEMORY_REGION",
        Op::CreateCpu | Op::MapCpu => "KVM_CREATE_VCPU",
        Op::GetSegments => "KVM_GET_SREGS",
        Op::SetSegments => "KVM_SET_SREGS",
        Op::GetRegisters => "KVM_GET_REGS",
        Op::SetRegisters => "KVM_SET_REGS",
        Op::RunCpu => "KVM_RUN",
        Op::InjectInterrupt => "KVM_INTERRUPT",
    }
}

fn plan_error(error: Slot) -> PlanError {
    match error {
        Slot::Empty => PlanError::Empty,
        Slot::UnknownVm { vm_id } => PlanError::UnknownVm { vm_id },
        Slot::InvalidLimits => PlanError::InvalidLimits,
        Slot::TooManyRegions { count, max } => PlanError::TooManyRegions {
            count: count as usize,
            max: max as usize,
        },
        Slot::ZeroSized { slot } => PlanError::ZeroSized { slot },
        Slot::Unaligned { slot } => PlanError::Unaligned { slot },
        Slot::AddressOverflow { slot } => PlanError::Overflow { slot },
        Slot::NullHost { slot } => PlanError::NullHost { slot },
        Slot::UnknownFlags { slot, flags } => PlanError::UnknownFlags { slot, flags },
        Slot::ReadOnlyUnsupported { slot } => PlanError::ReadOnlyUnsupported { slot },
        Slot::DirtyLogReadOnly { slot } => PlanError::DirtyLogReadOnly { slot },
        Slot::SlotIdOutOfRange { slot, max } => PlanError::SlotIdOutOfRange { slot, max },
        Slot::GuestAddressTooWide { slot, bits } => PlanError::GuestAddressTooWide { slot, bits },
        Slot::DuplicateSlot { slot } => PlanError::DuplicateSlot { slot },
        Slot::GuestOverlap { a, b } => PlanError::GuestOverlap { a, b },
        Slot::HostOverlap { a, b } => PlanError::HostOverlap { a, b },
        Slot::DuplicateVm { vm_id } => PlanError::DuplicateVm { vm_id },
        Slot::CrossVmHostOverlap {
            vm_a,
            slot_a,
            vm_b,
            slot_b,
        } => PlanError::CrossVmHostOverlap {
            vm_a,
            slot_a,
            vm_b,
            slot_b,
        },
    }
}

fn guest_error(error: Error, slots: usize) -> KvmError {
    match error {
        Error::HostUnavailable(Refusal::SlotLimit(limits)) => PlanError::TooManyRegions {
            count: slots,
            max: limits.max_slots as usize,
        }
        .into(),
        Error::HostUnavailable(reason) => unavailable(reason).into(),
        Error::Plan(error) => plan_error(error).into(),
        Error::Kvm(op, errno) => KvmError::Kvm {
            op: operation(op),
            errno: errno as i32,
        },
        Error::UnexpectedExit(reason) => KvmError::UnexpectedExit(format!("KVM exit {reason}")),
        Error::ExitBudget => KvmError::ExitBudget,
        Error::LoadFailed | Error::RestoreUnavailable | Error::ReplayMismatch => {
            KvmError::UnexpectedExit(format!("{error:?}"))
        }
    }
}

/// Opens the device and probes the same limits used for slot verification.
pub fn probe_kvm() -> Result<KvmHostLimits, Unavailable> {
    binding::host_probe(false)
        .map(limits)
        .map_err(|error| match error {
            Error::HostUnavailable(reason) => unavailable(reason),
            Error::Kvm(op, errno) => Unavailable::KernelRefused {
                op: operation(op),
                errno: errno as i32,
            },
            _ => Unavailable::MissingFeature("KVM host probe"),
        })
}

fn verify(vm: u64, regions: &[Region], reported: Limits) -> Result<VerifiedKvmSlotPlan, PlanError> {
    let regions = regions
        .iter()
        .map(|r| PlannedRegion {
            slot: r.slot,
            flags: r.flags,
            guest_phys_addr: r.guest_phys_addr,
            memory_size: r.memory_size,
            userspace_addr: r.userspace_addr,
        })
        .collect();
    KvmSlotPlan::from_regions(vm, regions)?.verify(&limits(reported))
}

fn port_error(error: Error) -> KvmError {
    match error {
        Error::UnexpectedExit(kvm_bindings::KVM_EXIT_HLT) => {
            KvmError::UnexpectedExit("halted without port write".into())
        }
        other => guest_error(other, PORT_SLOTS),
    }
}

fn port(value: u8, replay: bool) -> Result<GuestRun, KvmError> {
    let mut regions = [EMPTY_REGION; PORT_SLOTS];
    let mut byte = [0];
    let run =
        binding::host_guest(false, value, replay, &mut regions, &mut byte).map_err(port_error)?;
    Ok(GuestRun {
        port: run.port,
        value: byte[0],
        exits: run.exits,
        plan: verify(GUEST_VM_ID, &regions, run.limits)?,
    })
}

fn pvh(replay: bool) -> Result<PvhGuestRun, KvmError> {
    let mut ram = [EMPTY_REGION];
    let mut bytes = [0; PVH_BYTES];
    let run = binding::host_guest(true, 0, replay, &mut ram, &mut bytes)
        .map_err(|error| guest_error(error, ram.len()))?;
    Ok(PvhGuestRun {
        port_bytes: bytes.to_vec(),
        exits: run.exits,
        plan: verify(PVH_VM_ID, &ram, run.limits)?,
    })
}

/// Runs the real-mode guest with a read-only data page.
pub fn run_port_write_guest(value: u8) -> Result<GuestRun, KvmError> {
    port(value, false)
}

/// Boots the built-in PVH ELF and returns its port output in guest order.
pub fn run_pvh_guest() -> Result<PvhGuestRun, KvmError> {
    pvh(false)
}

/// Backing for one RAM region starting at guest address zero.
#[derive(Clone, Copy, Debug)]
pub enum PvhBacking {
    Anonymous,
    /// A private mapping of a sealed memfd with ordinary page fallback.
    Sealed,
    /// Require a sealed memfd backed by 2 MiB huge pages.
    RequireHuge,
    /// Resolve MINOR faults on a private, sealed 4 KiB shmem image.
    DemandMinor,
    /// Resolve MISSING faults by copying into anonymous 4 KiB pages.
    DemandCopy,
}

/// VirtIO settings borrowed for one PVH run. Reserve each descriptor
/// for this guest until the call returns. Vesper validates the connected
/// local datagram sockets and leaves descriptor ownership with the caller.
#[derive(Clone, Copy, Debug)]
pub struct PvhDevices<'a> {
    pub mac: [u8; MAC_BYTES],
    pub mtu: u16,
    pub pairs: u16,
    /// Empty for loopback, otherwise one socket per configured queue pair.
    pub frames: &'a [BorrowedFd<'a>],
    pub guest_cid: u64,
    pub stream_port: Option<u32>,
    pub packet_port: Option<u32>,
    pub control: Option<BorrowedFd<'a>>,
    /// An empty slice selects the default ID. Longer IDs are truncated
    /// to the VirtIO block identifier length.
    pub disk_id: &'a [u8],
    pub disk_queues: u16,
    pub disk_read_only: bool,
}

impl Default for PvhDevices<'_> {
    fn default() -> Self {
        let defaults = binding::host_default_devices();
        Self {
            mac: defaults.network.mac.into(),
            mtu: defaults.network.mtu,
            pairs: defaults.network.pairs,
            frames: &[],
            guest_cid: defaults.vsock.guest_cid,
            stream_port: defaults.vsock.stream_port,
            packet_port: defaults.vsock.packet_port,
            control: None,
            disk_id: &[],
            disk_queues: defaults.disk_queues,
            disk_read_only: defaults.disk_read_only,
        }
    }
}

impl PvhDevices<'_> {
    fn settings(&self) -> Result<binding::HostDevices, PvhBootError> {
        let mut devices = binding::host_default_devices();
        devices.network.mac = self.mac.into();
        devices.network.mtu = self.mtu;
        devices.network.pairs = self.pairs;
        if !self.frames.is_empty() {
            if self.frames.len() != usize::from(self.pairs) || self.pairs > MAX_QUEUE_PAIRS {
                return Err(PvhBootError::LoadFailed);
            }
            const UNUSED_FD: i32 = -1;
            let mut fds = [UNUSED_FD; MAX_QUEUE_PAIRS as usize];
            for (fd, socket) in fds.iter_mut().zip(self.frames) {
                *fd = socket.as_raw_fd();
            }
            devices.network.backend = NetworkBackend::LocalFrames(fds.into());
        }
        devices.vsock.guest_cid = self.guest_cid;
        devices.vsock.stream_port = self.stream_port;
        devices.vsock.packet_port = self.packet_port;
        devices.vsock.control = self.control.map(|fd| fd.as_raw_fd());
        devices.disk_queues = self.disk_queues;
        devices.disk_read_only = self.disk_read_only;
        Ok(devices)
    }
}

/// Guest output and device counters captured at an orderly halt.
#[derive(Debug, PartialEq)]
pub struct PvhReport {
    pub guest: PvhGuestRun,
    pub devices: PvhDeviceCounters,
    /// Counts for prefetch and the subsequent fault-serving session.
    pub faults: PvhFaultCounters,
    /// Page indices in resolution order, including races but excluding prefetch.
    /// Use [`crate::hotset::HotSet::from_fault_order`] to plan a later run.
    pub fault_order: Vec<usize>,
}

/// A caller-provided Xen PVH ELF and its single-vCPU boot settings.
#[derive(Clone, Copy, Debug)]
pub struct PvhBoot<'a> {
    pub elf: &'a [u8],
    pub command_line: &'a str,
    pub ram_bytes: u64,
    pub backing: PvhBacking,
    pub irq: bool,
}

/// Image preparation can fail before an attempt to open KVM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PvhBootError {
    LoadFailed,
    RestoreUnavailable,
    Guest(KvmError),
}

impl From<Error> for PvhBootError {
    fn from(error: Error) -> Self {
        match error {
            Error::LoadFailed => Self::LoadFailed,
            Error::RestoreUnavailable => Self::RestoreUnavailable,
            other => Self::Guest(guest_error(other, 1)),
        }
    }
}

impl PvhBoot<'_> {
    fn setup(&self) -> BootOptions {
        BootOptions {
            capacity: self.ram_bytes,
            shared: !matches!(self.backing, PvhBacking::Anonymous),
            irq: self.irq,
            huge: matches!(self.backing, PvhBacking::RequireHuge),
            fault_mode: match self.backing {
                PvhBacking::DemandMinor => Restore::Minor,
                PvhBacking::DemandCopy => Restore::Missing,
                _ => Restore::Direct,
            },
        }
    }

    /// Populate all RAM and return the entry address without opening
    /// KVM. The destination must be exactly `ram_bytes` bytes long.
    /// Demand modes use a private user-mode fault reader for the copy.
    pub fn load(&self, ram: &mut [u8]) -> Result<u64, PvhBootError> {
        self.load_image(&[], ram)
    }

    /// Like [`Self::load`], prefetching the supplied set instead of page zero.
    /// Requires a demand backing and a hot set sized for this RAM in 4 KiB pages.
    /// An empty set starts the reader cold.
    pub fn load_with_hotset(
        &self,
        hotset: &crate::hotset::HotSet,
        ram: &mut [u8],
    ) -> Result<u64, PvhBootError> {
        self.load_image(&hotset.encode(), ram)
    }

    fn load_image(&self, hotset: &[u8], ram: &mut [u8]) -> Result<u64, PvhBootError> {
        binding::host_copy_image(
            self.setup(),
            self.elf,
            self.command_line.as_bytes(),
            hotset,
            ram,
        )
        .map_err(Into::into)
    }

    /// Boot with the default Vesper devices and no block image. Output
    /// contains the guest's test-port and VirtIO console bytes in order.
    /// The returned plan describes mappings already released by the host.
    /// Demand modes require userfaultfd support for kernel-originated faults.
    pub fn run(&self) -> Result<PvhGuestRun, PvhBootError> {
        self.run_configured(&PvhDevices::default(), &mut [], &mut [])
    }

    /// Boot with caller-supplied devices. Pass two empty buffers to omit
    /// block storage. Otherwise the buffers must be equally sized. After
    /// a successful halt, `disk` holds the final image and `flushed` holds
    /// the last FLUSH image (the initial image if the guest never flushed).
    pub fn run_configured(
        &self,
        devices: &PvhDevices<'_>,
        disk: &mut [u8],
        flushed: &mut [u8],
    ) -> Result<PvhGuestRun, PvhBootError> {
        self.run_with_counters(devices, disk, flushed)
            .map(|report| report.guest)
    }

    /// Like [`Self::run_configured`], also return per-device and MMIO
    /// counters. The report borrows neither guest RAM nor host sockets.
    pub fn run_with_counters(
        &self,
        devices: &PvhDevices<'_>,
        disk: &mut [u8],
        flushed: &mut [u8],
    ) -> Result<PvhReport, PvhBootError> {
        self.run_image(&[], devices, disk, flushed)
    }

    /// Like [`Self::run_with_counters`], with the same prefetch policy as
    /// [`Self::load_with_hotset`]. All prefetched pages are ready before
    /// the guest starts.
    pub fn run_with_hotset(
        &self,
        hotset: &crate::hotset::HotSet,
        devices: &PvhDevices<'_>,
        disk: &mut [u8],
        flushed: &mut [u8],
    ) -> Result<PvhReport, PvhBootError> {
        self.run_image(&hotset.encode(), devices, disk, flushed)
    }

    fn run_image(
        &self,
        hotset: &[u8],
        devices: &PvhDevices<'_>,
        disk: &mut [u8],
        flushed: &mut [u8],
    ) -> Result<PvhReport, PvhBootError> {
        let mut ram = [EMPTY_REGION];
        let mut bytes = vec![0; binding::host_output_limit() as usize];
        let options = self.setup();
        let mut order = vec![0; binding::host_order_limit(options) as usize];
        let report = binding::host_run_image(
            options,
            devices.settings()?,
            self.elf,
            self.command_line.as_bytes(),
            hotset,
            devices.disk_id,
            disk,
            flushed,
            &mut ram,
            &mut bytes,
            &mut order,
        )?;
        PvhReport::decode(report, &ram, bytes, order)
    }
}

impl PvhReport {
    fn decode(
        report: binding::ImageReport,
        ram: &[Region],
        mut bytes: Vec<u8>,
        mut order: Vec<u64>,
    ) -> Result<Self, PvhBootError> {
        let binding::ImageReport {
            guest: run,
            devices,
            faults,
        } = report;
        bytes.truncate(run.byte_count as usize);
        order.truncate(faults.served.faults as usize);
        let plan = verify(PVH_VM_ID, ram, run.limits)
            .map_err(|error| PvhBootError::Guest(error.into()))?;
        let guest = PvhGuestRun {
            port_bytes: bytes,
            exits: run.exits,
            plan,
        };
        Ok(PvhReport {
            guest,
            devices,
            faults,
            fault_order: order.into_iter().map(|page| page as usize).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_host::{GUEST_PORT, kvm as reference};
    use crate::slot_plan::KVM_MEM_READONLY;

    const REPLAY_RAM: usize = 2 << 20;
    const REPLAY_PAGES: usize = REPLAY_RAM / crate::PAGE_BYTES;

    // Submit the requests from trace.ves::disk_chain to the Rust block
    // model through the common split-ring driver. Reuse the same data
    // buffer so each write sees the previous read or GET_ID result.
    fn check_disk_replay(read_only: bool) {
        use crate::devices::block::{
            ID_BYTES, REQUEST_HEADER_BYTES, ReferenceBlockDevice, SECTOR_BYTES,
            VIRTIO_BLK_F_BLK_SIZE, VIRTIO_BLK_F_FLUSH, VIRTIO_BLK_F_RO, VIRTIO_BLK_T_FLUSH,
            VIRTIO_BLK_T_GET_ID, VIRTIO_BLK_T_IN, VIRTIO_BLK_T_OUT,
        };
        use crate::devices::mmio::{MmioTransport, VIRTIO_F_VERSION_1, reg};
        use crate::test_driver::{DriverQueue, init, ram, w32};

        const CAPACITY: usize = 2 * SECTOR_BYTES as usize;
        const HEADER: u64 = 0x9000;
        const DATA: u64 = 0xa000;
        const STATUS: u64 = 0xb000;
        const UNSUPPORTED: u32 = 255;
        const FLUSHED: u64 = 0x1122334455667788;
        const UNFLUSHED: u64 = 0x123456789abcdef0;
        let mut disk = [0; CAPACITY];
        let mut flushed = [0; CAPACITY];
        let counters = binding::host_replay_disk(read_only, &mut disk, &mut flushed).unwrap();
        let block =
            ReferenceBlockDevice::new(vec![0x5a; CAPACITY], read_only, "Aether RAM disk").unwrap();
        let mut bus = MmioTransport::new(block, PVH_VM_ID);
        let mut memory = ram();
        let mut queue = DriverQueue::split(0, 0x3000, 4);
        let features = VIRTIO_F_VERSION_1
            | VIRTIO_BLK_F_BLK_SIZE
            | VIRTIO_BLK_F_FLUSH
            | if read_only { VIRTIO_BLK_F_RO } else { 0 };
        init(&mut bus, &mut memory, features, &[&queue]);
        let requests = [
            (VIRTIO_BLK_T_IN, 1_u64),
            (VIRTIO_BLK_T_OUT, 1),
            (VIRTIO_BLK_T_IN, 1),
            (VIRTIO_BLK_T_FLUSH, 1),
            (VIRTIO_BLK_T_IN, 2),
            (UNSUPPORTED, 1),
            (VIRTIO_BLK_T_GET_ID, 1),
            (VIRTIO_BLK_T_OUT, 1),
        ];
        for (kind, sector) in requests {
            let mut header = [0_u8; REQUEST_HEADER_BYTES];
            header[..size_of::<u32>()].copy_from_slice(&kind.to_le_bytes());
            header[REQUEST_HEADER_BYTES - size_of::<u64>()..]
                .copy_from_slice(&sector.to_le_bytes());
            memory.write(HEADER, &header).unwrap();
            let mut buffers = vec![(HEADER, REQUEST_HEADER_BYTES as u32, false)];
            match kind {
                VIRTIO_BLK_T_IN => buffers.push((DATA, SECTOR_BYTES as u32, true)),
                VIRTIO_BLK_T_GET_ID => buffers.push((DATA, ID_BYTES as u32, true)),
                VIRTIO_BLK_T_OUT => {
                    let word = if bus.device().stats().flushes == 0 {
                        memory
                            .write(
                                DATA + SECTOR_BYTES - size_of::<u64>() as u64,
                                &0x8877665544332211_u64.to_le_bytes(),
                            )
                            .unwrap();
                        FLUSHED
                    } else {
                        UNFLUSHED
                    };
                    memory.write(DATA, &word.to_le_bytes()).unwrap();
                    buffers.push((DATA, SECTOR_BYTES as u32, false));
                }
                _ => {}
            }
            buffers.push((STATUS, 1, true));
            let id = queue.post(&mut memory, &buffers);
            w32(&mut bus, &mut memory, reg::QUEUE_NOTIFY, 0);
            assert_eq!(queue.used(&memory).unwrap().0, id);
            if read_only && kind == VIRTIO_BLK_T_OUT {
                break;
            }
        }
        let stats = bus.device().stats();
        let b = counters.block;
        assert_eq!(disk, bus.device().disk());
        assert_eq!(flushed, bus.device().durable());
        if read_only {
            assert_eq!(disk, [0x5a; CAPACITY]);
            assert_eq!(flushed, disk);
        } else {
            let second = SECTOR_BYTES as usize;
            let first_word = second..second + size_of::<u64>();
            assert_eq!(disk[first_word.clone()], UNFLUSHED.to_le_bytes());
            assert_eq!(flushed[first_word], FLUSHED.to_le_bytes());
            assert_eq!(disk[..second], [0x5a; SECTOR_BYTES as usize]);
            assert_eq!(flushed[..second], [0x5a; SECTOR_BYTES as usize]);
        }
        assert_eq!(b.reads, stats.reads);
        assert_eq!(b.writes, stats.writes);
        assert_eq!(b.flushes, stats.flushes);
        assert_eq!(b.io_errors, stats.io_errors);
        assert_eq!(b.unsupported, stats.unsupported);
        assert_eq!(b.write_zeroes, stats.write_zeroes);
        assert_eq!(b.discards, stats.discards);
        assert_eq!(
            [b.q0, b.q1, b.q2, b.q3, b.q4, b.q5, b.q6, b.q7],
            stats.per_queue
        );
        let t = bus.stats();
        let actual = counters.block_bus;
        assert_eq!(actual.notifications, t.notifications);
        assert_eq!(actual.chains_captured, t.chains_captured);
        assert_eq!(actual.chains_completed, t.chains_completed);
        assert_eq!(actual.interrupts, t.interrupts);
        assert_eq!(actual.interrupts_suppressed, t.interrupts_suppressed);
        assert_eq!(actual.rejected_feature_sets, t.rejected_feature_sets);
        assert_eq!(counters.network.tx_frames, 0);
        assert_eq!(counters.vsock_commands, 0);
        check_block_reports(read_only, &counters, &disk, &flushed);
    }

    fn check_block_reports(
        read_only: bool,
        expected: &PvhDeviceCounters,
        expected_disk: &[u8],
        expected_flushed: &[u8],
    ) {
        use crate::hotset::HotSet;

        let replay = |mode: Restore, hotset: &[u8]| {
            let mut ram = [EMPTY_REGION];
            let mut bytes = vec![0; binding::host_output_limit() as usize];
            let mut order = vec![0; REPLAY_PAGES];
            let mut disk = vec![0xa5; expected_disk.len()];
            let mut flushed = vec![0xa5; expected_flushed.len()];
            let raw = binding::host_replay_block_report(
                mode,
                read_only,
                hotset,
                &mut disk,
                &mut flushed,
                &mut ram,
                &mut bytes,
                &mut order,
            )?;
            let report = PvhReport::decode(raw, &ram, bytes, order).unwrap();
            assert_eq!(&report.devices, expected);
            assert_eq!(disk, expected_disk);
            assert_eq!(flushed, expected_flushed);
            assert_eq!(
                report.guest.plan.regions()[0].memory_size,
                REPLAY_RAM as u64
            );
            assert!(report.guest.exits > 0);
            Ok::<_, Error>(report)
        };
        let direct = replay(Restore::Direct, &[]).unwrap();
        assert!(direct.fault_order.is_empty());
        let cold = HotSet::new(REPLAY_PAGES, &[]).unwrap().encode();
        for mode in [Restore::Minor, Restore::Missing] {
            let initial = match replay(mode, &cold) {
                Err(Error::RestoreUnavailable)
                    if std::env::var_os("VESPER_REQUIRE_UFFD").is_none() =>
                {
                    eprintln!("userfaultfd unavailable for {mode:?} block replay");
                    continue;
                }
                result => result.unwrap(),
            };
            assert_eq!(initial.faults.prefetch.prefetched, 0);
            assert_eq!(
                initial.fault_order.len() as u64,
                initial.faults.served.faults
            );
            let selected =
                HotSet::from_fault_order(REPLAY_PAGES, &initial.fault_order, REPLAY_PAGES).unwrap();
            assert!((1..REPLAY_PAGES).contains(&selected.len()));
            let warm = replay(mode, &selected.encode()).unwrap();
            assert_eq!(warm.faults.prefetch.prefetched, selected.len() as u64);
            assert_eq!(warm.faults.served.faults, 0);
            assert!(warm.fault_order.is_empty());
            for result in [initial, warm] {
                assert_eq!(result.guest.exits, direct.guest.exits);
                assert_eq!(result.guest.port_bytes, direct.guest.port_bytes);
            }
        }
    }

    #[test]
    fn configured_disk_replay_returns_final_and_last_flushed_images() {
        use crate::devices::block::SECTOR_BYTES;
        const SECTOR: usize = SECTOR_BYTES as usize;
        const CAPACITY: usize = SECTOR * 2;
        let mut disk = [0; CAPACITY];
        let mut flushed = [0; CAPACITY];
        assert_eq!(
            binding::host_replay_disk(false, &mut disk, &mut flushed[1..]),
            Err(Error::LoadFailed)
        );
        assert_eq!(disk, [0; CAPACITY]);
        assert_eq!(flushed, [0; CAPACITY]);
        check_disk_replay(false);
        check_disk_replay(true);
    }

    #[test]
    fn configured_guest_validates_and_borrows_descriptors() {
        use crate::devices::block::SECTOR_BYTES;
        use std::os::fd::AsFd;
        use std::os::unix::net::{UnixDatagram, UnixStream};

        let elf = crate::pvh::build_test_pvh_elf_reference(0x10_0000, &[0xf4]);
        let boot = PvhBoot {
            elf: &elf,
            command_line: "",
            ram_bytes: 2 << 20,
            backing: PvhBacking::Anonymous,
            irq: false,
        };
        let (control, control_peer) = UnixDatagram::pair().unwrap();
        let (first, first_peer) = UnixDatagram::pair().unwrap();
        let (second, second_peer) = UnixDatagram::pair().unwrap();
        let (stream, _peer) = UnixStream::pair().unwrap();
        let frames = [first.as_fd(), second.as_fd()];
        let devices = PvhDevices {
            frames: &frames,
            pairs: 2,
            control: Some(control.as_fd()),
            guest_cid: 19,
            disk_id: b"guest-19",
            disk_queues: 2,
            ..PvhDevices::default()
        };
        let original = [0x5a; SECTOR_BYTES as usize];
        let mut disk = original;
        let mut flushed = [0; SECTOR_BYTES as usize];
        let duplicate = [first.as_fd(), first.as_fd()];
        let wrong_kind = [stream.as_fd(), first.as_fd()];
        for invalid in [
            PvhDevices {
                frames: &frames[..1],
                ..devices
            },
            PvhDevices {
                frames: &duplicate,
                ..devices
            },
            PvhDevices {
                frames: &wrong_kind,
                ..devices
            },
            PvhDevices {
                control: Some(first.as_fd()),
                ..devices
            },
            PvhDevices {
                control: Some(stream.as_fd()),
                ..devices
            },
            PvhDevices {
                disk_queues: 0,
                ..devices
            },
            PvhDevices {
                guest_cid: 0,
                ..devices
            },
        ] {
            assert_eq!(
                boot.run_configured(&invalid, &mut disk, &mut flushed),
                Err(PvhBootError::LoadFailed)
            );
        }
        assert_eq!(
            boot.run_configured(&devices, &mut disk, &mut flushed[1..]),
            Err(PvhBootError::LoadFailed)
        );
        assert_eq!(disk, original);
        assert!(flushed.iter().all(|&byte| byte == 0));
        let result = boot.run_with_counters(&devices, &mut disk, &mut flushed);
        match probe_kvm() {
            Err(reason) => {
                assert!(
                    std::env::var_os("VESPER_REQUIRE_KVM").is_none(),
                    "{reason:?}"
                );
                assert_eq!(
                    result,
                    Err(PvhBootError::Guest(KvmError::Unavailable(reason)))
                );
                assert!(flushed.iter().all(|&byte| byte == 0));
            }
            Ok(_) => {
                let report = result.unwrap();
                assert!(report.guest.port_bytes.is_empty());
                assert_eq!(report.devices.block_bus.notifications, 0);
                assert_eq!(report.devices.network_bus.notifications, 0);
                assert_eq!(report.devices.vsock_bus.notifications, 0);
                assert_eq!(flushed, original);
            }
        }
        assert_eq!(disk, original);
        for (socket, peer) in [
            (control, control_peer),
            (first, first_peer),
            (second, second_peer),
        ] {
            peer.set_nonblocking(true).unwrap();
            assert_eq!(socket.send(&[1]).unwrap(), 1);
            let mut reply = [0];
            assert_eq!(peer.recv(&mut reply).unwrap(), 1);
            assert_eq!(reply, [1]);
        }
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_pvh_boot_image() {
        use crate::guest_mem::GuestMemory;
        use crate::pvh::{
            build_test_pvh_elf_reference, load_pvh_reference, parse_pvh_elf_reference,
        };
        use std::hint::black_box;

        const RAM: usize = 2 << 20;
        let elf = build_test_pvh_elf_reference(0x18_0000, &[0xf4]);
        let boot = PvhBoot {
            elf: &elf,
            command_line: "console=hvc0 quiet",
            ram_bytes: RAM as u64,
            backing: PvhBacking::Anonymous,
            irq: false,
        };
        let mut expected = vec![0; RAM];
        let mut actual = vec![0; RAM];
        let baseline = |output: &mut [u8]| {
            let mut ram = GuestMemory::new_reference(&[(0, boot.ram_bytes)]).unwrap();
            let elf = black_box(boot.elf);
            let image = parse_pvh_elf_reference(elf, &ram).unwrap();
            let cpu = load_pvh_reference(&image, elf, &mut ram, boot.command_line).unwrap();
            black_box(output).copy_from_slice(ram.region_bytes(0).unwrap().1);
            cpu.rip
        };
        let candidate = |output: &mut [u8]| black_box(&boot).load(black_box(output)).unwrap();
        assert_eq!(baseline(&mut expected), candidate(&mut actual));
        assert!(actual == expected);
        crate::port_abba::gate(
            "pvh_boot_image",
            || baseline(&mut expected),
            || candidate(&mut actual),
        );
    }

    #[test]
    fn threaded_replay_faults_a_proper_subset_of_each_image() {
        let mut order = vec![u64::MAX; REPLAY_PAGES];
        assert_eq!(
            binding::host_replay_demand(Restore::Direct, &mut order),
            Err(Error::LoadFailed)
        );
        assert_eq!(
            binding::host_replay_demand(Restore::Minor, &mut order[1..]),
            Err(Error::LoadFailed)
        );
        assert!(order.iter().all(|&slot| slot == u64::MAX));
        let mut previous = None;
        for mode in [Restore::Minor, Restore::Missing] {
            order.fill(u64::MAX);
            let status = binding::host_replay_demand(mode, &mut order);
            if status == Err(Error::RestoreUnavailable)
                && std::env::var_os("VESPER_REQUIRE_UFFD").is_none()
            {
                eprintln!("userfaultfd unavailable for threaded {mode:?} replay");
                continue;
            }
            let binding::HostFaults { prefetch, served } = status.unwrap();
            assert_eq!(prefetch.prefetched, 1);
            assert_eq!(prefetch.faults, 0);
            assert_eq!(served.prefetched, 0);
            assert_eq!(served.raced + served.zeroed, 0);
            let count = served.faults as usize;
            assert!((1..REPLAY_PAGES).contains(&count));
            assert_eq!(
                served.continued,
                if mode == Restore::Minor {
                    served.faults
                } else {
                    0
                }
            );
            assert_eq!(
                served.copied,
                if mode == Restore::Missing {
                    served.faults
                } else {
                    0
                }
            );
            let pages: Vec<_> = order[..count].iter().map(|&page| page as usize).collect();
            assert!(!pages.contains(&0), "prefetched page was reported");
            assert!(order[count..].iter().all(|&slot| slot == u64::MAX));
            let hot = crate::hotset::HotSet::from_fault_order(REPLAY_PAGES, &pages, REPLAY_PAGES)
                .unwrap();
            assert_eq!(hot.len(), count);
            if let Some(minor) = previous {
                assert_eq!(pages, minor);
            }
            previous = Some(pages);
        }
    }

    #[test]
    fn image_abi_rejects_invalid_demand_layouts_and_short_output_before_launch() {
        let elf = crate::pvh::build_test_pvh_elf_reference(0x10_0000, &[0xf4]);
        let mut memory = vec![0xa5; 2 << 20];
        let mut regions = [EMPTY_REGION];
        let mut output = vec![0xa5; binding::host_output_limit() as usize];
        let mut order = vec![u64::MAX; memory.len() / crate::PAGE_BYTES];
        let mut options = BootOptions {
            capacity: memory.len() as u64,
            shared: true,
            huge: false,
            irq: false,
            fault_mode: Restore::Direct,
        };
        assert_eq!(
            binding::host_run_image(
                options,
                binding::host_default_devices(),
                &elf,
                b"",
                b"",
                b"",
                &mut [],
                &mut [],
                &mut regions,
                &mut output[1..],
                &mut order
            ),
            Err(Error::LoadFailed)
        );
        for (mode, shared, huge, short) in [
            (Restore::Minor, false, false, false),
            (Restore::Missing, false, false, false),
            (Restore::Minor, true, true, false),
            (Restore::Missing, true, true, false),
            (Restore::Minor, true, false, true),
            (Restore::Missing, true, false, true),
        ] {
            options.fault_mode = mode;
            options.shared = shared;
            options.huge = huge;
            if !short {
                assert_eq!(
                    binding::host_copy_image(options, &elf, b"", b"", &mut memory),
                    Err(Error::LoadFailed)
                );
            }
            assert_eq!(
                binding::host_run_image(
                    options,
                    binding::host_default_devices(),
                    &elf,
                    b"",
                    b"",
                    b"",
                    &mut [],
                    &mut [],
                    &mut regions,
                    &mut output,
                    &mut order[usize::from(short)..]
                ),
                Err(Error::LoadFailed)
            );
        }
        assert!(memory.iter().chain(&output).all(|&byte| byte == 0xa5));
        assert!(order.iter().all(|&slot| slot == u64::MAX));
        options.capacity = u64::MAX;
        assert_eq!(binding::host_order_limit(options), 0);
        assert_eq!(regions, [EMPTY_REGION]);
    }

    #[test]
    fn extension_errors_use_the_kvm_ioctls_fallback() {
        use kvm_ioctls::{Cap, Kvm};

        const API: i32 = kvm_bindings::KVM_API_VERSION as i32;
        // /dev/null accepts an ordinary open but does not implement
        // KVM_CHECK_EXTENSION. Pass those same failures to both decoders.
        let file = Kvm::new_with_path(c"/dev/null").unwrap();
        let slots = file.check_extension_int(Cap::NrMemslots);
        let ro = file.check_extension_int(Cap::ReadonlyMem);
        assert!(slots < 0 && ro < 0);
        assert!(binding::host_capabilities(file.get_api_version(), slots, ro).is_none());
        let expected = (
            file.get_nr_memslots(),
            file.check_extension(Cap::ReadonlyMem),
        );
        for (slot_result, ro_result) in [(slots, ro), (0, ro), (slots, 0), (0, 0)] {
            let reported = binding::host_capabilities(API, slot_result, ro_result).unwrap();
            assert_eq!(
                (reported.max_slots as usize, reported.readonly_mem),
                expected
            );
        }
        let partial = binding::host_capabilities(API, slots, 1).unwrap();
        assert_eq!(partial.max_slots as usize, expected.0);
        assert!(partial.readonly_mem);
        let partial = binding::host_capabilities(API, 17, ro).unwrap();
        assert_eq!(partial.max_slots, 17);
        assert_eq!(partial.readonly_mem, expected.1);
    }

    #[test]
    fn guest_setup_errors_match_the_rust_operations() {
        assert_eq!(
            port_error(Error::UnexpectedExit(kvm_bindings::KVM_EXIT_HLT)),
            KvmError::UnexpectedExit("halted without port write".into())
        );
        let limits_raw = binding::host_probe(true).unwrap();
        let single = Limits {
            max_slots: 1,
            ..limits_raw
        };
        let slots = port(0, true).unwrap().plan.regions().to_vec();
        let plan = KvmSlotPlan::from_regions(GUEST_VM_ID, slots).unwrap();
        assert_eq!(
            guest_error(
                Error::HostUnavailable(Refusal::SlotLimit(single)),
                PORT_SLOTS
            ),
            KvmError::Plan(plan.verify_reference(&limits(single)).unwrap_err())
        );

        let file = kvm_ioctls::Kvm::new_with_path(c"/dev/null").unwrap();
        let errno = file.get_vcpu_mmap_size().unwrap_err().errno();
        for (op, expected) in [
            (Op::GetRunSize, "KVM_CREATE_VM"),
            (Op::MapCpu, "KVM_CREATE_VCPU"),
        ] {
            assert_eq!(
                guest_error(Error::Kvm(op, errno as u32), PORT_SLOTS),
                KvmError::Kvm {
                    op: expected,
                    errno
                }
            );
        }
    }

    #[test]
    fn replay_returns_verified_plans_and_guest_bytes() {
        assert_eq!(
            binding::host_probe(true).map(limits),
            Ok(KvmHostLimits::default())
        );
        let limits = KvmHostLimits::default();
        let code = PlannedRegion {
            slot: 0,
            flags: 0,
            guest_phys_addr: 0x1000,
            memory_size: crate::PAGE_SIZE_4K,
            userspace_addr: 0x10_0000,
        };
        let data = PlannedRegion {
            slot: 1,
            flags: KVM_MEM_READONLY,
            guest_phys_addr: 0x2000,
            userspace_addr: code.userspace_addr + code.memory_size,
            ..code
        };
        let expected = KvmSlotPlan::from_regions_reference(GUEST_VM_ID, vec![code, data])
            .unwrap()
            .verify_reference(&limits)
            .unwrap();
        let mut cases = 0;
        for value in u8::MIN..=u8::MAX {
            let run = port(value, true).unwrap();
            assert_eq!((run.port, run.value), (GUEST_PORT, value));
            assert_eq!(run.exits, 3);
            assert_eq!(comparable(&run.plan), comparable(&expected));
            cases += 1;
        }
        let ram = PlannedRegion {
            guest_phys_addr: 0,
            memory_size: REPLAY_RAM as u64,
            ..code
        };
        let expected = KvmSlotPlan::from_regions_reference(PVH_VM_ID, vec![ram])
            .unwrap()
            .verify_reference(&KvmHostLimits {
                readonly_mem: false,
                ..limits
            })
            .unwrap();
        let run = pvh(true).unwrap();
        assert_eq!(run.port_bytes, [0x78, 1]);
        assert_eq!(comparable(&run.plan), comparable(&expected));
        cases += 1;
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn reports_used_lengths_and_preserves_extra_capacity() {
        let mut regions = [EMPTY_REGION; PORT_SLOTS + 1];
        let mut bytes = [0xff; PVH_BYTES + 1];
        for pvh in [false, true] {
            regions.fill(EMPTY_REGION);
            bytes.fill(0xff);
            let run = binding::host_guest(pvh, 42, true, &mut regions, &mut bytes).unwrap();
            let (slots, written) = if pvh { (1, PVH_BYTES) } else { (PORT_SLOTS, 1) };
            assert_eq!(run.region_count, slots as u64);
            assert_eq!(run.byte_count, written as u64);
            assert!(regions[slots..].iter().all(|&r| r == EMPTY_REGION));
            assert!(bytes[written..].iter().all(|&byte| byte == 0xff));
        }
    }

    #[test]
    fn rejects_short_output_buffers_before_execution() {
        let mut slot = [EMPTY_REGION];
        let mut byte = [0xff];
        for pvh in [false, true] {
            assert_eq!(
                binding::host_guest(pvh, 0, true, &mut slot, &mut byte),
                Err(Error::LoadFailed)
            );
            assert_eq!(slot, [EMPTY_REGION]);
            assert_eq!(byte, [0xff]);
        }
    }

    fn comparable(plan: &VerifiedKvmSlotPlan) -> (u64, KvmHostLimits, Vec<PlannedRegion>) {
        // Each run allocates its own host addresses. Both constructors
        // verify alignment, coverage and disjointness before returning.
        KvmSlotPlan::from_regions_reference(plan.vm_id(), plan.regions().to_vec())
            .unwrap()
            .verify_reference(&plan.limits())
            .unwrap();
        let mut regions = plan.regions().to_vec();
        for region in &mut regions {
            region.userspace_addr = 0;
        }
        (plan.vm_id(), plan.limits(), regions)
    }

    #[test]
    fn live_host_or_refusal_agrees_with_rust() {
        assert_eq!(probe_kvm(), reference::probe_kvm());
        let port_result = |r: GuestRun| (r.port, r.value, comparable(&r.plan));
        let pvh_result = |r: PvhGuestRun| (r.port_bytes, comparable(&r.plan));
        assert_eq!(
            run_port_write_guest(42).map(port_result),
            reference::run_port_write_guest(42).map(port_result)
        );
        assert_eq!(
            run_pvh_guest().map(pvh_result),
            reference::run_pvh_guest().map(pvh_result)
        );
    }
}

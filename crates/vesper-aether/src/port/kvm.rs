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

fn port(value: u8, replay: bool) -> Result<GuestRun, KvmError> {
    let mut regions = [EMPTY_REGION; PORT_SLOTS];
    let mut byte = [0];
    let run = binding::host_guest(false, value, replay, &mut regions, &mut byte)
        .map_err(|error| guest_error(error, regions.len()))?;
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
            fault_mode: Restore::Direct,
        }
    }

    /// Populate all RAM and return the entry address without opening
    /// KVM. The destination must be exactly `ram_bytes` bytes long.
    pub fn load(&self, ram: &mut [u8]) -> Result<u64, PvhBootError> {
        binding::host_copy_image(self.setup(), self.elf, self.command_line.as_bytes(), ram)
            .map_err(Into::into)
    }

    /// Boot with the default Vesper devices and no block image. Output
    /// contains the guest's test-port and VirtIO console bytes in order.
    /// The returned plan describes mappings already released by the host.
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
        let mut ram = [EMPTY_REGION];
        let mut bytes = vec![0; binding::host_output_limit() as usize];
        let run = binding::host_run_image(
            self.setup(),
            devices.settings()?,
            self.elf,
            self.command_line.as_bytes(),
            devices.disk_id,
            disk,
            flushed,
            &mut ram,
            &mut bytes,
        )?;
        bytes.truncate(run.byte_count as usize);
        let plan = verify(PVH_VM_ID, &ram, run.limits)
            .map_err(|error| PvhBootError::Guest(error.into()))?;
        Ok(PvhGuestRun {
            port_bytes: bytes,
            exits: run.exits,
            plan,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_host::{GUEST_PORT, kvm as reference};
    use crate::slot_plan::KVM_MEM_READONLY;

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
        binding::host_replay_disk(false, &mut disk, &mut flushed).unwrap();
        let first_word = SECTOR..SECTOR + size_of::<u64>();
        assert_eq!(
            disk[first_word.clone()],
            0x123456789abcdef0_u64.to_le_bytes()
        );
        assert_eq!(flushed[first_word], 0x1122334455667788_u64.to_le_bytes());
        assert_eq!(disk[..SECTOR], [0x5a; SECTOR]);
        assert_eq!(flushed[..SECTOR], [0x5a; SECTOR]);
        binding::host_replay_disk(true, &mut disk, &mut flushed).unwrap();
        assert_eq!(disk, [0x5a; CAPACITY]);
        assert_eq!(flushed, disk);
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
        let result = boot.run_configured(&devices, &mut disk, &mut flushed);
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
                assert!(result.unwrap().port_bytes.is_empty());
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
    fn image_abi_rejects_helper_modes_and_short_output_before_launch() {
        let elf = crate::pvh::build_test_pvh_elf_reference(0x10_0000, &[0xf4]);
        let mut memory = vec![0xa5; 2 << 20];
        let mut regions = [EMPTY_REGION];
        let mut output = vec![0xa5; binding::host_output_limit() as usize];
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
                &mut [],
                &mut [],
                &mut regions,
                &mut output[1..]
            ),
            Err(Error::LoadFailed)
        );
        for mode in [Restore::Minor, Restore::Missing] {
            options.fault_mode = mode;
            assert_eq!(
                binding::host_copy_image(options, &elf, b"", &mut memory),
                Err(Error::LoadFailed)
            );
            assert_eq!(
                binding::host_run_image(
                    options,
                    binding::host_default_devices(),
                    &elf,
                    b"",
                    b"",
                    &mut [],
                    &mut [],
                    &mut regions,
                    &mut output
                ),
                Err(Error::LoadFailed)
            );
        }
        assert!(memory.iter().chain(&output).all(|&byte| byte == 0xa5));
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
        for value in u8::MIN..=u8::MAX {
            let run = port(value, true).unwrap();
            assert_eq!((run.port, run.value), (GUEST_PORT, value));
            assert_eq!(run.exits, 3);
            assert_eq!(run.plan.vm_id(), GUEST_VM_ID);
            assert_eq!(run.plan.regions().len(), PORT_SLOTS);
            assert_eq!(run.plan.regions()[1].flags, KVM_MEM_READONLY);
        }
        let run = pvh(true).unwrap();
        assert_eq!(run.port_bytes, [0x78, 1]);
        assert_eq!(run.plan.vm_id(), PVH_VM_ID);
        assert_eq!(run.plan.regions().len(), 1);
        assert_eq!(run.plan.regions()[0].memory_size, 2 << 20);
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

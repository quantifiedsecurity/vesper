//! Linux x86-64 adapter for the two built-in Vesper guests.
//! Keep the generated types private and rebuild a verified plan from
//! the returned region values. The guest mappings have been released.
#![deny(unsafe_code)]

use super::host_binding as binding;

use super::{GUEST_VM_ID, PVH_VM_ID};
use crate::host::{GuestRun, KvmError, PvhGuestRun, Unavailable};
use crate::slot_plan::{KvmHostLimits, KvmSlotPlan, PlanError, PlannedRegion, VerifiedKvmSlotPlan};
use binding::{
    vesper__aether_2boot__KvmHostLimits as Limits, vesper__aether_2boot__PlannedRegion as Region,
    vesper__aether_2boot__SlotError as Slot, vesper__aether_2kvm__error__KvmError as Error,
    vesper__aether_2kvm__error__Operation as Op, vesper__aether_2kvm__error__Refusal as Refusal,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_host::{GUEST_PORT, kvm as reference};
    use crate::slot_plan::KVM_MEM_READONLY;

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

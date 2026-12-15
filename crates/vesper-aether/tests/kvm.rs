//! Gated KVM execution (§37.5). The cloud host and CI runners have no
//! `/dev/kvm`, so this records `Unavailable` there; the guest run is asserted
//! only where KVM actually opened. `VESPER_REQUIRE_KVM=1` makes absence fail.
use vesper_aether::host::*;
use vesper_aether::slot_plan::KVM_MEM_READONLY;

const PORT_SLOTS: u32 = 2;

#[test]
fn kvm_guest_writes_port_or_reports_unavailable() {
    match probe_kvm() {
        Err(reason) => {
            assert!(
                std::env::var_os("VESPER_REQUIRE_KVM").is_none(),
                "VESPER_REQUIRE_KVM set but KVM unavailable: {reason:?}"
            );
            if cfg!(all(target_os = "linux", target_arch = "x86_64"))
                && !std::path::Path::new("/dev/kvm").exists()
            {
                assert_eq!(reason, Unavailable::DeviceAbsent { path: "/dev/kvm" });
            }
            if cfg!(not(target_os = "linux")) {
                assert_eq!(reason, Unavailable::UnsupportedPlatform);
            }
            assert_eq!(
                run_port_write_guest(0x2a).unwrap_err(),
                KvmError::Unavailable(reason.clone())
            );
            eprintln!("KVM UNAVAILABLE, no guest was run: {reason:?}");
        }
        Ok(limits) => {
            eprintln!("KVM available: {limits:?}");
            let run = run_port_write_guest(0x2a).expect("guest run");
            assert_eq!(run.port, 0x10);
            assert_eq!(run.value, 0x2a);
            assert_eq!(run.plan.regions().len(), PORT_SLOTS as usize);
            assert_eq!(run.plan.regions()[1].flags, KVM_MEM_READONLY);
            eprintln!("KVM guest ran: {run:?}");
        }
    }
}

#[test]
fn kvm_pvh_boot_or_reports_unavailable() {
    match probe_kvm() {
        Err(reason) => {
            assert!(
                std::env::var_os("VESPER_REQUIRE_KVM").is_none(),
                "VESPER_REQUIRE_KVM set but KVM unavailable: {reason:?}"
            );
            assert_eq!(
                run_pvh_guest().unwrap_err(),
                KvmError::Unavailable(reason.clone())
            );
            eprintln!("KVM UNAVAILABLE, no PVH guest was booted: {reason:?}");
        }
        Ok(_) => {
            let run = run_pvh_guest().expect("PVH guest run");
            // hvm_start_info.magic (0x336ec578) low byte, then version 1.
            assert_eq!(run.port_bytes, vec![0x78, 0x01]);
            eprintln!("KVM PVH guest ran: {run:?}");
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod common;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod runner {
    use super::*;
    use std::process::{Command, Output};
    use vesper_aether::slot_plan::{KvmHostLimits, KvmSlotPlan, PlanError, PlannedRegion};

    const LIVE: &str = "--host";
    const REPLAY: &str = "--replay-host";
    const PROBE: &str = "probe";
    const PORT: &str = "port";
    const PVH: &str = "pvh";
    const BLOCK: &str = "block";
    const BLOCK_SETUP: u32 = 15;
    const BLOCK_NOTIFIES: u32 = 4;
    const BLOCK_BUDGET: u32 = 65_536;
    const REPLAY_PASSED: &[u8] = b"Aether KVM_RUN replay passed\n";
    const EXIT_BUDGET: u32 = 16;
    const EXIT_OFFSET: usize = 16;
    const SKIP: i32 = 77;
    const PORT_NO: u16 = 0x10;
    const PVH_BYTES: &[u8] = &[0x78, 1];
    const NO_LIMITS: KvmHostLimits = KvmHostLimits {
        max_slots: 0,
        readonly_mem: false,
        guest_phys_bits: 0,
    };

    fn block_bytes() -> Vec<u8> {
        use vesper_aether::devices::block::{BlockDevice, SECTOR_BYTES};
        let disk = BlockDevice::new(vec![0x5a; 2 * SECTOR_BYTES as usize], false, "pvh").unwrap();
        common::block_guest(disk).0
    }

    fn runner() -> Command {
        Command::new(std::env::var_os("VESPER_AETHER_KVM").expect("missing Vesper KVM runner"))
    }

    fn invoke(mode: &str, args: &[&str]) -> Output {
        runner().arg(mode).args(args).output().unwrap()
    }

    struct Expected<'a> {
        limits: KvmHostLimits,
        regions: &'a [PlannedRegion],
        bytes: &'a [u8],
        errno: i32,
    }

    impl Expected<'_> {
        fn probe(limits: KvmHostLimits) -> Self {
            Self {
                limits,
                regions: &[],
                bytes: &[],
                errno: 0,
            }
        }

        fn check(&self, mode: &str, args: &[&str], status: i32) {
            let result = invoke(mode, args);
            assert_eq!(result.status.code(), Some(status), "{mode} {args:?}");
            let replay = mode == REPLAY;
            let query = match args[0] {
                PROBE => 0,
                PORT => 1,
                PVH => 2,
                BLOCK => 3,
                other => panic!("unexpected query {other}"),
            };
            // Live guests can have a different number of interrupted KVM_RUN calls.
            // Replay injects exactly one EINTR before the first I/O exit.
            let mut expected = b"AKV1".to_vec();
            expected.extend([
                query,
                u8::from(replay),
                u8::from(self.limits.readonly_mem),
                self.limits.guest_phys_bits,
            ]);
            expected.extend(self.limits.max_slots.to_le_bytes());
            expected.extend(self.errno.to_le_bytes());
            let exits = u32::from_le_bytes(
                result.stdout[EXIT_OFFSET..EXIT_OFFSET + size_of::<u32>()]
                    .try_into()
                    .unwrap(),
            );
            let port = if self.bytes.is_empty() {
                assert_eq!(exits, 0);
                0
            } else {
                let (mmio, budget) = if args[0] == BLOCK {
                    (BLOCK_SETUP + BLOCK_NOTIFIES, BLOCK_BUDGET)
                } else {
                    (0, EXIT_BUDGET)
                };
                let minimum = self.bytes.len() as u32 + mmio + 1;
                if replay {
                    assert_eq!(exits, minimum + 1);
                } else {
                    assert!((minimum..=budget).contains(&exits));
                }
                PORT_NO
            };
            expected.extend(exits.to_le_bytes());
            expected.extend(port.to_le_bytes());
            expected.extend([self.bytes.len() as u8, self.regions.len() as u8]);
            if !self.regions.is_empty() {
                KvmSlotPlan::from_regions(u64::from(query), self.regions.to_vec())
                    .unwrap()
                    .verify_reference(&self.limits)
                    .unwrap();
            }
            for slot in self.regions {
                expected.extend(slot.slot.to_le_bytes());
                expected.extend(slot.flags.to_le_bytes());
                expected.extend(slot.guest_phys_addr.to_le_bytes());
                expected.extend(slot.memory_size.to_le_bytes());
            }
            expected.extend(self.bytes);
            assert_eq!(result.stdout, expected, "{mode} {args:?}");
        }
    }

    #[test]
    #[ignore = "requires VESPER_AETHER_KVM pointing to the Vesper runner"]
    fn structured_host_replays_port_domain_and_pvh() {
        let limits = KvmHostLimits::default();
        Expected::probe(limits).check(REPLAY, &[PROBE], 0);
        let ram = PlannedRegion {
            slot: 0,
            flags: 0,
            guest_phys_addr: 0,
            memory_size: 2 << 20,
            userspace_addr: 0x10_0000,
        };
        Expected {
            limits: KvmHostLimits {
                readonly_mem: false,
                ..limits
            },
            regions: &[ram],
            bytes: PVH_BYTES,
            errno: 0,
        }
        .check(REPLAY, &[PVH], 0);
        Expected {
            limits,
            regions: &[ram],
            bytes: &block_bytes(),
            errno: 0,
        }
        .check(REPLAY, &[BLOCK], 0);
        let code = PlannedRegion {
            guest_phys_addr: 0x1000,
            memory_size: vesper_aether::PAGE_SIZE_4K,
            ..ram
        };
        let data = PlannedRegion {
            slot: 1,
            flags: KVM_MEM_READONLY,
            guest_phys_addr: 0x2000,
            userspace_addr: code.userspace_addr + code.memory_size,
            ..code
        };
        for value in u8::MIN..=u8::MAX {
            Expected {
                limits,
                regions: &[code, data],
                bytes: &[value],
                errno: 0,
            }
            .check(REPLAY, &[PORT, &value.to_string()], 0);
        }
        for bad in [
            &[][..],
            &[PORT],
            &[PORT, ""],
            &[PORT, "256"],
            &[PORT, "-1"],
            &[PORT, "1x"],
            &[PORT, "0", "extra"],
            &[PVH, "1"],
            &[BLOCK, "1"],
            &[PROBE, "x"],
            &["unknown"],
        ] {
            let result = invoke(REPLAY, bad);
            assert_eq!(result.status.code(), Some(1));
            assert!(result.stdout.is_empty());
        }
    }

    #[test]
    #[ignore = "requires VESPER_AETHER_KVM pointing to the Vesper runner"]
    fn structured_host_matches_linux() {
        const VALUE: u8 = 42;
        let value = VALUE.to_string();
        let port_args = [PORT, &value];
        // The full ioctl replay, including the AF_UNIX frame exchanges,
        // must complete even on a host that refuses the live guests.
        let probe = probe_kvm();
        let smoke = runner().output().unwrap();
        assert_eq!(smoke.stdout, REPLAY_PASSED);
        let both_guests = probe
            .as_ref()
            .is_ok_and(|limits| limits.readonly_mem && limits.max_slots >= PORT_SLOTS);
        assert_eq!(
            smoke.status.code(),
            Some(if both_guests { 0 } else { SKIP })
        );
        let limits = match probe {
            Ok(limits) => limits,
            Err(reason) => {
                assert!(
                    std::env::var_os("VESPER_REQUIRE_KVM").is_none()
                        && std::env::var_os("VESPER_AETHER_REQUIRE_KVM").is_none(),
                    "{reason:?}"
                );
                let errno = match reason {
                    Unavailable::DeviceAbsent { .. } => libc::ENOENT,
                    Unavailable::KernelRefused { errno, .. } => errno,
                    Unavailable::MissingFeature(_) => 0,
                    _ => panic!("unexpected Linux KVM probe error {reason:?}"),
                };
                let expected = Expected {
                    errno,
                    ..Expected::probe(NO_LIMITS)
                };
                for args in [&[PROBE][..], &port_args, &[PVH], &[BLOCK]] {
                    expected.check(LIVE, args, SKIP);
                }
                eprintln!("matched probe and guest refusal {reason:?}, live execution skipped");
                return;
            }
        };
        Expected::probe(limits).check(LIVE, &[PROBE], 0);
        if both_guests {
            let guest = run_port_write_guest(VALUE).unwrap();
            assert_eq!(guest.port, PORT_NO);
            Expected {
                limits,
                regions: guest.plan.regions(),
                bytes: &[guest.value],
                errno: 0,
            }
            .check(LIVE, &port_args, 0);
        } else {
            let expected = if limits.readonly_mem {
                KvmError::Plan(PlanError::TooManyRegions {
                    count: PORT_SLOTS as usize,
                    max: limits.max_slots as usize,
                })
            } else {
                KvmError::Unavailable(Unavailable::MissingFeature("KVM_CAP_READONLY_MEM"))
            };
            assert_eq!(run_port_write_guest(VALUE).unwrap_err(), expected);
            Expected::probe(limits).check(LIVE, &port_args, SKIP);
        }
        let guest = run_pvh_guest().unwrap();
        Expected {
            limits,
            regions: guest.plan.regions(),
            bytes: &guest.port_bytes,
            errno: 0,
        }
        .check(LIVE, &[PVH], 0);
        Expected {
            limits,
            regions: guest.plan.regions(),
            bytes: &block_bytes(),
            errno: 0,
        }
        .check(LIVE, &[BLOCK], 0);
    }
}

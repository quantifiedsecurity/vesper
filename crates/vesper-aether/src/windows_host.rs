//! Windows x86_64 host bindings for the Aether port-write guest.
#![allow(unsafe_code)]

use crate::host::{Unavailable, WhpxError, WhpxGuestRun};
use std::ptr::{from_mut, from_ref, null_mut};
use windows_sys::Win32::System::Hypervisor::*;

const VP_COUNT: u32 = 1;
const BOOT_VP: u32 = 0;
const WHPX_PAGE_BYTES: usize = 4096;
const CODE_GPA: u64 = 0;
const TEST_PORT: u8 = 0x10;
const MOV_AL_IMMEDIATE: u8 = 0xB0;
const OUT_IMMEDIATE_AL: u8 = 0xE6;
const HLT: u8 = 0xF4;
const REAL_MODE_CODE_LIMIT: u32 = 0xffff;
const PRESENT_RING_ZERO_CODE_ACCESSED: u16 = 0x9b;
const RFLAGS_RESERVED_ONE: u64 = 1 << 1;
// WHV_X64_IO_PORT_ACCESS_INFO: IsWrite=1, AccessSize=1, StringOp=0, RepPrefix=0.
const BYTE_PORT_WRITE: u32 = 0b0011;
const REGISTER_VALUE_BYTES: usize = 16;
const RUN_EXIT_BYTES: usize = 224;
const RUN_EXIT_UNION_OFFSET: usize = 48;

// windows-sys omits the SDK's 16-byte alignment on WHV_UINT128. The
// register array and exit context both contain it indirectly.
#[repr(C, align(16))]
struct Aligned<T>(T);

const _: () = {
    assert!(size_of::<WHV_REGISTER_VALUE>() == REGISTER_VALUE_BYTES);
    assert!(size_of::<Aligned<WHV_RUN_VP_EXIT_CONTEXT>>() == RUN_EXIT_BYTES);
    assert!(std::mem::offset_of!(WHV_RUN_VP_EXIT_CONTEXT, Anonymous) == RUN_EXIT_UNION_OFFSET);
};

#[repr(C, align(4096))]
struct GuestPage([u8; WHPX_PAGE_BYTES]);

struct Partition {
    handle: WHV_PARTITION_HANDLE,
    code: Option<Box<GuestPage>>,
}

impl Drop for Partition {
    fn drop(&mut self) {
        // SAFETY: This guard owns the handle. Deleting the partition also
        // releases its virtual processor and GPA mappings.
        if unsafe { WHvDeletePartition(self.handle) } < 0
            && let Some(code) = self.code.take()
        {
            // The hypervisor may still hold the host address.
            Box::leak(code);
        }
    }
}

fn check(op: &'static str, hresult: i32) -> Result<(), WhpxError> {
    if hresult < 0 {
        Err(WhpxError::Api { op, hresult })
    } else {
        Ok(())
    }
}

/// Query Windows Hypervisor Platform availability.
pub fn probe_whpx() -> Result<(), Unavailable> {
    let mut present = 0i32;
    // SAFETY: HypervisorPresent returns a Windows BOOL in the supplied buffer.
    let hresult = unsafe {
        WHvGetCapability(
            WHvCapabilityCodeHypervisorPresent,
            from_mut(&mut present).cast(),
            size_of::<i32>() as u32,
            null_mut(),
        )
    };
    if hresult < 0 {
        Err(Unavailable::WhpxRefused {
            op: "WHvGetCapability",
            hresult,
        })
    } else if present == 0 {
        Err(Unavailable::MissingFeature("WHPX hypervisor present"))
    } else {
        Ok(())
    }
}

/// Run a fixed 16-bit guest on a Windows x86_64 host until its first port exit.
pub fn run_whpx_port_write_guest(value: u8) -> Result<WhpxGuestRun, WhpxError> {
    probe_whpx().map_err(WhpxError::Unavailable)?;

    let mut code = Box::new(GuestPage([HLT; WHPX_PAGE_BYTES]));
    let instructions = [MOV_AL_IMMEDIATE, value, OUT_IMMEDIATE_AL, TEST_PORT];
    code.0[..instructions.len()].copy_from_slice(&instructions);
    let mut handle: WHV_PARTITION_HANDLE = 0;
    // SAFETY: The output pointer is valid, and on success the guard owns the handle.
    check("WHvCreatePartition", unsafe {
        WHvCreatePartition(&mut handle)
    })?;
    let partition = Partition {
        handle,
        code: Some(code),
    };

    // SAFETY: The guard owns the partition and the property is a UINT32.
    check("WHvSetPartitionProperty", unsafe {
        WHvSetPartitionProperty(
            partition.handle,
            WHvPartitionPropertyCodeProcessorCount,
            from_ref(&VP_COUNT).cast(),
            size_of::<u32>() as u32,
        )
    })?;
    // SAFETY: The partition has its required processor count.
    check("WHvSetupPartition", unsafe {
        WHvSetupPartition(partition.handle)
    })?;
    let code = partition.code.as_deref().expect("guest page installed");
    // SAFETY: The page is aligned, read-only to the guest, and owned by the
    // guard until after partition deletion. No guest can write into Rust memory.
    check("WHvMapGpaRange", unsafe {
        WHvMapGpaRange(
            partition.handle,
            from_ref(code).cast(),
            CODE_GPA,
            WHPX_PAGE_BYTES as u64,
            WHvMapGpaRangeFlagRead | WHvMapGpaRangeFlagExecute,
        )
    })?;
    // SAFETY: The partition is set up with one processor slot.
    check("WHvCreateVirtualProcessor", unsafe {
        WHvCreateVirtualProcessor(partition.handle, BOOT_VP, 0)
    })?;

    let registers = [WHvX64RegisterCs, WHvX64RegisterRip, WHvX64RegisterRflags];
    let values = Aligned([
        WHV_REGISTER_VALUE {
            Segment: WHV_X64_SEGMENT_REGISTER {
                Base: 0,
                Limit: REAL_MODE_CODE_LIMIT,
                Selector: 0,
                Anonymous: WHV_X64_SEGMENT_REGISTER_0 {
                    Attributes: PRESENT_RING_ZERO_CODE_ACCESSED,
                },
            },
        },
        WHV_REGISTER_VALUE { Reg64: CODE_GPA },
        WHV_REGISTER_VALUE {
            Reg64: RFLAGS_RESERVED_ONE,
        },
    ]);
    // SAFETY: Each register has a corresponding initialized value of its ABI type.
    check("WHvSetVirtualProcessorRegisters", unsafe {
        WHvSetVirtualProcessorRegisters(
            partition.handle,
            BOOT_VP,
            registers.as_ptr(),
            registers.len() as u32,
            values.0.as_ptr(),
        )
    })?;

    let mut exit = Aligned(WHV_RUN_VP_EXIT_CONTEXT::default());
    // SAFETY: The vCPU exists and the output buffer has the SDK layout and size.
    check("WHvRunVirtualProcessor", unsafe {
        WHvRunVirtualProcessor(
            partition.handle,
            BOOT_VP,
            from_mut(&mut exit).cast(),
            RUN_EXIT_BYTES as u32,
        )
    })?;
    let exit = exit.0;
    if exit.ExitReason != WHvRunVpExitReasonX64IoPortAccess {
        return Err(WhpxError::UnexpectedExit(exit.ExitReason));
    }
    // SAFETY: The exit discriminator selects IoPortAccess.
    let io = unsafe { exit.Anonymous.IoPortAccess };
    // SAFETY: AccessInfo is initialized by WHPX for I/O exits.
    let access_info = unsafe { io.AccessInfo.Anonymous._bitfield };
    if io.PortNumber != u16::from(TEST_PORT) || access_info != BYTE_PORT_WRITE {
        return Err(WhpxError::UnexpectedPortAccess {
            port: io.PortNumber,
            access_info,
        });
    }
    Ok(WhpxGuestRun {
        port: io.PortNumber,
        value: io.Rax as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_writes_byte_through_whpx() {
        if let Err(reason @ Unavailable::MissingFeature(_)) = probe_whpx() {
            eprintln!("WHPX guest unavailable: {reason:?}");
            return;
        }
        for value in [0x00, 0xa5, 0xff] {
            assert_eq!(
                run_whpx_port_write_guest(value),
                Ok(WhpxGuestRun {
                    port: TEST_PORT.into(),
                    value
                })
            );
        }
    }
}

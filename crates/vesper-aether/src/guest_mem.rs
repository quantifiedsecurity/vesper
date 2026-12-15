//! Bounded guest RAM model for the device models and PVH loader.
//!
//! Guest physical memory is a small set of page-aligned, non-overlapping
//! regions backed by ordinary host bytes. Every access must lie inside one
//! region; anything else is a typed [`MemError`], never a partial access.
//! This is a host model: it is not mapped into a KVM guest (the gated KVM path
//! copies it into its own anonymous mapping).
#![forbid(unsafe_code)]

use crate::PAGE_SIZE_4K;
use crate::virtio::{AuthorizedRange, DeviceAccess};

/// Total RAM ceiling for the model (1 GiB).
pub const MAX_GUEST_RAM_BYTES: u64 = 1 << 30;
/// Region count ceiling.
pub const MAX_GUEST_REGIONS: usize = 16;
/// Words per region of a `(gpa, len)` layout.
pub(crate) const LAYOUT_WORDS_PER_REGION: usize = 2;
/// Every region's `(gpa, len)` words.
#[cfg_attr(not(feature = "vesper-port"), allow(dead_code))]
pub(crate) const MAX_LAYOUT_WORDS: usize = LAYOUT_WORDS_PER_REGION * MAX_GUEST_REGIONS;
/// Words per region of the port's `(gpa, offset, len)` table.
const TABLE_WORDS_PER_REGION: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemError {
    NoRegions,
    TooManyRegions,
    EmptyRegion,
    Unaligned,
    Overflow,
    Overlap,
    TooLarge,
    /// The access is not contained in one RAM region.
    OutOfBounds {
        gpa: u64,
        len: u64,
    },
}
impl std::fmt::Display for MemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for MemError {}

/// One region: its guest address, and where its bytes sit in `bytes`.
#[derive(Clone, Copy, Debug)]
struct Region {
    gpa: u64,
    offset: usize,
    len: usize,
}

/// Guest RAM: sorted, page-aligned, non-overlapping regions, stored one
/// after another in a single host buffer (so the Vesper device code can
/// take all of guest RAM as one slice).
#[derive(Clone, Debug)]
pub struct GuestMemory {
    regions: Vec<Region>,
    bytes: Vec<u8>,
    /// `regions` as `(gpa, offset, len)` words for the Vesper port.
    table: Vec<u64>,
}

impl GuestMemory {
    /// `layout` is `(guest_physical_address, byte_len)` per region.
    pub fn new(layout: &[(u64, u64)]) -> Result<Self, MemError> {
        let mut flat = Vec::with_capacity(layout.len() * LAYOUT_WORDS_PER_REGION);
        for &(gpa, len) in layout {
            flat.push(gpa);
            flat.push(len);
        }
        let mut table = vec![0u64; layout.len() * TABLE_WORDS_PER_REGION];
        let total = crate::binding::guest_mem_plan(&flat, &mut table).map_err(MemError::from)?;
        let total_usize = usize::try_from(total).map_err(|_| MemError::TooLarge)?;
        let mut regions = Vec::with_capacity(layout.len());
        for chunk in table.as_chunks::<TABLE_WORDS_PER_REGION>().0 {
            regions.push(Region {
                gpa: chunk[0],
                offset: usize::try_from(chunk[1]).map_err(|_| MemError::TooLarge)?,
                len: usize::try_from(chunk[2]).map_err(|_| MemError::TooLarge)?,
            });
        }
        Ok(Self {
            regions,
            bytes: vec![0; total_usize],
            table,
        })
    }

    /// The Rust implementation of [`GuestMemory::new`], kept for differential
    /// tests until the port flips.
    #[doc(hidden)]
    pub fn new_reference(layout: &[(u64, u64)]) -> Result<Self, MemError> {
        if layout.is_empty() {
            return Err(MemError::NoRegions);
        }
        if layout.len() > MAX_GUEST_REGIONS {
            return Err(MemError::TooManyRegions);
        }
        let mut sorted = layout.to_vec();
        sorted.sort_unstable_by_key(|r| r.0);
        let mut total = 0u64;
        let mut prev_end = 0u64;
        let mut regions = Vec::with_capacity(sorted.len());
        for (i, &(gpa, len)) in sorted.iter().enumerate() {
            if len == 0 {
                return Err(MemError::EmptyRegion);
            }
            if !gpa.is_multiple_of(PAGE_SIZE_4K) || !len.is_multiple_of(PAGE_SIZE_4K) {
                return Err(MemError::Unaligned);
            }
            let end = gpa.checked_add(len).ok_or(MemError::Overflow)?;
            if i > 0 && gpa < prev_end {
                return Err(MemError::Overlap);
            }
            total = total.checked_add(len).ok_or(MemError::Overflow)?;
            if total > MAX_GUEST_RAM_BYTES {
                return Err(MemError::TooLarge);
            }
            prev_end = end;
            let offset = regions.last().map_or(0, |r: &Region| r.offset + r.len);
            regions.push(Region {
                gpa,
                offset,
                len: usize::try_from(len).map_err(|_| MemError::TooLarge)?,
            });
        }
        let total = regions.last().map_or(0, |r| r.offset + r.len);
        Ok(Self {
            table: regions
                .iter()
                .flat_map(|r| [r.gpa, r.offset as u64, r.len as u64])
                .collect(),
            regions,
            bytes: vec![0; total],
        })
    }

    /// `(gpa, len)` of every region, ascending.
    pub fn layout(&self) -> Vec<(u64, u64)> {
        self.regions.iter().map(|r| (r.gpa, r.len as u64)).collect()
    }

    /// The layout as `(gpa, len)` word pairs in `out`, without allocating;
    /// returns the number of words written.
    #[cfg_attr(not(feature = "vesper-port"), allow(dead_code))]
    pub(crate) fn layout_words(&self, out: &mut [u64; MAX_LAYOUT_WORDS]) -> usize {
        for (i, r) in self.regions.iter().enumerate() {
            out[LAYOUT_WORDS_PER_REGION * i] = r.gpa;
            out[LAYOUT_WORDS_PER_REGION * i + 1] = r.len as u64;
        }
        LAYOUT_WORDS_PER_REGION * self.regions.len()
    }

    /// All of guest RAM as one slice, with its `(gpa, offset, len)` region
    /// words, for the Vesper device code.
    pub(crate) fn port_view(&self) -> (&[u8], &[u64]) {
        (&self.bytes, &self.table)
    }

    /// The PVH loader resolves GPAs using the paired layout words.
    #[cfg(feature = "vesper-port")]
    pub(crate) fn boot_memory(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// Return the whole device range or an empty slice for an unmapped range.
    /// Callers must validate its size before writing any bytes.
    #[cfg(feature = "vesper-port")]
    pub(crate) fn device_range_mut(&mut self, gpa: u64, len: usize) -> &mut [u8] {
        match self.locate(gpa, len as u64) {
            Ok(at) => &mut self.bytes[at..at + len],
            Err(_) => &mut [],
        }
    }

    /// The Rust loader and device differentials must not call the candidate
    /// memory operations when both implementations are linked.
    pub(crate) fn write_reference(&mut self, gpa: u64, bytes: &[u8]) -> Result<(), MemError> {
        #[cfg(feature = "vesper-port")]
        {
            let off = self.locate_reference(gpa, bytes.len() as u64)?;
            self.bytes[off..off + bytes.len()].copy_from_slice(bytes);
            Ok(())
        }
        #[cfg(not(feature = "vesper-port"))]
        self.write(gpa, bytes)
    }

    pub(crate) fn zero_reference(&mut self, gpa: u64, len: u64) -> Result<(), MemError> {
        #[cfg(feature = "vesper-port")]
        {
            let off = self.locate_reference(gpa, len)?;
            let n = usize::try_from(len).map_err(|_| MemError::TooLarge)?;
            self.bytes[off..off + n].fill(0);
            Ok(())
        }
        #[cfg(not(feature = "vesper-port"))]
        self.fill_zero(gpa, len)
    }

    /// Read-write device authorizations covering exactly the guest RAM.
    pub fn ram_authorizations(&self) -> Vec<AuthorizedRange> {
        self.layout()
            .into_iter()
            .map(|(guest_start, byte_len)| AuthorizedRange {
                guest_start,
                byte_len,
                access: DeviceAccess::ReadWrite,
            })
            .collect()
    }

    /// The offset in `bytes` of `[gpa, gpa + len)`, which must lie inside
    /// one region.
    pub(crate) fn locate(&self, gpa: u64, len: u64) -> Result<usize, MemError> {
        let off =
            crate::binding::guest_mem_locate(&self.table, gpa, len).map_err(MemError::from)?;
        usize::try_from(off).map_err(|_| MemError::OutOfBounds { gpa, len })
    }

    /// The Rust implementation of `locate`, exposed for differential tests.
    #[doc(hidden)]
    pub fn locate_reference(&self, gpa: u64, len: u64) -> Result<usize, MemError> {
        let oob = MemError::OutOfBounds { gpa, len };
        let end = gpa.checked_add(len).ok_or(oob)?;
        for r in &self.regions {
            let r_end = r.gpa + r.len as u64;
            if r.gpa <= gpa && end <= r_end {
                return Ok(r.offset + usize::try_from(gpa - r.gpa).map_err(|_| oob)?);
            }
        }
        Err(oob)
    }

    /// Whether `[gpa, gpa + len)` lies inside one region.
    pub fn contains(&self, gpa: u64, len: u64) -> bool {
        self.locate(gpa, len).is_ok()
    }

    pub fn read(&self, gpa: u64, out: &mut [u8]) -> Result<(), MemError> {
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::guest_mem_read(&self.table, gpa, &self.bytes, out)
                .map_err(MemError::from)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            let off = self.locate(gpa, out.len() as u64)?;
            out.copy_from_slice(&self.bytes[off..off + out.len()]);
            Ok(())
        }
    }

    pub fn write(&mut self, gpa: u64, bytes: &[u8]) -> Result<(), MemError> {
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::guest_mem_write(&self.table, gpa, bytes, &mut self.bytes)
                .map_err(MemError::from)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            let off = self.locate(gpa, bytes.len() as u64)?;
            self.bytes[off..off + bytes.len()].copy_from_slice(bytes);
            Ok(())
        }
    }

    /// Zero-fills `[gpa, gpa + len)`.
    pub fn fill_zero(&mut self, gpa: u64, len: u64) -> Result<(), MemError> {
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::guest_mem_zero(&self.table, gpa, len, &mut self.bytes)
                .map_err(MemError::from)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            let off = self.locate(gpa, len)?;
            let n = usize::try_from(len).map_err(|_| MemError::TooLarge)?;
            self.bytes[off..off + n].fill(0);
            Ok(())
        }
    }

    pub fn read_u16(&self, gpa: u64) -> Result<u16, MemError> {
        let mut b = [0; 2];
        self.read(gpa, &mut b)?;
        Ok(u16::from_le_bytes(b))
    }
    pub fn read_u32(&self, gpa: u64) -> Result<u32, MemError> {
        let mut b = [0; 4];
        self.read(gpa, &mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    pub fn read_u64(&self, gpa: u64) -> Result<u64, MemError> {
        let mut b = [0; 8];
        self.read(gpa, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    /// Borrow of one whole region's bytes, for copying into a real mapping.
    pub fn region_bytes(&self, index: usize) -> Option<(u64, &[u8])> {
        self.regions
            .get(index)
            .map(|r| (r.gpa, &self.bytes[r.offset..r.offset + r.len]))
    }
}

#[cfg(all(test, feature = "vesper-port"))]
mod transfers {
    use super::*;
    use std::hint::black_box;

    #[test]
    fn transfers_match_single_region_access() {
        let layout = [(0x4000, 4096), (0x2000, 4096), (0x1000, 4096)];
        let mut guest = GuestMemory::new(&layout).unwrap();
        let mut rust = GuestMemory::new_reference(&layout).unwrap();
        let data = (0..=4096).map(|i| i as u8).collect::<Vec<_>>();
        for boundary in [0x1000_u64, 0x2000, 0x3000, 0x4000, 0x5000, u64::MAX] {
            for delta in -16..=1 {
                let gpa = boundary.wrapping_add_signed(delta);
                for size in [0, 1, 2, 7, 8, 16, 127, 4096, 4097] {
                    let len = size as u64;
                    let at = rust.locate_reference(gpa, len);
                    let status = at.map(|_| ());
                    let input = &data[..size];
                    if let Ok(off) = at {
                        rust.bytes[off..off + size].copy_from_slice(input);
                    }
                    assert_eq!(guest.write(gpa, input), status);
                    assert_eq!(guest.bytes, rust.bytes);
                    let mut output = vec![0x5a; size];
                    let mut expected = output.clone();
                    if let Ok(off) = at {
                        expected.copy_from_slice(&rust.bytes[off..off + size]);
                        rust.bytes[off..off + size].fill(0);
                    }
                    assert_eq!(guest.read(gpa, &mut output), status);
                    assert_eq!(output, expected);
                    assert_eq!(guest.fill_zero(gpa, len), status);
                    assert_eq!(guest.bytes, rust.bytes);
                }
            }
        }
        let value = 0x1234_5678_9abc_def0_u64;
        guest.write(0x1ff8, &value.to_le_bytes()).unwrap();
        assert_eq!(
            guest.fill_zero(0x1ff8, u64::MAX),
            Err(MemError::OutOfBounds {
                gpa: 0x1ff8,
                len: u64::MAX
            })
        );
        assert_eq!(guest.read_u64(0x1ff8), Ok(value));
        assert_eq!(guest.read_u32(0x1ff8), Ok(value as u32));
        assert_eq!(guest.read_u16(0x1ff8), Ok(value as u16));
    }

    #[test]
    fn planner_visits_every_slot_in_reverse_layout() {
        let layout = (0..MAX_GUEST_REGIONS)
            .rev()
            .map(|i| (i as u64 * PAGE_SIZE_4K, PAGE_SIZE_4K))
            .collect::<Vec<_>>();
        let guest = GuestMemory::new(&layout).unwrap();
        let rust = GuestMemory::new_reference(&layout).unwrap();
        assert_eq!(guest.table, rust.table);
    }

    #[test]
    #[ignore = "benchmark; run in release with --ignored --nocapture"]
    fn abba_guest_transfer() {
        const SIZE: usize = 1024;
        const LEN: u64 = SIZE as u64;
        const COUNT: u64 = 256;

        fn run(guest: &mut GuestMemory, port: bool) -> u64 {
            let input = black_box([0x5a; SIZE]);
            let mut output = [0; SIZE];
            let mut checksum = 0;
            for i in 0..COUNT {
                let gpa = black_box(i * LEN);
                if port {
                    guest.write(gpa, &input).unwrap();
                    guest.read(gpa, &mut output).unwrap();
                    guest.fill_zero(gpa, LEN).unwrap();
                } else {
                    let at = guest.locate_reference(gpa, LEN).unwrap();
                    guest.bytes[at..at + SIZE].copy_from_slice(&input);
                    let at = guest.locate_reference(gpa, LEN).unwrap();
                    output.copy_from_slice(&guest.bytes[at..at + SIZE]);
                    let at = guest.locate_reference(gpa, LEN).unwrap();
                    guest.bytes[at..at + SIZE].fill(0);
                }
                checksum += u64::from(black_box(&output)[0]);
            }
            black_box(&guest.bytes);
            checksum
        }

        let mut rust = GuestMemory::new_reference(&[(0, COUNT * LEN)]).unwrap();
        let mut guest = rust.clone();
        assert_eq!(run(&mut rust, false), run(&mut guest, true));
        crate::port_abba::gate(
            "guest_transfer",
            || run(&mut rust, false),
            || run(&mut guest, true),
        );
    }
}

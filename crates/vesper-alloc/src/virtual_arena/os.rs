//! Platform address-space reservations shared by [`super::VirtualArena`] and
//! [`super::VirtualChunkBacking`].
//!
//! A [`Reservation`] is one contiguous range whose usable prefix
//! `[0, committed)` grows on demand:
//!
//! * Unix outside Miri: an anonymous private `mmap` (`MAP_NORESERVE` on
//!   Linux) with read/write protection, so "commit" only records the
//!   high-water mark and pages fault in lazily. Released tails go back with
//!   `madvise(MADV_FREE)` (falling back to `MADV_DONTNEED`). With the 2 MiB
//!   hint, the base is aligned to 2 MiB and Linux gets `madvise(MADV_HUGEPAGE)`.
//! * Windows outside Miri: `VirtualAlloc(MEM_RESERVE, PAGE_NOACCESS)`; the
//!   prefix is committed with `VirtualAlloc(MEM_COMMIT)` in 64 KiB steps and
//!   released tails are decommitted with `VirtualFree(MEM_DECOMMIT)`; drop
//!   releases with `VirtualFree(MEM_RELEASE)`.
//! * Elsewhere and under Miri: one eager `alloc_zeroed` from the global
//!   allocator.
use super::{HugePageStatus, VIRTUAL_PAGE, VirtualArenaError, VirtualBackingKind};
use std::ptr::NonNull;

/// Size of the huge-page hint and of the alignment it requests.
pub const HUGE_PAGE: usize = 2 << 20;

/// Granularity in which the Windows path commits pages.
#[cfg(all(windows, not(miri)))]
const COMMIT_STEP: usize = 64 * 1024;

pub(crate) struct Reserved {
    pub base: NonNull<u8>,
    #[cfg(all(windows, not(miri)))]
    pub allocation_base: NonNull<u8>,
    pub mapping_len: usize,
    pub kind: VirtualBackingKind,
    pub huge: HugePageStatus,
    pub guard_page: bool,
}

pub(crate) struct Reservation {
    base: NonNull<u8>,
    #[cfg(all(windows, not(miri)))]
    allocation_base: NonNull<u8>,
    len: usize,
    mapping_len: usize,
    committed: usize,
    kind: VirtualBackingKind,
    huge: HugePageStatus,
    guard_page: bool,
}

// SAFETY: a reservation uniquely owns its address range; access to the bytes
// is mediated by its owner through `&`/`&mut`.
unsafe impl Send for Reservation {}
// SAFETY: `&Reservation` exposes only the base address and counters.
unsafe impl Sync for Reservation {}

impl Reservation {
    /// Reserves `len` usable bytes (a nonzero multiple of [`VIRTUAL_PAGE`]).
    /// When `guard_page` is `true`, reserves an additional OS page at the end
    /// of the mapping and marks it inaccessible (`PROT_NONE` / `PAGE_NOACCESS`)
    /// so out-of-bounds writes trap immediately.
    pub fn new(len: usize, huge_hint: bool, guard_page: bool) -> Result<Self, VirtualArenaError> {
        debug_assert!(len > 0 && len.is_multiple_of(VIRTUAL_PAGE));
        let reserved = imp::reserve(len, huge_hint, guard_page)?;
        let committed = match reserved.kind {
            VirtualBackingKind::GlobalAllocator => len,
            _ => 0,
        };
        Ok(Self {
            base: reserved.base,
            #[cfg(all(windows, not(miri)))]
            allocation_base: reserved.allocation_base,
            len,
            mapping_len: reserved.mapping_len,
            committed,
            kind: reserved.kind,
            huge: reserved.huge,
            guard_page: reserved.guard_page,
        })
    }

    pub fn base(&self) -> NonNull<u8> {
        self.base
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn kind(&self) -> VirtualBackingKind {
        self.kind
    }

    pub fn huge(&self) -> HugePageStatus {
        self.huge
    }

    /// Whether a trailing OS guard page is active at the end of the mapping.
    pub fn has_guard_page(&self) -> bool {
        self.guard_page
    }

    /// Usable (Windows: committed; Unix: touched high-water) prefix length.
    pub fn committed(&self) -> usize {
        self.committed
    }

    /// Makes `[0, end)` readable and writable. Returns `false` (changing
    /// nothing) when the platform refuses to commit.
    pub fn commit(&mut self, end: usize) -> bool {
        debug_assert!(end <= self.len);
        if end <= self.committed {
            return true;
        }
        #[cfg(all(windows, not(miri)))]
        {
            let target = crate::port_binding::virtual_commit_target(
                end as u64,
                self.len as u64,
                COMMIT_STEP as u64,
            )
            .expect("commit target fits in u64") as usize;
            // SAFETY: `[committed, target)` lies inside our reservation.
            if !unsafe { imp::commit(self.base, self.committed, target) } {
                return false;
            }
            self.committed = target;
        }
        #[cfg(not(all(windows, not(miri))))]
        {
            self.committed = crate::port_binding::virtual_commit_target(
                end as u64,
                self.len as u64,
                VIRTUAL_PAGE as u64,
            )
            .expect("commit target fits in u64") as usize;
        }
        true
    }

    /// Returns the pages of `[from, committed)` to the operating system
    /// (rounded up to a page boundary at `from`). Their contents are lost.
    ///
    /// # Safety
    ///
    /// No live reference may point into `[from, committed)`.
    pub unsafe fn release_tail(&mut self, from: usize) {
        let Some(start) = crate::port_binding::virtual_release_tail_start(
            from as u64,
            self.committed as u64,
            self.len as u64,
        ) else {
            return;
        };
        let start = start as usize;
        match self.kind {
            VirtualBackingKind::GlobalAllocator => {}
            _ => {
                // SAFETY: caller contract; the range lies inside our mapping.
                unsafe { imp::release(self.base, start, self.committed) };
                self.committed = start;
            }
        }
    }

    /// Bytes of this reservation currently backed by transparent huge pages,
    /// read from `/proc/self/smaps` (Linux only; `None` elsewhere or when the
    /// mapping cannot be found).
    pub fn resident_huge_bytes(&self) -> Option<usize> {
        #[cfg(all(target_os = "linux", not(miri)))]
        {
            smaps_anon_huge(self.base.as_ptr() as usize, self.len)
        }
        #[cfg(not(all(target_os = "linux", not(miri))))]
        {
            None
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        #[cfg(all(windows, not(miri)))]
        let base = self.allocation_base;
        #[cfg(not(all(windows, not(miri))))]
        let base = self.base;
        // SAFETY: exactly the range from `reserve`; `&mut self` ends every
        // borrow of it.
        unsafe { imp::unreserve(base, self.mapping_len, self.kind) }
    }
}

/// Sums `AnonHugePages` over the smaps entries that overlap `[addr, addr+len)`.
#[cfg(all(target_os = "linux", not(miri)))]
fn smaps_anon_huge(addr: usize, len: usize) -> Option<usize> {
    let bytes = vesper_vm_sys::read_proc_self_smaps().ok()?;
    crate::port_binding::smaps_anon_huge_bytes(&bytes, addr as u64, len as u64)
        .map(|total| total as usize)
}

#[cfg(test)]
fn smaps_anon_huge_from_str(text: &str, addr: usize, len: usize) -> Option<usize> {
    crate::port_binding::smaps_anon_huge_bytes(text.as_bytes(), addr as u64, len as u64)
        .map(|total| total as usize)
}

#[cfg(test)]
fn smaps_anon_huge_from_str_reference(text: &str, addr: usize, len: usize) -> Option<usize> {
    addr.checked_add(len)?;
    let mut inside = false;
    let mut found = false;
    let mut total = 0u64;
    for line in text.lines() {
        let first = line.split_whitespace().next().unwrap_or("");
        if let Some((lo, hi)) = first.split_once('-')
            && let (Ok(lo), Ok(hi)) = (usize::from_str_radix(lo, 16), usize::from_str_radix(hi, 16))
        {
            inside = crate::port_binding::smaps_range_overlaps(
                lo as u64,
                hi as u64,
                addr as u64,
                len as u64,
            );
            found |= inside;
            continue;
        }
        if inside && let Some(rest) = line.strip_prefix("AnonHugePages:") {
            let kb: u64 = rest.trim().trim_end_matches("kB").trim().parse().ok()?;
            total = crate::port_binding::smaps_accumulate_kb(total, kb)?;
        }
    }
    found.then_some(total as usize)
}

#[cfg(all(unix, not(miri)))]
mod imp {
    use super::{HugePageStatus, Reserved, VIRTUAL_PAGE, VirtualArenaError, VirtualBackingKind};
    use std::ptr::NonNull;

    fn page_size() -> usize {
        let page = vesper_vm_sys::page_size();
        if page.bytes == 0 {
            VIRTUAL_PAGE
        } else {
            page.bytes
        }
    }

    fn map(len: usize) -> Option<NonNull<u8>> {
        let res = vesper_vm_sys::mmap_anon_rw(len);
        if res.errno != vesper_vm_sys::ZERO_ERRNO || res.addr == 0 {
            None
        } else {
            NonNull::new(res.addr as *mut u8)
        }
    }

    pub fn reserve(
        len: usize,
        huge_hint: bool,
        guard_page: bool,
    ) -> Result<Reserved, VirtualArenaError> {
        let page = if guard_page {
            page_size().max(VIRTUAL_PAGE)
        } else {
            VIRTUAL_PAGE
        };
        let layout = crate::port_binding::virtual_reserve_layout(
            len as u64,
            page as u64,
            huge_hint,
            guard_page,
            isize::MAX as u64,
        );
        if !layout.ok {
            return Err(VirtualArenaError::SizeOverflow);
        }
        let guard_offset = layout.guard_offset as usize;
        let guard_len = layout.guard_len as usize;
        let mapping_len = layout.mapping_len as usize;

        let (base, huge) = if !huge_hint {
            let p = map(mapping_len).ok_or(VirtualArenaError::ReserveFailed)?;
            (p, HugePageStatus::NotRequested)
        } else {
            // Over-reserve by one huge page, then trim both ends so the base is
            // 2 MiB aligned.
            let padded = layout.padded_len as usize;
            let raw = map(padded).ok_or(VirtualArenaError::ReserveFailed)?;
            let raw_addr = raw.as_ptr() as usize;
            let trim = crate::port_binding::virtual_huge_trim(
                raw_addr as u64,
                padded as u64,
                mapping_len as u64,
            );
            if !trim.ok {
                // SAFETY: unmapping the mapping we just created.
                unsafe { vesper_vm_sys::munmap(raw.as_ptr().addr(), padded) };
                return Err(VirtualArenaError::SizeOverflow);
            }
            let head = trim.head as usize;
            let tail = trim.tail as usize;
            // SAFETY: both trimmed pieces lie inside the mapping just created and
            // nothing refers to them.
            unsafe {
                if head > 0 {
                    vesper_vm_sys::munmap(raw.as_ptr().addr(), head);
                }
                if tail > 0 {
                    vesper_vm_sys::munmap(raw.as_ptr().add(head + mapping_len).addr(), tail);
                }
            }
            // SAFETY: `head < padded`, so the pointer stays inside the mapping.
            let base = unsafe { NonNull::new_unchecked(raw.as_ptr().add(head)) };
            #[cfg(target_os = "linux")]
            let huge = {
                // SAFETY: advisory call over the usable prefix of our own mapping.
                let status = unsafe { vesper_vm_sys::madvise_hugepage(base.as_ptr().addr(), len) };
                if status.code == vesper_vm_sys::STATUS_OK {
                    HugePageStatus::Advised
                } else {
                    HugePageStatus::Refused {
                        errno: status.errno,
                    }
                }
            };
            #[cfg(not(target_os = "linux"))]
            let huge = HugePageStatus::AlignedOnly;
            (base, huge)
        };

        if guard_page {
            // SAFETY: `[guard_offset, guard_offset + guard_len)` is the
            // host-page-aligned trailing page inside our owned mapping.
            let status = unsafe {
                vesper_vm_sys::mprotect_none(base.as_ptr().add(guard_offset).addr(), guard_len)
            };
            if status.code != vesper_vm_sys::STATUS_OK {
                // SAFETY: unmapping the mapping we just created.
                unsafe { vesper_vm_sys::munmap(base.as_ptr().addr(), mapping_len) };
                return Err(VirtualArenaError::ReserveFailed);
            }
        }

        Ok(Reserved {
            base,
            mapping_len,
            kind: VirtualBackingKind::Mmap,
            huge,
            guard_page,
        })
    }

    /// # Safety
    /// `[start, end)` lies in our mapping with no live borrows.
    pub unsafe fn release(base: NonNull<u8>, start: usize, end: usize) {
        // SAFETY: caller contract.
        let addr = unsafe { base.as_ptr().add(start) }.addr();
        let len = end - start;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            // SAFETY: caller contract; madvise does not unmap.
            let status = unsafe { vesper_vm_sys::madvise_free(addr, len) };
            if status.code == vesper_vm_sys::STATUS_OK {
                return;
            }
        }
        // SAFETY: caller contract.
        unsafe { vesper_vm_sys::madvise_dontneed(addr, len) };
    }

    /// # Safety
    /// `base`/`len` are exactly a range returned by `reserve`.
    pub unsafe fn unreserve(base: NonNull<u8>, len: usize, _kind: VirtualBackingKind) {
        // SAFETY: caller contract.
        unsafe { vesper_vm_sys::munmap(base.as_ptr().addr(), len) };
    }
}

#[cfg(all(windows, not(miri)))]
mod imp {
    use super::{
        HUGE_PAGE, HugePageStatus, Reserved, VIRTUAL_PAGE, VirtualArenaError, VirtualBackingKind,
    };
    use std::ptr::NonNull;
    use vesper_vm_sys::{
        PAGE_NOACCESS, PAGE_READWRITE, STATUS_OK, ZERO_ERRNO, virtual_commit, virtual_decommit,
        virtual_protect, virtual_release, virtual_reserve,
    };

    pub fn reserve(
        len: usize,
        huge_hint: bool,
        guard_page: bool,
    ) -> Result<Reserved, VirtualArenaError> {
        let layout = crate::port_binding::virtual_reserve_layout(
            len as u64,
            VIRTUAL_PAGE as u64,
            huge_hint,
            guard_page,
            isize::MAX as u64,
        );
        if !layout.ok || layout.padded_len > isize::MAX as u64 {
            return Err(VirtualArenaError::SizeOverflow);
        }
        let mapping_len = layout.padded_len as usize;
        let res = virtual_reserve(mapping_len);
        if res.errno != ZERO_ERRNO || res.addr == 0 {
            return Err(VirtualArenaError::ReserveFailed);
        }
        let allocation_base =
            NonNull::new(res.addr as *mut u8).ok_or(VirtualArenaError::ReserveFailed)?;
        let p = if huge_hint {
            let offset = allocation_base.as_ptr().align_offset(HUGE_PAGE);
            // SAFETY: u8 stride, power-of-two alignment and HUGE_PAGE slack.
            unsafe { allocation_base.add(offset) }
        } else {
            allocation_base
        };
        if guard_page {
            // SAFETY: `[len, len + VIRTUAL_PAGE)` is the trailing guard page
            // inside our owned reservation. Commit and explicitly mark it
            // `PAGE_NOACCESS` via `VirtualProtect` so out-of-bounds writes trap.
            let guard_addr = unsafe { p.as_ptr().add(len) }.addr();
            let committed = unsafe { virtual_commit(guard_addr, VIRTUAL_PAGE, PAGE_NOACCESS) };
            let protected_ok = if committed.errno == ZERO_ERRNO && committed.addr != 0 {
                unsafe { virtual_protect(guard_addr, VIRTUAL_PAGE, PAGE_NOACCESS) }.code
                    == STATUS_OK
            } else {
                false
            };
            if !protected_ok {
                // SAFETY: releasing the reservation we just created.
                unsafe { virtual_release(allocation_base.as_ptr().addr()) };
                return Err(VirtualArenaError::ReserveFailed);
            }
        }
        // Large pages need SeLockMemoryPrivilege and are committed eagerly
        // (MEM_LARGE_PAGES), which defeats lazy reservation: not attempted.
        let huge = if huge_hint {
            HugePageStatus::AlignedOnly
        } else {
            HugePageStatus::NotRequested
        };
        Ok(Reserved {
            base: p,
            allocation_base,
            mapping_len,
            kind: VirtualBackingKind::VirtualAlloc,
            huge,
            guard_page,
        })
    }

    /// # Safety
    /// `[start, end)` lies inside the reservation at `base`.
    pub unsafe fn commit(base: NonNull<u8>, start: usize, end: usize) -> bool {
        // SAFETY: caller contract.
        let addr = unsafe { base.as_ptr().add(start) }.addr();
        // SAFETY: commits pages of our own reservation.
        let res = unsafe { virtual_commit(addr, end - start, PAGE_READWRITE) };
        res.errno == ZERO_ERRNO && res.addr != 0
    }

    /// # Safety
    /// `[start, end)` lies inside the committed reservation, no live borrows.
    pub unsafe fn release(base: NonNull<u8>, start: usize, end: usize) {
        // SAFETY: caller contract.
        let addr = unsafe { base.as_ptr().add(start) }.addr();
        // SAFETY: decommits pages of our own reservation.
        unsafe { virtual_decommit(addr, end - start) };
    }

    /// # Safety
    /// `base` is exactly a reservation from `reserve`.
    pub unsafe fn unreserve(base: NonNull<u8>, _len: usize, _kind: VirtualBackingKind) {
        // SAFETY: caller contract.
        unsafe { virtual_release(base.as_ptr().addr()) };
    }

    #[cfg(test)]
    mod tests {
        use super::super::{COMMIT_STEP, Reservation};
        use super::*;
        use vesper_vm_sys::{MEM_COMMIT, MEM_FREE, MEM_RESERVE, MemoryBasicInfo, virtual_query};

        fn query(address: usize) -> MemoryBasicInfo {
            let res = virtual_query(address);
            assert_eq!(
                res.bytes_written,
                size_of::<MemoryBasicInfo>(),
                "{}",
                std::io::Error::from_raw_os_error(res.errno)
            );
            res.info
        }

        #[test]
        fn windows_reservation_page_states() {
            let len = HUGE_PAGE + VIRTUAL_PAGE;
            let mut reservation = Reservation::new(len, true, true).unwrap();
            let base = reservation.base().as_ptr().addr();
            let original = reservation.allocation_base.as_ptr().addr();
            assert_eq!(base % HUGE_PAGE, 0);
            assert_eq!(query(base).allocation_base, original);
            assert_eq!(query(base).state, MEM_RESERVE);
            let check_guard = || {
                let guard = query(base + len);
                assert_eq!(guard.allocation_base, original);
                assert_eq!(guard.base, base + len);
                assert_eq!(guard.region_size, VIRTUAL_PAGE);
                assert_eq!(guard.state, MEM_COMMIT);
                assert_eq!(guard.protect, PAGE_NOACCESS);
            };
            check_guard();
            assert!(reservation.commit(1));
            let prefix = query(base);
            assert_eq!(prefix.state, MEM_COMMIT);
            assert_eq!(prefix.protect, PAGE_READWRITE);
            assert_eq!(prefix.region_size, COMMIT_STEP);
            assert_eq!(query(base + COMMIT_STEP).state, MEM_RESERVE);
            assert!(reservation.commit(len));
            check_guard();
            let end = reservation.base().as_ptr().wrapping_add(len - 1);
            // SAFETY: the last usable byte is committed and exclusively
            // owned. No borrows survive the decommit.
            unsafe {
                end.write_volatile(1);
                reservation.release_tail(VIRTUAL_PAGE);
            }
            assert_eq!(query(base).region_size, VIRTUAL_PAGE);
            assert_eq!(query(base + VIRTUAL_PAGE).state, MEM_RESERVE);
            assert_eq!(query(base + len - 1).state, MEM_RESERVE);
            check_guard();
            assert!(reservation.commit(len));
            // SAFETY: recommit succeeded, so the byte is readable again.
            assert_eq!(unsafe { end.read_volatile() }, 0);
            check_guard();
            drop(reservation);
            // Run this test in its own process in CI so another arena
            // test cannot reuse the address between release and query.
            assert_eq!(query(original).state, MEM_FREE);
            assert_eq!(query(base + len).state, MEM_FREE);
        }
    }
}

#[cfg(not(any(all(unix, not(miri)), all(windows, not(miri)))))]
mod imp {
    use super::super::VIRTUAL_PAGE;
    use super::{HugePageStatus, Reserved, VirtualArenaError, VirtualBackingKind};
    use std::alloc::{self, Layout};
    use std::ptr::NonNull;

    pub fn reserve(
        len: usize,
        huge_hint: bool,
        _guard_page: bool,
    ) -> Result<Reserved, VirtualArenaError> {
        let layout = Layout::from_size_align(len, VIRTUAL_PAGE)
            .map_err(|_| VirtualArenaError::SizeOverflow)?;
        // SAFETY: nonzero size.
        let p = NonNull::new(unsafe { alloc::alloc_zeroed(layout) })
            .ok_or(VirtualArenaError::ReserveFailed)?;
        let huge = if huge_hint {
            HugePageStatus::Unsupported
        } else {
            HugePageStatus::NotRequested
        };
        Ok(Reserved {
            base: p,
            mapping_len: len,
            kind: VirtualBackingKind::GlobalAllocator,
            huge,
            guard_page: false,
        })
    }

    /// # Safety
    /// Never called for the global-allocator kind.
    pub unsafe fn release(_base: NonNull<u8>, _start: usize, _end: usize) {}

    /// # Safety
    /// `base`/`len` are exactly an allocation from `reserve`.
    pub unsafe fn unreserve(base: NonNull<u8>, len: usize, _kind: VirtualBackingKind) {
        // SAFETY: allocated in `reserve` with this layout.
        unsafe {
            alloc::dealloc(
                base.as_ptr(),
                Layout::from_size_align_unchecked(len, VIRTUAL_PAGE),
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HUGE_PAGE, VIRTUAL_PAGE, smaps_anon_huge_from_str, smaps_anon_huge_from_str_reference,
    };

    #[test]
    fn vesper_os_helpers_match_reference() {
        for len in [0u64, VIRTUAL_PAGE as u64, 65536, 128 * 1024] {
            for step in [VIRTUAL_PAGE as u64, 65536] {
                for end in [0u64, 1, 4095, 4096, 65535, 65536, len, u64::MAX] {
                    let expected = end.checked_next_multiple_of(step).map(|n| n.min(len));
                    assert_eq!(
                        crate::port_binding::virtual_commit_target(end, len, step),
                        expected,
                        "end={end} len={len} step={step}"
                    );
                }
            }
            for committed in [0u64, VIRTUAL_PAGE as u64, len] {
                for from in [0u64, 1, 4095, 4096, len, u64::MAX] {
                    let expected = from
                        .checked_next_multiple_of(VIRTUAL_PAGE as u64)
                        .map(|n| n.min(len))
                        .filter(|&start| start < committed);
                    assert_eq!(
                        crate::port_binding::virtual_release_tail_start(from, committed, len),
                        expected,
                        "from={from} committed={committed} len={len}"
                    );
                }
            }
        }

        for len in [
            VIRTUAL_PAGE as u64,
            4097,
            HUGE_PAGE as u64,
            isize::MAX as u64,
        ] {
            for page_size in [VIRTUAL_PAGE as u64, 16384] {
                for huge_hint in [false, true] {
                    for guard_page in [false, true] {
                        let page = page_size.max(VIRTUAL_PAGE as u64);
                        let expected = (|| {
                            let guard_offset = len.checked_next_multiple_of(page)?;
                            let guard_len = if guard_page { page } else { 0 };
                            let mapping_len = guard_offset
                                .checked_add(guard_len)
                                .filter(|&n| n <= isize::MAX as u64)?;
                            let padded_len = if huge_hint {
                                mapping_len.checked_add(HUGE_PAGE as u64)?
                            } else {
                                mapping_len
                            };
                            Some((guard_offset, guard_len, mapping_len, padded_len))
                        })();
                        let got = crate::port_binding::virtual_reserve_layout(
                            len,
                            page_size,
                            huge_hint,
                            guard_page,
                            isize::MAX as u64,
                        );
                        let got_opt = got.ok.then_some((
                            got.guard_offset,
                            got.guard_len,
                            got.mapping_len,
                            got.padded_len,
                        ));
                        assert_eq!(
                            got_opt, expected,
                            "len={len} page={page_size} huge={huge_hint} guard={guard_page}"
                        );
                    }
                }
            }
        }

        for raw in [
            0u64,
            4096,
            HUGE_PAGE as u64,
            HUGE_PAGE as u64 + 4096,
            u64::MAX,
        ] {
            let mapping_len = 8192u64;
            let padded = mapping_len + HUGE_PAGE as u64;
            let got = crate::port_binding::virtual_huge_trim(raw, padded, mapping_len);
            let expected = raw
                .checked_next_multiple_of(HUGE_PAGE as u64)
                .and_then(|aligned| {
                    let head = aligned - raw;
                    let tail = padded.checked_sub(head)?.checked_sub(mapping_len)?;
                    Some((head, tail))
                });
            assert_eq!(
                got.ok.then_some((got.head, got.tail)),
                expected,
                "raw={raw}"
            );
        }

        // smaps range overlap & KB accumulator
        for (lo, hi, addr, len, expect) in [
            (0x1000u64, 0x3000, 0x2000, 0x1000, true),
            (0x1000, 0x2000, 0x2000, 0x1000, false),
            (0x3000, 0x4000, 0x2000, 0x1000, false),
            (0x1000, 0x5000, 0x2000, 0x1000, true),
            (0, 10, u64::MAX, 1, false),
        ] {
            assert_eq!(
                crate::port_binding::smaps_range_overlaps(lo, hi, addr, len),
                expect
            );
        }
        assert_eq!(
            crate::port_binding::smaps_accumulate_kb(1024, 2),
            Some(3072)
        );
        assert_eq!(crate::port_binding::smaps_accumulate_kb(u64::MAX, 1), None);

        let fixture = "\
1000-2000 rw-p 00000000 00:00 0\n\
AnonHugePages:      2048 kB\n\
2000-4000 rw-p 00000000 00:00 0\n\
AnonHugePages:      4096 kB\n\
5000-6000 rw-p 00000000 00:00 0\n\
AnonHugePages:      8192 kB\n";
        assert_eq!(
            smaps_anon_huge_from_str(fixture, 0x1800, 0x1000),
            Some(6144 * 1024)
        );
        assert_eq!(smaps_anon_huge_from_str(fixture, 0x7000, 0x1000), None);
        assert_eq!(
            smaps_anon_huge_from_str(
                "1000-2000 rw-p 00000000 00:00 0\nAnonHugePages: 18446744073709551615 kB\n",
                0x1000,
                0x1000
            ),
            None
        );

        let diff_cases = [
            ("", 0x1000usize, 0x1000usize),
            (fixture, 0x1800, 0x1000),
            (fixture, 0x2000, 0x1000),
            (fixture, 0x7000, 0x1000),
            (fixture, usize::MAX, 1),
            (
                "1000-2000 rw-p 0 0 0\r\nAnonHugePages:\t 512 kB\r\n",
                0x1000,
                0x1000,
            ),
            (
                "1000-2000 rw-p 0 0 0\nAnonHugePages: not-a-number kB\n",
                0x1000,
                0x1000,
            ),
            (
                "bad-range rw-p 0 0 0\n1000-2000 rw-p 0 0 0\nAnonHugePages: 4 kB\n",
                0x1000,
                0x100,
            ),
            ("A000-B000 rw-p 0 0 0\nAnonHugePages: 8kB\n", 0xa000, 0x100),
            (
                "1000-2000 rw-p 0 0 0\nAnonHugePages: 18446744073709551615 kB\n",
                0x1000,
                0x1000,
            ),
        ];
        for (text, addr, len) in diff_cases {
            assert_eq!(
                smaps_anon_huge_from_str(text, addr, len),
                smaps_anon_huge_from_str_reference(text, addr, len),
                "smaps diff addr={addr:#x} len={len:#x} text={text:?}"
            );
        }
    }
}

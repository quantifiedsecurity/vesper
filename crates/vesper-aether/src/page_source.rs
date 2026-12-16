//! Page sources a lazy-restore server fills missing pages from.
#![forbid(unsafe_code)]

#[cfg(not(feature = "vesper-port"))]
use crate::UffdPageAction;
use crate::{Error, PAGE_BYTES, SnapshotMap};
use vesper_loom_cas::Store;

/// How one missing 4 KiB page is filled: `UFFDIO_ZEROPAGE` or `UFFDIO_COPY`.
#[derive(Debug)]
pub enum PageFill<'a> {
    Zero,
    Borrowed(&'a [u8; PAGE_BYTES]),
    Owned(Box<[u8; PAGE_BYTES]>),
}
impl PageFill<'_> {
    /// `None` for a zero page.
    pub fn bytes(&self) -> Option<&[u8; PAGE_BYTES]> {
        match self {
            Self::Zero => None,
            Self::Borrowed(b) => Some(b),
            Self::Owned(b) => Some(b),
        }
    }
}

/// A region of `page_count()` pages, indexed from zero.
pub trait PageSource {
    fn page_count(&self) -> usize;
    /// Out-of-range indices and unreadable pages are errors, never zero fills.
    fn fill(&self, index: usize) -> Result<PageFill<'_>, Error>;

    /// An optional immutable, already resident view in page index order.
    /// Each entry must agree with `fill`. A missing entry denotes a zero
    /// page. Return `None` for the entire view if a read could fail or needs
    /// a callback, for example to verify a CAS blob on demand.
    #[cfg(all(
        feature = "vesper-port",
        feature = "uffd",
        target_os = "linux",
        target_arch = "x86_64"
    ))]
    fn resident_pages(&self) -> Option<Vec<Option<&[u8; PAGE_BYTES]>>> {
        None
    }
}

/// One VM slot of a validated [`SnapshotMap`], read from the CAS store. Every
/// page read re-verifies its blob's BLAKE3 identity (see [`SnapshotMap::resolve`]).
/// Shared read-only CAS pages are also copied: zero-copy `UFFDIO_CONTINUE`
/// over a shared memfd is not implemented.
#[derive(Debug)]
pub struct CasSlotSource<'a> {
    map: &'a SnapshotMap,
    store: &'a Store,
    #[cfg(feature = "vesper-port")]
    slot: &'a crate::ValidatedSlot,
    #[cfg(not(feature = "vesper-port"))]
    vm_id: u64,
    #[cfg(not(feature = "vesper-port"))]
    guest_start: u64,
    pages: usize,
}
impl SnapshotMap {
    pub fn slot_source<'a>(
        &'a self,
        store: &'a Store,
        vm_id: u64,
        slot_id: u32,
    ) -> Result<CasSlotSource<'a>, Error> {
        #[cfg(feature = "vesper-port")]
        let (slot, _, _) = self.locate(vm_id, crate::port_types::SnapshotQuery::SlotId(slot_id))?;
        #[cfg(not(feature = "vesper-port"))]
        let slot = self
            .slots
            .iter()
            .find(|s| s.slot.vm_id == vm_id && s.slot.slot_id == slot_id)
            .ok_or(Error::UnknownFault)?;
        Ok(CasSlotSource {
            map: self,
            store,
            #[cfg(feature = "vesper-port")]
            slot,
            #[cfg(feature = "vesper-port")]
            pages: usize::try_from(slot.pages.as_ref().received()).map_err(|_| Error::Overflow)?,
            #[cfg(not(feature = "vesper-port"))]
            vm_id,
            #[cfg(not(feature = "vesper-port"))]
            guest_start: slot.guest.start(),
            #[cfg(not(feature = "vesper-port"))]
            pages: slot.pages.len(),
        })
    }
}
impl PageSource for CasSlotSource<'_> {
    fn page_count(&self) -> usize {
        self.pages
    }
    fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
        #[cfg(feature = "vesper-port")]
        {
            match self.slot.mapping(index)? {
                crate::PageMapping::Zero => Ok(PageFill::Zero),
                crate::PageMapping::ReadOnlyCas(page) | crate::PageMapping::PrivateCow(page) => {
                    crate::read_page(self.store, page, self.map.limits.blob_bytes)
                        .map(PageFill::Owned)
                }
            }
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            if index >= self.pages {
                return Err(Error::UnknownFault);
            }
            let delta = u64::try_from(index)
                .map_err(|_| Error::Overflow)?
                .checked_mul(crate::PAGE_SIZE_4K)
                .ok_or(Error::Overflow)?;
            let gpa = self.guest_start.checked_add(delta).ok_or(Error::Overflow)?;
            let page = self.map.resolve(self.store, self.vm_id, gpa)?;
            Ok(match page.action() {
                UffdPageAction::ZeroPage4K => PageFill::Zero,
                _ => PageFill::Owned(page.into_bytes()),
            })
        }
    }
}

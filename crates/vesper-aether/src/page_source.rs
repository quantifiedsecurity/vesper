//! Page sources a lazy-restore server fills missing pages from.
#![forbid(unsafe_code)]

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
    slot: &'a crate::ValidatedSlot,
    pages: usize,
}
impl SnapshotMap {
    pub fn slot_source<'a>(
        &'a self,
        store: &'a Store,
        vm_id: u64,
        slot_id: u32,
    ) -> Result<CasSlotSource<'a>, Error> {
        let (slot, _, _) = self.locate(vm_id, crate::port_types::SnapshotQuery::SlotId(slot_id))?;
        Ok(CasSlotSource {
            map: self,
            store,
            slot,
            pages: usize::try_from(slot.pages.as_ref().received()).map_err(|_| Error::Overflow)?,
        })
    }
}
impl PageSource for CasSlotSource<'_> {
    fn page_count(&self) -> usize {
        self.pages
    }
    fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
        match self.slot.mapping(index)? {
            crate::PageMapping::Zero => Ok(PageFill::Zero),
            crate::PageMapping::ReadOnlyCas(page) | crate::PageMapping::PrivateCow(page) => {
                crate::read_page(self.store, page, self.map.limits.blob_bytes).map(PageFill::Owned)
            }
        }
    }
}

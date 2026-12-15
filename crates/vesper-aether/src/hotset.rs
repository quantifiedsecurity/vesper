//! Hot-set prefetch plans (§37.1.3).
//!
//! A [`HotSet`] is the set of snapshot pages a restored guest touched first,
//! recorded from one lazy-restore session's fault order. Before the next
//! clone's vCPUs run, the host resolves those pages proactively in batches of
//! at most [`PREFETCH_BATCH_PAGES`] contiguous pages (2 MiB), so the guest does
//! not stall on its cold working set. [`HotSet::runs`] coalesces the set into
//! those batches; the Linux backend issues one `UFFDIO_CONTINUE` (shared memfd)
//! or `UFFDIO_COPY` (private copy) per batch.
//!
//! The design streams batches with io_uring; this host refuses
//! `io_uring_setup` (`EPERM`), so batches are plain ioctls on the server
//! thread. The on-disk form ([`HotSet::encode`]) is untrusted input when read
//! back and is fully validated by [`HotSet::decode`].
#![forbid(unsafe_code)]

/// 2 MiB of 4 KiB pages.
pub const PREFETCH_BATCH_PAGES: usize = 512;
/// Ceiling on recorded hot pages (4 GiB of 4 KiB pages).
pub const MAX_HOT_PAGES: usize = 1 << 20;
const MAGIC: [u8; 4] = *b"AHS1";
/// The encoded form: the magic, `page_count` (LE u64) and `count` (LE u32),
/// then `count` indices (LE u32).
pub(crate) const HEADER_BYTES: usize = 16;
const PAGE_COUNT_OFFSET: usize = MAGIC.len();
const COUNT_OFFSET: usize = PAGE_COUNT_OFFSET + size_of::<u64>();
pub(crate) const INDEX_BYTES: usize = size_of::<u32>();
/// `hotset_runs` writes `(start, pages)` words per run.
const RUN_WORDS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotSetError {
    OutOfRange {
        index: usize,
    },
    TooMany,
    BadBatch,
    Truncated,
    BadMagic,
    TrailingBytes,
    /// Encoded indices must be strictly increasing.
    NotCanonical,
}

/// `pages` contiguous pages starting at `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRun {
    pub start: usize,
    pub pages: usize,
}

/// A sorted, duplicate-free set of page indices below `page_count`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotSet {
    page_count: usize,
    pages: Vec<usize>,
}

impl HotSet {
    pub fn new(page_count: usize, indices: &[usize]) -> Result<Self, HotSetError> {
        #[cfg(feature = "vesper-port")]
        {
            if indices.len() > MAX_HOT_PAGES || page_count > u32::MAX as usize {
                return Err(HotSetError::TooMany);
            }
            Self::from_fault_order(page_count, indices, indices.len())
        }
        #[cfg(not(feature = "vesper-port"))]
        Self::new_reference(page_count, indices)
    }

    #[cfg(any(test, not(feature = "vesper-port")))]
    pub(crate) fn new_reference(page_count: usize, indices: &[usize]) -> Result<Self, HotSetError> {
        if indices.len() > MAX_HOT_PAGES || page_count > u32::MAX as usize {
            return Err(HotSetError::TooMany);
        }
        if let Some(&index) = indices.iter().find(|&&i| i >= page_count) {
            return Err(HotSetError::OutOfRange { index });
        }
        let mut pages = indices.to_vec();
        pages.sort_unstable();
        pages.dedup();
        Ok(Self { page_count, pages })
    }
    /// The first `limit` distinct pages in fault order.
    pub fn from_fault_order(
        page_count: usize,
        order: &[usize],
        limit: usize,
    ) -> Result<Self, HotSetError> {
        #[cfg(feature = "vesper-port")]
        {
            // A recording can be arbitrarily long. Seed each bounded batch
            // with earlier distinct pages, which already won their places.
            let limit = limit.min(MAX_HOT_PAGES);
            let mut pages = vec![0u64; limit.min(order.len())];
            let mut used = 0;
            let mut words = Vec::new();
            // Keep a short prefix cheap when the caller needs only a few
            // pages. Grow the input window when faults keep repeating.
            const WINDOW_GROWTH: usize = 2;
            let mut window = (limit * WINDOW_GROWTH).clamp(1, MAX_HOT_PAGES);
            let mut rest = order;
            while !rest.is_empty() {
                let (batch, tail) = rest.split_at(window.min(rest.len()));
                rest = tail;
                window = (window * WINDOW_GROWTH).min(MAX_HOT_PAGES);
                words.clear();
                words.extend_from_slice(&pages[..used]);
                words.extend(batch.iter().map(|&index| index as u64));
                let (count, done) = crate::binding::hotset_record(
                    page_count as u64,
                    limit as u64,
                    &words,
                    &mut pages,
                )?;
                used = count as usize;
                if done {
                    break;
                }
            }
            // The reference validates the visited faults before checking
            // that the page count fits the constructor's platform limit.
            if page_count > u32::MAX as usize {
                return Err(HotSetError::TooMany);
            }
            Ok(Self {
                page_count,
                pages: pages[..used].iter().map(|&p| p as usize).collect(),
            })
        }
        #[cfg(not(feature = "vesper-port"))]
        Self::from_fault_order_reference(page_count, order, limit)
    }

    #[cfg(any(test, not(feature = "vesper-port")))]
    pub(crate) fn from_fault_order_reference(
        page_count: usize,
        order: &[usize],
        limit: usize,
    ) -> Result<Self, HotSetError> {
        let mut seen = std::collections::BTreeSet::new();
        let mut first = Vec::new();
        for &i in order {
            if i >= page_count {
                return Err(HotSetError::OutOfRange { index: i });
            }
            if first.len() >= limit.min(MAX_HOT_PAGES) {
                break;
            }
            if seen.insert(i) {
                first.push(i);
            }
        }
        Self::new_reference(page_count, &first)
    }
    pub fn page_count(&self) -> usize {
        self.page_count
    }
    pub fn pages(&self) -> &[usize] {
        &self.pages
    }
    pub fn len(&self) -> usize {
        self.pages.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }
    pub fn contains(&self, index: usize) -> bool {
        self.pages.binary_search(&index).is_ok()
    }
    /// Maximal contiguous runs, each split to at most `batch` pages.
    pub fn runs(&self, batch: usize) -> Result<Vec<PageRun>, HotSetError> {
        {
            let pages: Vec<u64> = self.pages.iter().map(|&p| p as u64).collect();
            let mut out = vec![0u64; RUN_WORDS * pages.len()];
            let n = crate::binding::hotset_runs(&pages, batch as u64, &mut out)
                .map_err(HotSetError::from)?;
            Ok(out
                .as_chunks::<RUN_WORDS>()
                .0
                .iter()
                .take(n as usize)
                .map(|w| PageRun {
                    start: w[0] as usize,
                    pages: w[1] as usize,
                })
                .collect())
        }
    }
    /// The Rust implementation of [`Self::runs`], kept only for the
    /// differential and ABBA tests (the Vesper port is the implementation).
    #[cfg(test)]
    pub(crate) fn runs_reference(&self, batch: usize) -> Result<Vec<PageRun>, HotSetError> {
        if batch == 0 {
            return Err(HotSetError::BadBatch);
        }
        let mut out: Vec<PageRun> = Vec::new();
        for &p in &self.pages {
            match out.last_mut() {
                Some(r) if r.start + r.pages == p && r.pages < batch => r.pages += 1,
                _ => out.push(PageRun { start: p, pages: 1 }),
            }
        }
        Ok(out)
    }
    /// `"AHS1" || page_count (LE u64) || count (LE u32) || count × index
    /// (LE u32)`, indices strictly increasing.
    pub fn encode(&self) -> Vec<u8> {
        #[cfg(feature = "vesper-port")]
        {
            let pages: Vec<_> = self.pages.iter().map(|&index| index as u64).collect();
            let mut out = vec![0u8; HEADER_BYTES + INDEX_BYTES * pages.len()];
            let written = crate::binding::hotset_encode(self.page_count as u64, &pages, &mut out)
                .expect("a constructed hot set is canonical");
            assert_eq!(written as usize, out.len());
            out
        }
        #[cfg(not(feature = "vesper-port"))]
        self.encode_reference()
    }

    #[cfg(any(test, not(feature = "vesper-port")))]
    pub(crate) fn encode_reference(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES + INDEX_BYTES * self.pages.len());
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&(self.page_count as u64).to_le_bytes());
        out.extend_from_slice(&(self.pages.len() as u32).to_le_bytes());
        for &p in &self.pages {
            out.extend_from_slice(&(p as u32).to_le_bytes());
        }
        out
    }
    pub fn decode(bytes: &[u8], expected_page_count: usize) -> Result<Self, HotSetError> {
        {
            // Room for the header's count, bounded by what the body can hold
            // and by MAX_HOT_PAGES. This only sizes the buffer: the port
            // rejects a bad header, a count above MAX_HOT_PAGES and a body
            // that is not exactly the count's size before writing.
            let declared = bytes
                .get(COUNT_OFFSET..HEADER_BYTES)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
            let room = (bytes.len().saturating_sub(HEADER_BYTES) / INDEX_BYTES)
                .min(MAX_HOT_PAGES)
                .min(declared);
            let mut out = vec![0u64; room];
            let n = crate::binding::hotset_decode(bytes, expected_page_count as u64, &mut out)
                .map_err(HotSetError::from)?;
            Ok(Self {
                page_count: expected_page_count,
                pages: out[..n as usize].iter().map(|&p| p as usize).collect(),
            })
        }
    }
    /// The Rust implementation of [`Self::decode`], kept only for the
    /// differential and ABBA tests (the Vesper port is the implementation).
    #[cfg(test)]
    pub(crate) fn decode_reference(
        bytes: &[u8],
        expected_page_count: usize,
    ) -> Result<Self, HotSetError> {
        if bytes.len() < HEADER_BYTES {
            return Err(HotSetError::Truncated);
        }
        if bytes[..PAGE_COUNT_OFFSET] != MAGIC {
            return Err(HotSetError::BadMagic);
        }
        let page_count = u64::from_le_bytes(
            bytes[PAGE_COUNT_OFFSET..COUNT_OFFSET]
                .try_into()
                .expect("8"),
        );
        if page_count != expected_page_count as u64 {
            return Err(HotSetError::OutOfRange {
                index: expected_page_count,
            });
        }
        let count =
            u32::from_le_bytes(bytes[COUNT_OFFSET..HEADER_BYTES].try_into().expect("4")) as usize;
        if count > MAX_HOT_PAGES {
            return Err(HotSetError::TooMany);
        }
        let body = &bytes[HEADER_BYTES..];
        let need = count.checked_mul(INDEX_BYTES).ok_or(HotSetError::TooMany)?;
        if body.len() < need {
            return Err(HotSetError::Truncated);
        }
        if body.len() > need {
            return Err(HotSetError::TrailingBytes);
        }
        let mut pages = Vec::with_capacity(count);
        for c in body.as_chunks::<INDEX_BYTES>().0 {
            let i = u32::from_le_bytes(*c) as usize;
            if i >= expected_page_count {
                return Err(HotSetError::OutOfRange { index: i });
            }
            if pages.last().is_some_and(|&l| l >= i) {
                return Err(HotSetError::NotCanonical);
            }
            pages.push(i);
        }
        Ok(Self {
            page_count: expected_page_count,
            pages,
        })
    }
}

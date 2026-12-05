//! Single-owner bounded host buffer pool. Handles are nonclone and explicit;
//! Rust can still drop/forget a pin, leaving a frame pinned until pool teardown.
//! This is not source-language linear exhaustion or a durable WAL protocol.
use crate::page::{PageError, SlottedPage};
use std::{
    collections::BTreeSet,
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolError {
    Limit,
    Full,
    DuplicatePage,
    UnknownPage,
    Pinned,
    Conflict,
    WrongPool,
    StalePin,
    InvalidLsn,
    Unmodified,
    Overflow,
    Page(PageError),
}
impl From<PageError> for PoolError {
    fn from(error: PageError) -> Self {
        Self::Page(error)
    }
}
impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pool {self:?}")
    }
}
impl std::error::Error for PoolError {}

/// Release failures return the exact supplied owner, including staged exclusive bytes.
#[derive(Debug)]
pub struct ReleaseError<P> {
    pub error: PoolError,
    pub pin: P,
}
impl<P: fmt::Debug> fmt::Display for ReleaseError<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}
impl<P: fmt::Debug> std::error::Error for ReleaseError<P> {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolLimits {
    pub frames: usize,
    pub pins: usize,
}
impl Default for PoolLimits {
    fn default() -> Self {
        Self {
            frames: 16,
            pins: 256,
        }
    }
}
/// Hard ceilings of [`PoolLimits`] (mirrored in `vesper/src/limits.ves`).
#[cfg(test)]
pub(crate) const MAX_POOL_FRAMES: usize = 256;
#[cfg(test)]
const MAX_POOL_PINS: usize = 4096;

impl PoolLimits {
    fn validate(self) -> Result<(), PoolError> {
        if crate::port::binding::pool_limits_validate(self.frames as u64, self.pins as u64) {
            Ok(())
        } else {
            Err(PoolError::Limit)
        }
    }
}

/// An owned page plus the earliest unacknowledged dirty LSN. Eviction returns
/// this complete image; reinstalling it preserves dirty tracking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageImage {
    page: SlottedPage,
    dirty_lsn: Option<u64>,
}
impl PageImage {
    pub fn clean(page: SlottedPage) -> Self {
        Self {
            page,
            dirty_lsn: None,
        }
    }
    pub fn page(&self) -> &SlottedPage {
        &self.page
    }
    pub fn dirty_lsn(&self) -> Option<u64> {
        self.dirty_lsn
    }
}

#[derive(Clone, Copy, Debug)]
struct PinKey {
    pool: u64,
    slot: usize,
    generation: u64,
    serial: u64,
    page_id: u64,
}

/// Nonclone shared owner. Release explicitly with `BufferPool::unpin_clean`.
/// ```compile_fail
/// use vesper_quarry::pool::SharedPin;
/// fn duplicate(pin: SharedPin) { let _copy = pin.clone(); }
/// ```
#[must_use = "release the shared pin explicitly"]
#[derive(Debug)]
pub struct SharedPin {
    key: PinKey,
}
impl SharedPin {
    pub fn page_id(&self) -> u64 {
        self.key.page_id
    }
}

/// Nonclone exclusive owner; mutations live in private staged page bytes until
/// successful dirty release. An abort discards them without changing the frame.
/// ```compile_fail
/// use vesper_quarry::pool::ExclusivePin;
/// fn duplicate(pin: ExclusivePin) { let _copy = pin.clone(); }
/// ```
#[must_use = "commit or abort the exclusive pin explicitly"]
#[derive(Debug)]
pub struct ExclusivePin {
    key: PinKey,
    staged: SlottedPage,
}
impl ExclusivePin {
    pub fn page_id(&self) -> u64 {
        self.key.page_id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub page_id: u64,
    pub generation: u64,
    pub shared_pins: usize,
    pub exclusive: bool,
    pub page_lsn: u64,
    pub dirty_lsn: Option<u64>,
}
#[derive(Debug)]
struct Frame {
    image: PageImage,
    shared: BTreeSet<u64>,
    exclusive: Option<u64>,
}
#[derive(Debug)]
struct Slot {
    generation: u64,
    frame: Option<Frame>,
}
#[derive(Debug)]
pub struct BufferPool {
    owner: u64,
    slots: Vec<Slot>,
    limits: PoolLimits,
    pins: usize,
    next_serial: u64,
}
impl BufferPool {
    pub fn new(limits: PoolLimits) -> Result<Self, PoolError> {
        limits.validate()?;
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut owner = NEXT.load(Ordering::Relaxed);
        loop {
            let next = owner.checked_add(1).ok_or(PoolError::Overflow)?;
            match NEXT.compare_exchange_weak(owner, next, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(observed) => owner = observed,
            }
        }
        Ok(Self {
            owner,
            slots: (0..limits.frames)
                .map(|_| Slot {
                    generation: 0,
                    frame: None,
                })
                .collect(),
            limits,
            pins: 0,
            next_serial: 0,
        })
    }
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }
    pub fn resident_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.frame.is_some())
            .count()
    }
    pub fn pin_count(&self) -> usize {
        self.pins
    }
    /// Borrowed image survives all failures. There is no automatic eviction.
    pub fn install(&mut self, image: &PageImage) -> Result<(), PoolError> {
        let id = image.page.header().page_id;
        let duplicate = self.find(id).is_ok();
        let free_slot = self.slots.iter().position(|slot| slot.frame.is_none());
        let (slot_idx, generation) = self.install_prepare(duplicate, free_slot)?;
        let slot = &mut self.slots[slot_idx];
        slot.frame = Some(Frame {
            image: image.clone(),
            shared: BTreeSet::new(),
            exclusive: None,
        });
        slot.generation = generation;
        Ok(())
    }
    fn install_prepare(
        &self,
        duplicate: bool,
        free_slot: Option<usize>,
    ) -> Result<(usize, u64), PoolError> {
        const POOL_INSTALL_OK: u64 = 0;
        const POOL_INSTALL_DUPLICATE: u64 = 1;
        const POOL_INSTALL_FULL: u64 = 2;
        const GEN_WORDS: usize = 1;
        let slot_idx = free_slot.unwrap_or(0);
        let slot_gen = free_slot.map_or(0, |idx| self.slots[idx].generation);
        let mut new_gen = [0u64; GEN_WORDS];
        match crate::port::binding::pool_install_check(
            duplicate,
            free_slot.is_some(),
            slot_gen,
            &mut new_gen,
        ) {
            POOL_INSTALL_OK => Ok((slot_idx, new_gen[0])),
            POOL_INSTALL_DUPLICATE => Err(PoolError::DuplicatePage),
            POOL_INSTALL_FULL => Err(PoolError::Full),
            _ => Err(PoolError::Overflow),
        }
    }
    #[cfg(test)]
    fn install_prepare_reference(
        &self,
        duplicate: bool,
        free_slot: Option<usize>,
    ) -> Result<(usize, u64), PoolError> {
        if duplicate {
            return Err(PoolError::DuplicatePage);
        }
        let slot_idx = free_slot.ok_or(PoolError::Full)?;
        let generation = self.slots[slot_idx]
            .generation
            .checked_add(1)
            .ok_or(PoolError::Overflow)?;
        Ok((slot_idx, generation))
    }
    /// Returns dirty metadata with the actual owned page; pinned frames cannot
    /// be evicted. This operation neither writes nor acknowledges persistence.
    pub fn evict(&mut self, page_id: u64) -> Result<PageImage, PoolError> {
        let i = self.find(page_id)?;
        let frame = self.slots[i].frame.as_ref().ok_or(PoolError::UnknownPage)?;
        if !crate::port::binding::pool_can_evict(
            frame.shared.len() as u64,
            frame.exclusive.is_some(),
        ) {
            return Err(PoolError::Pinned);
        }
        Ok(self.slots[i]
            .frame
            .take()
            .ok_or(PoolError::UnknownPage)?
            .image)
    }
    pub fn info(&self, page_id: u64) -> Result<FrameInfo, PoolError> {
        let i = self.find(page_id)?;
        let frame = self.slots[i].frame.as_ref().ok_or(PoolError::UnknownPage)?;
        Ok(FrameInfo {
            page_id,
            generation: self.slots[i].generation,
            shared_pins: frame.shared.len(),
            exclusive: frame.exclusive.is_some(),
            page_lsn: frame.image.page.header().page_lsn,
            dirty_lsn: frame.image.dirty_lsn,
        })
    }
    pub fn fix_shared(&mut self, page_id: u64) -> Result<SharedPin, PoolError> {
        let i = self.find(page_id)?;
        let frame = self.slots[i].frame.as_ref().ok_or(PoolError::UnknownPage)?;
        let (key, pins) = self.fix_prepare(i, page_id, false, frame)?;
        self.slots[i]
            .frame
            .as_mut()
            .ok_or(PoolError::UnknownPage)?
            .shared
            .insert(key.serial);
        self.next_serial = key.serial;
        self.pins = pins;
        Ok(SharedPin { key })
    }
    pub fn fix_exclusive(&mut self, page_id: u64) -> Result<ExclusivePin, PoolError> {
        let i = self.find(page_id)?;
        let frame = self.slots[i].frame.as_ref().ok_or(PoolError::UnknownPage)?;
        let (key, pins) = self.fix_prepare(i, page_id, true, frame)?;
        let staged = frame.image.page.clone();
        self.slots[i]
            .frame
            .as_mut()
            .ok_or(PoolError::UnknownPage)?
            .exclusive = Some(key.serial);
        self.next_serial = key.serial;
        self.pins = pins;
        Ok(ExclusivePin { key, staged })
    }
    fn fix_prepare(
        &self,
        i: usize,
        page_id: u64,
        is_exclusive: bool,
        frame: &Frame,
    ) -> Result<(PinKey, usize), PoolError> {
        const POOL_FIX_OK: u64 = 0;
        const POOL_FIX_CONFLICT: u64 = 1;
        const POOL_FIX_LIMIT: u64 = 2;
        const NEXT_OUT_WORDS: usize = 2;
        let mut next_out = [0u64; NEXT_OUT_WORDS];
        match crate::port::binding::pool_fix_check(
            is_exclusive,
            frame.shared.len() as u64,
            frame.exclusive.is_some(),
            self.pins as u64,
            self.limits.pins as u64,
            self.next_serial,
            &mut next_out,
        ) {
            POOL_FIX_OK => Ok((
                PinKey {
                    pool: self.owner,
                    slot: i,
                    generation: self.slots[i].generation,
                    serial: next_out[0],
                    page_id,
                },
                next_out[1] as usize,
            )),
            POOL_FIX_CONFLICT => Err(PoolError::Conflict),
            POOL_FIX_LIMIT => Err(PoolError::Limit),
            _ => Err(PoolError::Overflow),
        }
    }
    #[cfg(test)]
    fn fix_prepare_reference(
        &self,
        i: usize,
        page_id: u64,
        is_exclusive: bool,
        frame: &Frame,
    ) -> Result<(PinKey, usize), PoolError> {
        let conflict = if is_exclusive {
            !frame.shared.is_empty() || frame.exclusive.is_some()
        } else {
            frame.exclusive.is_some()
        };
        if conflict {
            return Err(PoolError::Conflict);
        }
        let key = self.next_key(i, page_id)?;
        let pins = self.pins.checked_add(1).ok_or(PoolError::Overflow)?;
        Ok((key, pins))
    }
    pub fn view_shared(&self, pin: &SharedPin) -> Result<&SlottedPage, PoolError> {
        Ok(&self.shared_frame(pin)?.image.page)
    }
    pub fn view_exclusive<'a>(&self, pin: &'a ExclusivePin) -> Result<&'a SlottedPage, PoolError> {
        self.exclusive_frame(pin)?;
        Ok(&pin.staged)
    }
    pub fn insert(&self, pin: &mut ExclusivePin, record: &[u8]) -> Result<u16, PoolError> {
        self.exclusive_frame(pin)?;
        Ok(pin.staged.insert(record)?)
    }
    pub fn update(
        &self,
        pin: &mut ExclusivePin,
        slot: u16,
        record: &[u8],
    ) -> Result<(), PoolError> {
        self.exclusive_frame(pin)?;
        Ok(pin.staged.update(slot, record)?)
    }
    pub fn unpin_clean(&mut self, pin: SharedPin) -> Result<(), ReleaseError<SharedPin>> {
        let remaining = match self.release_prepare(pin.key, false) {
            Ok(n) => n,
            Err(error) => return Err(ReleaseError { error, pin }),
        };
        self.slots[pin.key.slot]
            .frame
            .as_mut()
            .expect("validated frame")
            .shared
            .remove(&pin.key.serial);
        self.pins = remaining;
        Ok(())
    }
    /// Requires actual changed bytes and a nonzero LSN strictly newer than the
    /// committed page LSN. `dirty_lsn` retains the first outstanding change.
    /// This checks sequencing only; no WAL record/durability receipt is verified.
    pub fn unpin_dirty(
        &mut self,
        mut pin: ExclusivePin,
        wal_lsn: u64,
    ) -> Result<(), ReleaseError<ExclusivePin>> {
        let preflight = self.unpin_dirty_preflight(&pin, wal_lsn);
        let (remaining, first_lsn) = match preflight {
            Ok(x) => x,
            Err(error) => return Err(ReleaseError { error, pin }),
        };
        pin.staged.set_lsn(wal_lsn);
        let frame = self.slots[pin.key.slot]
            .frame
            .as_mut()
            .expect("validated frame");
        frame.image = PageImage {
            page: pin.staged,
            dirty_lsn: Some(first_lsn),
        };
        frame.exclusive = None;
        self.pins = remaining;
        Ok(())
    }

    fn unpin_dirty_preflight(
        &self,
        pin: &ExclusivePin,
        wal_lsn: u64,
    ) -> Result<(usize, u64), PoolError> {
        const POOL_UNPIN_OK: u64 = 0;
        const POOL_UNPIN_INVALID_LSN: u64 = 1;
        const POOL_UNPIN_UNMODIFIED: u64 = 2;
        const FIRST_LSN_WORDS: usize = 1;
        let frame = self.exclusive_frame(pin)?;
        let mut first_lsn = [0u64; FIRST_LSN_WORDS];
        let rc = crate::port::binding::pool_unpin_dirty_check(
            wal_lsn,
            frame.image.page.header().page_lsn,
            pin.staged != frame.image.page,
            self.pins as u64,
            frame.image.dirty_lsn.is_some(),
            frame.image.dirty_lsn.unwrap_or(0),
            &mut first_lsn,
        );
        match rc {
            POOL_UNPIN_OK => Ok((self.pins - 1, first_lsn[0])),
            POOL_UNPIN_INVALID_LSN => Err(PoolError::InvalidLsn),
            POOL_UNPIN_UNMODIFIED => Err(PoolError::Unmodified),
            _ => Err(PoolError::Overflow),
        }
    }

    #[cfg(test)]
    fn unpin_dirty_preflight_reference(
        &self,
        pin: &ExclusivePin,
        wal_lsn: u64,
    ) -> Result<(usize, u64), PoolError> {
        let frame = self.exclusive_frame(pin)?;
        if wal_lsn == 0 || wal_lsn <= frame.image.page.header().page_lsn {
            return Err(PoolError::InvalidLsn);
        }
        if pin.staged == frame.image.page {
            return Err(PoolError::Unmodified);
        }
        let remaining = self.pins.checked_sub(1).ok_or(PoolError::Overflow)?;
        Ok((remaining, frame.image.dirty_lsn.unwrap_or(wal_lsn)))
    }
    pub fn unpin_aborted(&mut self, pin: ExclusivePin) -> Result<(), ReleaseError<ExclusivePin>> {
        let remaining = match self.release_prepare(pin.key, true) {
            Ok(n) => n,
            Err(error) => return Err(ReleaseError { error, pin }),
        };
        self.slots[pin.key.slot]
            .frame
            .as_mut()
            .expect("validated frame")
            .exclusive = None;
        self.pins = remaining;
        Ok(())
    }
    fn release_prepare(&self, key: PinKey, is_exclusive: bool) -> Result<usize, PoolError> {
        const POOL_RELEASE_OK: u64 = 0;
        const POOL_RELEASE_STALE: u64 = 1;
        const REM_WORDS: usize = 1;
        let frame = self.frame(key)?;
        let has_pin = if is_exclusive {
            frame.exclusive == Some(key.serial)
        } else {
            frame.shared.contains(&key.serial)
        };
        let mut remaining = [0u64; REM_WORDS];
        match crate::port::binding::pool_release_check(has_pin, self.pins as u64, &mut remaining) {
            POOL_RELEASE_OK => Ok(remaining[0] as usize),
            POOL_RELEASE_STALE => Err(PoolError::StalePin),
            _ => Err(PoolError::Overflow),
        }
    }
    #[cfg(test)]
    fn release_prepare_reference(
        &self,
        key: PinKey,
        is_exclusive: bool,
    ) -> Result<usize, PoolError> {
        let frame = self.frame(key)?;
        let has_pin = if is_exclusive {
            frame.exclusive == Some(key.serial)
        } else {
            frame.shared.contains(&key.serial)
        };
        if !has_pin {
            return Err(PoolError::StalePin);
        }
        self.pins.checked_sub(1).ok_or(PoolError::Overflow)
    }
    fn find(&self, page_id: u64) -> Result<usize, PoolError> {
        self.slots
            .iter()
            .position(|slot| {
                slot.frame
                    .as_ref()
                    .is_some_and(|frame| frame.image.page.header().page_id == page_id)
            })
            .ok_or(PoolError::UnknownPage)
    }
    #[cfg(test)]
    fn next_key(&self, i: usize, page_id: u64) -> Result<PinKey, PoolError> {
        if self.pins >= self.limits.pins {
            return Err(PoolError::Limit);
        }
        let serial = self.next_serial.checked_add(1).ok_or(PoolError::Overflow)?;
        Ok(PinKey {
            pool: self.owner,
            slot: i,
            generation: self.slots[i].generation,
            serial,
            page_id,
        })
    }
    fn frame(&self, key: PinKey) -> Result<&Frame, PoolError> {
        const POOL_KEY_OK: u64 = 0;
        const POOL_KEY_WRONG_POOL: u64 = 1;
        let slot = self.slots.get(key.slot);
        let slot_gen = slot.map_or(0, |s| s.generation);
        let frame = slot.and_then(|s| s.frame.as_ref());
        let frame_page_id = frame.map_or(0, |f| f.image.page.header().page_id);
        match crate::port::binding::pool_validate_pin_key(
            key.pool,
            self.owner,
            key.slot as u64,
            self.slots.len() as u64,
            key.generation,
            slot_gen,
            frame.is_some(),
            key.page_id,
            frame_page_id,
        ) {
            POOL_KEY_OK => Ok(frame.expect("validated frame")),
            POOL_KEY_WRONG_POOL => Err(PoolError::WrongPool),
            _ => Err(PoolError::StalePin),
        }
    }

    #[cfg(test)]
    fn frame_reference(&self, key: PinKey) -> Result<&Frame, PoolError> {
        if key.pool != self.owner {
            return Err(PoolError::WrongPool);
        }
        let slot = self.slots.get(key.slot).ok_or(PoolError::StalePin)?;
        if slot.generation != key.generation {
            return Err(PoolError::StalePin);
        }
        let frame = slot.frame.as_ref().ok_or(PoolError::StalePin)?;
        if frame.image.page.header().page_id != key.page_id {
            return Err(PoolError::StalePin);
        }
        Ok(frame)
    }
    fn shared_frame(&self, pin: &SharedPin) -> Result<&Frame, PoolError> {
        let frame = self.frame(pin.key)?;
        if !frame.shared.contains(&pin.key.serial) {
            return Err(PoolError::StalePin);
        }
        Ok(frame)
    }
    fn exclusive_frame(&self, pin: &ExclusivePin) -> Result<&Frame, PoolError> {
        let frame = self.frame(pin.key)?;
        if frame.exclusive != Some(pin.key.serial) {
            return Err(PoolError::StalePin);
        }
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pool() -> BufferPool {
        BufferPool::new(PoolLimits { frames: 1, pins: 4 }).unwrap()
    }
    #[test]
    fn stale_active_ids_and_reused_slot_generations_cannot_release_live_pins() {
        let mut pool = pool();
        let image = PageImage::clean(SlottedPage::new(7, 0));
        pool.install(&image).unwrap();
        let old = pool.fix_shared(7).unwrap();
        let key = old.key;
        pool.unpin_clean(old).unwrap();
        let live = pool.fix_shared(7).unwrap();
        let stale = SharedPin { key };
        assert_eq!(pool.view_shared(&stale).unwrap_err(), PoolError::StalePin);
        let error = pool.unpin_clean(stale).unwrap_err();
        assert_eq!(error.error, PoolError::StalePin);
        assert_eq!(pool.pin_count(), 1);
        pool.unpin_clean(live).unwrap();
        pool.evict(7).unwrap();
        pool.install(&image).unwrap();
        let live = pool.fix_exclusive(7).unwrap();
        let stale = ExclusivePin {
            key,
            staged: image.page.clone(),
        };
        let error = pool.unpin_aborted(stale).unwrap_err();
        assert_eq!(error.error, PoolError::StalePin);
        assert_eq!(pool.pin_count(), 1);
        pool.unpin_aborted(live).unwrap();
        let w = pool.fix_exclusive(7).unwrap();
        let key = w.key;
        let staged = w.staged.clone();
        pool.unpin_aborted(w).unwrap();
        let live = pool.fix_exclusive(7).unwrap();
        let error = pool
            .unpin_dirty(ExclusivePin { key, staged }, 1)
            .unwrap_err();
        assert_eq!(error.error, PoolError::StalePin);
        assert_eq!(pool.pin_count(), 1);
        pool.unpin_aborted(live).unwrap();
    }
    #[test]
    fn generation_and_pin_serial_exhaustion_leave_state_and_input_unchanged() {
        let mut pool = pool();
        let image = PageImage::clean(SlottedPage::new(1, 0));
        pool.slots[0].generation = u64::MAX;
        assert_eq!(pool.install(&image).unwrap_err(), PoolError::Overflow);
        assert_eq!(pool.resident_count(), 0);
        assert_eq!(image.page.header().page_id, 1);
        pool.slots[0].generation = 0;
        pool.install(&image).unwrap();
        pool.next_serial = u64::MAX;
        assert_eq!(pool.fix_shared(1).unwrap_err(), PoolError::Overflow);
        assert_eq!(pool.fix_exclusive(1).unwrap_err(), PoolError::Overflow);
        assert_eq!(pool.pin_count(), 0);
        assert_eq!(pool.evict(1).unwrap(), image);
    }

    fn pool_limits_validate_reference(l: PoolLimits) -> Result<(), PoolError> {
        if l.frames == 0 || l.frames > MAX_POOL_FRAMES || l.pins == 0 || l.pins > MAX_POOL_PINS {
            Err(PoolError::Limit)
        } else {
            Ok(())
        }
    }

    #[test]
    fn vesper_pool_limits_validate_matches_reference() {
        let mut seed = 0x9001_1117_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for _ in 0..200 {
            let l = PoolLimits {
                frames: (next() % 300) as usize,
                pins: (next() % 4500) as usize,
            };
            assert_eq!(l.validate(), pool_limits_validate_reference(l));
        }
        assert_eq!(
            PoolLimits::default().validate(),
            pool_limits_validate_reference(PoolLimits::default())
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_pool_limits_validate() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let l = PoolLimits::default();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(std::hint::black_box(l).validate());
        };
        let rust = || {
            let _ = std::hint::black_box(pool_limits_validate_reference(std::hint::black_box(l)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "pool::limits_validate port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_pool_pin_and_unpin_match_reference() {
        let mut p1 = BufferPool::new(PoolLimits { frames: 2, pins: 8 }).unwrap();
        let mut p2 = BufferPool::new(PoolLimits { frames: 2, pins: 8 }).unwrap();
        let img = PageImage::clean(SlottedPage::new(42, 5));
        p1.install(&img).unwrap();
        p2.install(&PageImage::clean(SlottedPage::new(99, 5)))
            .unwrap();

        let shared = p1.fix_shared(42).unwrap();
        assert_eq!(
            p1.frame(shared.key).is_ok(),
            p1.frame_reference(shared.key).is_ok()
        );
        let mut bad = shared.key;
        bad.pool += 1;
        assert_eq!(p1.frame(bad).err(), p1.frame_reference(bad).err());
        bad = shared.key;
        bad.slot = 9;
        assert_eq!(p1.frame(bad).err(), p1.frame_reference(bad).err());
        bad = shared.key;
        bad.generation += 1;
        assert_eq!(p1.frame(bad).err(), p1.frame_reference(bad).err());
        bad = shared.key;
        bad.page_id = 77;
        assert_eq!(p1.frame(bad).err(), p1.frame_reference(bad).err());
        p1.unpin_clean(shared).unwrap();

        let mut excl = p1.fix_exclusive(42).unwrap();
        assert_eq!(
            p1.unpin_dirty_preflight(&excl, 0),
            p1.unpin_dirty_preflight_reference(&excl, 0)
        );
        assert_eq!(
            p1.unpin_dirty_preflight(&excl, 5),
            p1.unpin_dirty_preflight_reference(&excl, 5)
        );
        assert_eq!(
            p1.unpin_dirty_preflight(&excl, 6),
            p1.unpin_dirty_preflight_reference(&excl, 6)
        );
        p1.insert(&mut excl, b"hello").unwrap();
        assert_eq!(
            p1.unpin_dirty_preflight(&excl, 10),
            p1.unpin_dirty_preflight_reference(&excl, 10)
        );
        p1.unpin_dirty(excl, 10).unwrap();

        let mut excl2 = p1.fix_exclusive(42).unwrap();
        p1.insert(&mut excl2, b"world").unwrap();
        assert_eq!(
            p1.unpin_dirty_preflight(&excl2, 12),
            p1.unpin_dirty_preflight_reference(&excl2, 12)
        );
        p1.unpin_aborted(excl2).unwrap();
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_pool_pin_and_unpin() {
        const WARMUP: usize = 200;
        const ITERS: usize = 10_000;
        const EPOCHS: usize = 7;
        let mut p = BufferPool::new(PoolLimits { frames: 2, pins: 8 }).unwrap();
        p.install(&PageImage::clean(SlottedPage::new(42, 5)))
            .unwrap();
        let mut excl = p.fix_exclusive(42).unwrap();
        p.insert(&mut excl, b"hello").unwrap();
        let key = excl.key;
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(p.frame(key).is_ok());
            let _ = std::hint::black_box(p.unpin_dirty_preflight(&excl, 10));
        };
        let rust = || {
            let _ = std::hint::black_box(p.frame_reference(key).is_ok());
            let _ = std::hint::black_box(p.unpin_dirty_preflight_reference(&excl, 10));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "pool::pin_and_unpin port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
        p.unpin_aborted(excl).unwrap();
    }

    #[test]
    fn vesper_pool_fix_and_evict_match_reference() {
        let norm = |r: Result<(PinKey, usize), PoolError>| {
            r.map(|(k, pins)| (k.pool, k.slot, k.generation, k.serial, k.page_id, pins))
        };
        let mut p = BufferPool::new(PoolLimits { frames: 2, pins: 2 }).unwrap();
        p.install(&PageImage::clean(SlottedPage::new(11, 0)))
            .unwrap();
        let frame = p.slots[0].frame.as_ref().unwrap();
        assert!(crate::port::binding::pool_can_evict(
            frame.shared.len() as u64,
            frame.exclusive.is_some()
        ));
        assert_eq!(
            norm(p.fix_prepare(0, 11, false, frame)),
            norm(p.fix_prepare_reference(0, 11, false, frame))
        );
        assert_eq!(
            norm(p.fix_prepare(0, 11, true, frame)),
            norm(p.fix_prepare_reference(0, 11, true, frame))
        );

        let s1 = p.fix_shared(11).unwrap();
        let frame = p.slots[0].frame.as_ref().unwrap();
        assert!(!crate::port::binding::pool_can_evict(
            frame.shared.len() as u64,
            frame.exclusive.is_some()
        ));
        assert_eq!(
            norm(p.fix_prepare(0, 11, true, frame)),
            norm(p.fix_prepare_reference(0, 11, true, frame))
        );
        assert_eq!(
            norm(p.fix_prepare(0, 11, false, frame)),
            norm(p.fix_prepare_reference(0, 11, false, frame))
        );

        let s2 = p.fix_shared(11).unwrap();
        let frame = p.slots[0].frame.as_ref().unwrap();
        assert_eq!(
            norm(p.fix_prepare(0, 11, false, frame)),
            norm(p.fix_prepare_reference(0, 11, false, frame))
        );

        p.unpin_clean(s1).unwrap();
        p.unpin_clean(s2).unwrap();
        let ex = p.fix_exclusive(11).unwrap();
        let frame = p.slots[0].frame.as_ref().unwrap();
        assert!(!crate::port::binding::pool_can_evict(
            frame.shared.len() as u64,
            frame.exclusive.is_some()
        ));
        assert_eq!(
            norm(p.fix_prepare(0, 11, false, frame)),
            norm(p.fix_prepare_reference(0, 11, false, frame))
        );
        p.unpin_aborted(ex).unwrap();
        assert!(p.evict(11).is_ok());
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_pool_fix_and_evict() {
        const WARMUP: usize = 200;
        const ITERS: usize = 10_000;
        const EPOCHS: usize = 7;
        let mut p = BufferPool::new(PoolLimits { frames: 2, pins: 8 }).unwrap();
        p.install(&PageImage::clean(SlottedPage::new(11, 0)))
            .unwrap();
        let frame = p.slots[0].frame.as_ref().unwrap();
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(p.fix_prepare(0, 11, false, frame));
            let _ = std::hint::black_box(crate::port::binding::pool_can_evict(0, false));
        };
        let rust = || {
            let _ = std::hint::black_box(p.fix_prepare_reference(0, 11, false, frame));
            let _ = std::hint::black_box(frame.shared.is_empty() && frame.exclusive.is_none());
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "pool::fix_and_evict port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_pool_install_and_release_match_reference() {
        let mut p = BufferPool::new(PoolLimits { frames: 2, pins: 4 }).unwrap();
        assert_eq!(
            p.install_prepare(false, Some(0)),
            p.install_prepare_reference(false, Some(0))
        );
        assert_eq!(
            p.install_prepare(true, Some(0)),
            p.install_prepare_reference(true, Some(0))
        );
        assert_eq!(
            p.install_prepare(false, None),
            p.install_prepare_reference(false, None)
        );

        p.install(&PageImage::clean(SlottedPage::new(21, 0)))
            .unwrap();
        let s = p.fix_shared(21).unwrap();
        assert_eq!(
            p.release_prepare(s.key, false),
            p.release_prepare_reference(s.key, false)
        );
        assert_eq!(
            p.release_prepare(s.key, true),
            p.release_prepare_reference(s.key, true)
        );
        p.unpin_clean(s).unwrap();

        let ex = p.fix_exclusive(21).unwrap();
        assert_eq!(
            p.release_prepare(ex.key, true),
            p.release_prepare_reference(ex.key, true)
        );
        assert_eq!(
            p.release_prepare(ex.key, false),
            p.release_prepare_reference(ex.key, false)
        );
        p.unpin_aborted(ex).unwrap();
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_pool_install_and_release() {
        const WARMUP: usize = 200;
        const ITERS: usize = 10_000;
        const EPOCHS: usize = 7;
        let mut p = BufferPool::new(PoolLimits { frames: 2, pins: 4 }).unwrap();
        p.install(&PageImage::clean(SlottedPage::new(21, 0)))
            .unwrap();
        let s = p.fix_shared(21).unwrap();
        let key = s.key;
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(p.install_prepare(false, Some(1)));
            let _ = std::hint::black_box(p.release_prepare(key, false));
        };
        let rust = || {
            let _ = std::hint::black_box(p.install_prepare_reference(false, Some(1)));
            let _ = std::hint::black_box(p.release_prepare_reference(key, false));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "pool::install_and_release port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
        p.unpin_clean(s).unwrap();
    }
}

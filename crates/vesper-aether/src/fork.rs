//! Copy-on-write snapshot fork with per-clone nonce reseeding (§37.2, §37.3).
//!
//! Host model of the `AetherVm` linear effect:
//!
//! - [`quiesce_and_snapshot`] consumes the running VM's [`Sealer`]
//!   (`sink old_sealer`) and freezes its memory into a [`SnapshotImage`].
//! - [`SnapshotImage::fork`] makes a [`ForkClone`] that shares every snapshot
//!   page until its first write, plus a [`SnapshotResumeTicket`] carrying a
//!   fresh fork epoch and VM generation id.
//! - Only [`SnapshotResumeTicket::reseed_after_fork`] produces a new
//!   [`Sealer`] for a clone. It writes the 24-byte `AetherVmGenIdWire` block
//!   into the clone's memory and derives the clone's key from the root key,
//!   generation id and epoch. A clone's pages cannot be served to a lazy-restore
//!   server before it has been reseeded ([`crate::Error::NotReseeded`]).
//!
//! Nonces are `fork_epoch_id (LE u64) || counter (LE u32)`. A [`ForkAuthority`]
//! never issues the same epoch twice, so two sealers from one authority never
//! produce the same 96-bit nonce, independently of the derived keys; that is the
//! property `lean/AetherMemory.lean` proves about its model. Key derivation
//! (BLAKE3 `derive_key`) adds key separation; no injectivity is assumed of it.
//!
//! `Sealer` and `SnapshotResumeTicket` are linear obligations: non-Clone,
//! `#[must_use]`, left only by their documented consuming calls. Dropping an
//! armed one increments [`leaked_obligations`]. Rust ownership here is not
//! evidence that the Vesper source typing rules for these types are implemented.
#![forbid(unsafe_code)]

use crate::entropy::{CLONE_ENTROPY_BYTES, CloneEntropy, EntropySources};
use crate::page_source::{PageFill, PageSource};
use crate::{Error, PAGE_BYTES};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub type Page = [u8; PAGE_BYTES];
/// Size of `AetherVmGenIdWire` (§37.2).
pub const VMGENID_WIRE_BYTES: usize = 24;
/// Hard ceiling on snapshot pages (4 GiB of 4 KiB pages).
pub const MAX_SNAPSHOT_PAGES: usize = 1 << 20;
const KEY_CONTEXT: &str = "vesper.aether.fork-epoch/1";
/// Context for clone keys that also absorb post-fork [`CloneEntropy`].
const CLONE_KEY_CONTEXT: &str = "vesper.aether.fork-epoch/2";
/// Bytes of a root or epoch key.
const KEY_BYTES: usize = blake3::OUT_LEN;
/// Bytes of an AEAD nonce: the epoch (LE u64), then the counter (LE u32).
const NONCE_BYTES: usize = 12;
#[cfg(any(test, not(feature = "vesper-port")))]
const NONCE_COUNTER_OFFSET: usize = size_of::<u64>();

#[cfg(feature = "vesper-port")]
use crate::binding::{fork_issue_epoch, fork_next_nonce};
#[cfg(not(feature = "vesper-port"))]
use {rust_issue_epoch as fork_issue_epoch, rust_next_nonce as fork_next_nonce};

#[cfg(any(test, not(feature = "vesper-port")))]
fn rust_issue_epoch(next: &mut u64, limit: u64) -> Option<u64> {
    let epoch = *next;
    if epoch == 0 || epoch > limit {
        return None;
    }
    // Only the final u64::MAX epoch wraps the cursor to the exhausted sentinel.
    *next = epoch.wrapping_add(1);
    Some(epoch)
}

#[cfg(any(test, not(feature = "vesper-port")))]
fn rust_next_nonce(epoch: u64, next: &mut u64, nonce: &mut [u8]) -> bool {
    let Ok(counter) = u32::try_from(*next) else {
        return false;
    };
    if nonce.len() != NONCE_BYTES {
        return false;
    }
    nonce[..NONCE_COUNTER_OFFSET].copy_from_slice(&epoch.to_le_bytes());
    nonce[NONCE_COUNTER_OFFSET..].copy_from_slice(&counter.to_le_bytes());
    *next += 1;
    true
}

/// Field offsets of `AetherVmGenIdWire`.
mod wire {
    pub const VM_GEN_LO: usize = 0;
    pub const VM_GEN_HI: usize = 8;
    pub const HOST_TSC_KHZ: usize = 16;
    pub const VIRTIO_MMIO_COUNT: usize = 20;
}

/// The key derivation input: the root key, the generation id (`lo`, `hi`)
/// and the epoch (LE u64 each), then for clones the post-fork entropy.
mod kdf {
    use super::{CLONE_ENTROPY_BYTES, KEY_BYTES};
    pub const GEN_LO: usize = KEY_BYTES;
    pub const GEN_HI: usize = GEN_LO + size_of::<u64>();
    pub const EPOCH: usize = GEN_HI + size_of::<u64>();
    /// A boot sealer's input ends here; a clone's entropy starts here.
    pub const ENTROPY: usize = EPOCH + size_of::<u64>();
    pub const CLONE_BYTES: usize = ENTROPY + CLONE_ENTROPY_BYTES;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkError {
    EmptyImage,
    Budget,
    InvalidLayout,
    OutOfRange,
    EpochExhausted,
    NonceExhausted,
    TicketMismatch,
    AlreadyReseeded,
    WrongLength,
}
impl std::fmt::Display for ForkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ForkError {}

/// 128-bit VM generation id: `lo` is the fork epoch, `hi` the authority instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VmGenId {
    pub lo: u64,
    pub hi: u64,
}

/// `wire struct AetherVmGenIdWire` (§37.2): four little-endian fields, 24 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmGenIdWire {
    pub vm_gen_lo: u64,
    pub vm_gen_hi: u64,
    pub host_tsc_khz: u32,
    pub virtio_mmio_count: u32,
}
impl VmGenIdWire {
    pub fn encode(&self) -> [u8; VMGENID_WIRE_BYTES] {
        let mut out = [0u8; VMGENID_WIRE_BYTES];
        crate::binding::fork_encode_vmgenid_wire(*self, &mut out);
        out
    }
    #[doc(hidden)]
    pub fn encode_reference(&self) -> [u8; VMGENID_WIRE_BYTES] {
        let mut out = [0u8; VMGENID_WIRE_BYTES];
        out[wire::VM_GEN_LO..wire::VM_GEN_HI].copy_from_slice(&self.vm_gen_lo.to_le_bytes());
        out[wire::VM_GEN_HI..wire::HOST_TSC_KHZ].copy_from_slice(&self.vm_gen_hi.to_le_bytes());
        out[wire::HOST_TSC_KHZ..wire::VIRTIO_MMIO_COUNT]
            .copy_from_slice(&self.host_tsc_khz.to_le_bytes());
        out[wire::VIRTIO_MMIO_COUNT..VMGENID_WIRE_BYTES]
            .copy_from_slice(&self.virtio_mmio_count.to_le_bytes());
        out
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, ForkError> {
        crate::binding::fork_decode_vmgenid_wire(bytes).ok_or(ForkError::WrongLength)
    }
    #[doc(hidden)]
    pub fn decode_reference(bytes: &[u8]) -> Result<Self, ForkError> {
        let b: &[u8; VMGENID_WIRE_BYTES] = bytes.try_into().map_err(|_| ForkError::WrongLength)?;
        let u64_at = |i: usize| {
            let mut w = [0u8; 8];
            w.copy_from_slice(&b[i..i + 8]);
            u64::from_le_bytes(w)
        };
        let u32_at = |i: usize| {
            let mut w = [0u8; 4];
            w.copy_from_slice(&b[i..i + 4]);
            u32::from_le_bytes(w)
        };
        Ok(Self {
            vm_gen_lo: u64_at(wire::VM_GEN_LO),
            vm_gen_hi: u64_at(wire::VM_GEN_HI),
            host_tsc_khz: u32_at(wire::HOST_TSC_KHZ),
            virtio_mmio_count: u32_at(wire::VIRTIO_MMIO_COUNT),
        })
    }
}

/// Root key material (`AeadKeySlot`); never printed or cloned.
pub struct RootKey([u8; KEY_BYTES]);
impl RootKey {
    pub fn new(bytes: [u8; KEY_BYTES]) -> Self {
        Self(bytes)
    }
}
impl std::fmt::Debug for RootKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RootKey(..)")
    }
}
impl Drop for RootKey {
    fn drop(&mut self) {
        self.0 = [0; KEY_BYTES];
        std::hint::black_box(&self.0);
    }
}

static LEAKED_SEALERS: AtomicU64 = AtomicU64::new(0);
static LEAKED_TICKETS: AtomicU64 = AtomicU64::new(0);

/// Process-wide counts of armed obligations dropped without their consuming call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeakCounts {
    pub sealers: u64,
    pub tickets: u64,
}
pub fn leaked_obligations() -> LeakCounts {
    LeakCounts {
        sealers: LEAKED_SEALERS.load(Ordering::SeqCst),
        tickets: LEAKED_TICKETS.load(Ordering::SeqCst),
    }
}

/// Boot sealers: root key, generation id and epoch. Clone sealers also absorb
/// 32 bytes of post-fork entropy (hardware RNG mixed with the OS generator).
fn derive_key(
    root: &RootKey,
    generation: VmGenId,
    epoch: u64,
    entropy: Option<&[u8; CLONE_ENTROPY_BYTES]>,
) -> [u8; KEY_BYTES] {
    let mut material = [0u8; kdf::CLONE_BYTES];
    material[..kdf::GEN_LO].copy_from_slice(&root.0);
    material[kdf::GEN_LO..kdf::GEN_HI].copy_from_slice(&generation.lo.to_le_bytes());
    material[kdf::GEN_HI..kdf::EPOCH].copy_from_slice(&generation.hi.to_le_bytes());
    material[kdf::EPOCH..kdf::ENTROPY].copy_from_slice(&epoch.to_le_bytes());
    let key = match entropy {
        None => blake3::derive_key(KEY_CONTEXT, &material[..kdf::ENTROPY]),
        Some(e) => {
            material[kdf::ENTROPY..].copy_from_slice(e);
            blake3::derive_key(CLONE_KEY_CONTEXT, &material)
        }
    };
    material = [0; kdf::CLONE_BYTES];
    std::hint::black_box(&material);
    key
}

/// Nonce state of one `AeadSealer` epoch (linear).
#[must_use = "a Sealer must be consumed by quiesce_and_snapshot or retire"]
pub struct Sealer {
    key: [u8; KEY_BYTES],
    epoch: u64,
    generation: VmGenId,
    next: u64,
    armed: bool,
}
impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealer")
            .field("epoch", &self.epoch)
            .field("generation", &self.generation)
            .field("next", &self.next)
            .finish_non_exhaustive()
    }
}
impl Sealer {
    pub(crate) fn new(
        root: &RootKey,
        epoch: u64,
        generation: VmGenId,
        entropy: Option<&[u8; CLONE_ENTROPY_BYTES]>,
    ) -> Self {
        Self {
            key: derive_key(root, generation, epoch, entropy),
            epoch,
            generation,
            next: 0,
            armed: true,
        }
    }
    pub fn fork_epoch_id(&self) -> u64 {
        self.epoch
    }
    pub fn generation(&self) -> VmGenId {
        self.generation
    }
    /// BLAKE3 hash of the epoch key, for comparing keys without exposing them.
    pub fn key_id(&self) -> [u8; KEY_BYTES] {
        *blake3::hash(&self.key).as_bytes()
    }
    /// 96-bit nonce `epoch || counter`; 2^32 nonces per epoch, then an error.
    pub fn next_nonce(&mut self) -> Result<[u8; NONCE_BYTES], ForkError> {
        let mut nonce = [0u8; NONCE_BYTES];
        fork_next_nonce(self.epoch, &mut self.next, &mut nonce)
            .then_some(nonce)
            .ok_or(ForkError::NonceExhausted)
    }
    /// Consumes the sealer without snapshotting (VM shutdown).
    pub fn retire(mut self) {
        self.armed = false;
    }
    #[cfg(test)]
    pub(crate) fn set_counter_for_test(&mut self, next: u64) {
        self.next = next;
    }
}
impl Drop for Sealer {
    fn drop(&mut self) {
        if self.armed {
            LEAKED_SEALERS.fetch_add(1, Ordering::SeqCst);
        }
        self.key = [0; KEY_BYTES];
        std::hint::black_box(&self.key);
    }
}

/// Issues fork epochs; each epoch is issued at most once. `instance` should be
/// random per host boot so that generation ids also differ across hosts; the
/// nonce-uniqueness guarantee holds only among sealers of one authority.
#[derive(Debug)]
pub struct ForkAuthority {
    instance: u64,
    next_epoch: u64,
    last_epoch: u64,
}
impl ForkAuthority {
    pub fn new(instance: u64) -> Self {
        Self::with_epoch_limit(instance, u64::MAX)
    }
    /// Issues epochs `1..=last_epoch` and then fails with `EpochExhausted`.
    pub fn with_epoch_limit(instance: u64, last_epoch: u64) -> Self {
        Self {
            instance,
            next_epoch: 1,
            last_epoch,
        }
    }
    fn issue(&mut self) -> Result<(u64, VmGenId), ForkError> {
        let epoch = fork_issue_epoch(&mut self.next_epoch, self.last_epoch)
            .ok_or(ForkError::EpochExhausted)?;
        Ok((
            epoch,
            VmGenId {
                lo: epoch,
                hi: self.instance,
            },
        ))
    }
    /// The first sealer of a freshly booted (not forked) VM.
    pub fn boot_sealer(&mut self, root: &RootKey) -> Result<Sealer, ForkError> {
        let (epoch, generation) = self.issue()?;
        Ok(Sealer::new(root, epoch, generation, None))
    }
}

/// Where the guest finds its `AetherVmGenIdWire` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmGenIdLocation {
    pub page: usize,
    pub offset: usize,
}

#[derive(Debug)]
struct ImageInner {
    pages: Vec<Option<Arc<Page>>>,
    genid: VmGenIdLocation,
    host_tsc_khz: u32,
    virtio_mmio_count: u32,
    snapshot_generation: VmGenId,
}

/// Frozen guest memory; `None` pages are zero. Cheap to clone (shared).
#[derive(Clone, Debug)]
pub struct SnapshotImage {
    inner: Arc<ImageInner>,
}

/// Snapshot input: the quiesced VM's memory and device facts.
#[derive(Debug)]
pub struct QuiescedMemory {
    pub pages: Vec<Option<Box<Page>>>,
    pub genid: VmGenIdLocation,
    pub host_tsc_khz: u32,
    pub virtio_mmio_count: u32,
}

#[cfg(any(test, not(feature = "vesper-port")))]
fn rust_validate_layout(pages: usize, genid: VmGenIdLocation) -> Result<(), ForkError> {
    if pages == 0 {
        return Err(ForkError::EmptyImage);
    }
    if pages > MAX_SNAPSHOT_PAGES {
        return Err(ForkError::Budget);
    }
    let end = genid
        .offset
        .checked_add(VMGENID_WIRE_BYTES)
        .ok_or(ForkError::InvalidLayout)?;
    if genid.page >= pages || end > PAGE_BYTES {
        return Err(ForkError::InvalidLayout);
    }
    Ok(())
}

#[cfg(not(feature = "vesper-port"))]
use rust_validate_layout as validate_layout;
#[cfg(feature = "vesper-port")]
fn validate_layout(pages: usize, genid: VmGenIdLocation) -> Result<(), ForkError> {
    crate::binding::fork_validate_layout(
        pages as u64,
        genid.page as u64,
        genid.offset as u64,
        PAGE_BYTES as u64,
        MAX_SNAPSHOT_PAGES as u64,
    )
    .map_err(Into::into)
}

/// `AetherVm::quiesce_and_fork_snapshot`: consumes the VM's sealer. On a
/// malformed layout the sealer is handed back unconsumed with the error.
pub fn quiesce_and_snapshot(
    old_sealer: Sealer,
    memory: QuiescedMemory,
) -> Result<SnapshotImage, Box<(ForkError, Sealer)>> {
    if let Err(e) = validate_layout(memory.pages.len(), memory.genid) {
        return Err(Box::new((e, old_sealer)));
    }
    let snapshot_generation = old_sealer.generation();
    let mut sealer = old_sealer;
    sealer.armed = false;
    drop(sealer);
    Ok(SnapshotImage {
        inner: Arc::new(ImageInner {
            pages: memory
                .pages
                .into_iter()
                .map(|p| p.map(|b| Arc::new(*b)))
                .collect(),
            genid: memory.genid,
            host_tsc_khz: memory.host_tsc_khz,
            virtio_mmio_count: memory.virtio_mmio_count,
            snapshot_generation,
        }),
    })
}

impl SnapshotImage {
    pub fn page_count(&self) -> usize {
        self.inner.pages.len()
    }
    /// Page `index` of the frozen image; `Some(None)` is a zero page.
    pub fn page_bytes(&self, index: usize) -> Option<Option<&Page>> {
        self.inner.pages.get(index).map(|p| p.as_deref())
    }
    // For sealing only. A frozen image cannot serve guest touches.
    #[cfg(all(
        feature = "vesper-port",
        feature = "uffd",
        target_os = "linux",
        target_arch = "x86_64"
    ))]
    pub(crate) fn frozen_pages(&self) -> Vec<Option<&Page>> {
        self.inner.pages.iter().map(Option::as_deref).collect()
    }
    pub fn genid_location(&self) -> VmGenIdLocation {
        self.inner.genid
    }
    pub fn host_tsc_khz(&self) -> u32 {
        self.inner.host_tsc_khz
    }
    pub fn virtio_mmio_count(&self) -> u32 {
        self.inner.virtio_mmio_count
    }
    /// Issues a fresh epoch and its ticket without building a host-model
    /// clone (used for clones mapped from a sealed memfd).
    pub(crate) fn issue_ticket(
        &self,
        authority: &mut ForkAuthority,
    ) -> Result<SnapshotResumeTicket, ForkError> {
        let (epoch, generation) = authority.issue()?;
        Ok(SnapshotResumeTicket {
            epoch,
            generation,
            armed: true,
        })
    }
    /// Generation id of the VM that was snapshotted.
    pub fn snapshot_generation(&self) -> VmGenId {
        self.inner.snapshot_generation
    }
    /// Copy-on-write clone plus the ticket that must reseed it.
    pub fn fork(
        &self,
        authority: &mut ForkAuthority,
    ) -> Result<(ForkClone, SnapshotResumeTicket), ForkError> {
        let ticket = self.issue_ticket(authority)?;
        Ok((
            ForkClone {
                image: Arc::clone(&self.inner),
                private: BTreeMap::new(),
                epoch: ticket.epoch,
                generation: ticket.generation,
                reseeded: false,
            },
            ticket,
        ))
    }
}

static ZERO_PAGE: Page = [0; PAGE_BYTES];

/// A forked guest memory: snapshot pages are shared until first write.
#[derive(Debug)]
pub struct ForkClone {
    image: Arc<ImageInner>,
    private: BTreeMap<usize, Box<Page>>,
    epoch: u64,
    generation: VmGenId,
    reseeded: bool,
}
impl ForkClone {
    pub fn page_count(&self) -> usize {
        self.image.pages.len()
    }
    pub fn fork_epoch_id(&self) -> u64 {
        self.epoch
    }
    pub fn generation(&self) -> VmGenId {
        self.generation
    }
    pub fn is_reseeded(&self) -> bool {
        self.reseeded
    }
    /// Number of pages this clone has copied.
    pub fn private_page_count(&self) -> usize {
        self.private.len()
    }
    /// True while page `index` is still the snapshot's (shared) page.
    pub fn is_shared(&self, index: usize) -> bool {
        !self.private.contains_key(&index)
    }
    /// Whether two clones share the same physical snapshot page allocation.
    pub fn shares_page_with(&self, other: &ForkClone, index: usize) -> bool {
        match (
            self.is_shared(index),
            other.is_shared(index),
            self.image.pages.get(index),
            other.image.pages.get(index),
        ) {
            (true, true, Some(Some(a)), Some(Some(b))) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn page(&self, index: usize) -> Result<&Page, ForkError> {
        if let Some(p) = self.private.get(&index) {
            return Ok(p);
        }
        match self.image.pages.get(index) {
            Some(Some(p)) => Ok(p),
            Some(None) => Ok(&ZERO_PAGE),
            None => Err(ForkError::OutOfRange),
        }
    }
    #[cfg(any(test, not(feature = "vesper-port")))]
    fn page_mut(&mut self, index: usize) -> Result<&mut Page, ForkError> {
        let base = match self.image.pages.get(index) {
            Some(p) => p,
            None => return Err(ForkError::OutOfRange),
        };
        Ok(self.private.entry(index).or_insert_with(|| match base {
            Some(p) => Box::new(**p),
            None => Box::new([0; PAGE_BYTES]),
        }))
    }
    #[cfg(any(test, not(feature = "vesper-port")))]
    fn check_span(&self, offset: usize, len: usize) -> Result<(), ForkError> {
        let end = offset.checked_add(len).ok_or(ForkError::OutOfRange)?;
        let total = self
            .page_count()
            .checked_mul(PAGE_BYTES)
            .ok_or(ForkError::OutOfRange)?;
        if end > total {
            return Err(ForkError::OutOfRange);
        }
        Ok(())
    }
    /// Copy-on-write store; the whole span is checked before any page copies.
    pub fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), ForkError> {
        #[cfg(feature = "vesper-port")]
        {
            let (mut index, mut within) = self.span(offset, bytes.len())?;
            let mut done = 0;
            while done < bytes.len() {
                use std::collections::btree_map::Entry;
                let (base, page): (&[u8], &mut Page) = match self.private.entry(index) {
                    Entry::Occupied(entry) => (&[], entry.into_mut()),
                    Entry::Vacant(entry) => {
                        let frozen = self.image.pages.get(index).ok_or(ForkError::OutOfRange)?;
                        let base = frozen.as_deref().map_or(&[][..], |p| p.as_slice());
                        (base, entry.insert(Box::new([0; PAGE_BYTES])))
                    }
                };
                let copied = crate::binding::fork_write_page(base, within, &bytes[done..], page);
                if copied == 0 {
                    return Err(ForkError::OutOfRange);
                }
                done += copied as usize;
                index += 1;
                within = 0;
            }
            Ok(())
        }
        #[cfg(not(feature = "vesper-port"))]
        self.rust_write(offset, bytes)
    }

    #[cfg(feature = "vesper-port")]
    fn span(&self, offset: usize, length: usize) -> Result<(usize, u64), ForkError> {
        crate::binding::fork_span(
            self.page_count() as u64,
            PAGE_BYTES as u64,
            offset as u64,
            length as u64,
            usize::MAX as u64,
        )
        .map(|(index, within)| (index as usize, within))
        .ok_or(ForkError::OutOfRange)
    }

    #[cfg(any(test, not(feature = "vesper-port")))]
    fn rust_write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), ForkError> {
        self.check_span(offset, bytes.len())?;
        let mut done = 0;
        while done < bytes.len() {
            let at = offset + done;
            let (index, within) = (at / PAGE_BYTES, at % PAGE_BYTES);
            let n = (PAGE_BYTES - within).min(bytes.len() - done);
            self.page_mut(index)?[within..within + n].copy_from_slice(&bytes[done..done + n]);
            done += n;
        }
        Ok(())
    }
    pub fn read(&self, offset: usize, out: &mut [u8]) -> Result<(), ForkError> {
        #[cfg(feature = "vesper-port")]
        {
            let (mut index, mut within) = self.span(offset, out.len())?;
            let mut done = 0;
            while done < out.len() {
                let copied =
                    crate::binding::fork_read_page(self.page(index)?, within, &mut out[done..]);
                if copied == 0 {
                    return Err(ForkError::OutOfRange);
                }
                done += copied as usize;
                index += 1;
                within = 0;
            }
            Ok(())
        }
        #[cfg(not(feature = "vesper-port"))]
        self.rust_read(offset, out)
    }
    #[cfg(any(test, not(feature = "vesper-port")))]
    fn rust_read(&self, offset: usize, out: &mut [u8]) -> Result<(), ForkError> {
        self.check_span(offset, out.len())?;
        let mut done = 0;
        while done < out.len() {
            let at = offset + done;
            let (index, within) = (at / PAGE_BYTES, at % PAGE_BYTES);
            let n = (PAGE_BYTES - within).min(out.len() - done);
            out[done..done + n].copy_from_slice(&self.page(index)?[within..within + n]);
            done += n;
        }
        Ok(())
    }
    /// The generation block as the guest would read it.
    pub fn read_genid(&self) -> Result<VmGenIdWire, ForkError> {
        let at = self.image.genid.page * PAGE_BYTES + self.image.genid.offset;
        let mut b = [0u8; VMGENID_WIRE_BYTES];
        self.read(at, &mut b)?;
        VmGenIdWire::decode(&b)
    }
}

/// Lazy-restore view of a clone. Refused until the clone has been reseeded, so
/// no restored guest code can run with the snapshot's nonce state.
impl PageSource for ForkClone {
    fn page_count(&self) -> usize {
        self.image.pages.len()
    }
    #[cfg(all(
        feature = "vesper-port",
        feature = "uffd",
        target_os = "linux",
        target_arch = "x86_64"
    ))]
    fn resident_pages(&self) -> Option<Vec<Option<&Page>>> {
        if !self.reseeded {
            return None;
        }
        let mut pages: Vec<_> = self.image.pages.iter().map(Option::as_deref).collect();
        for (index, page) in &self.private {
            pages[*index] = Some(page);
        }
        Some(pages)
    }
    fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
        if !self.reseeded {
            return Err(Error::NotReseeded);
        }
        if let Some(p) = self.private.get(&index) {
            return Ok(PageFill::Borrowed(p));
        }
        match self.image.pages.get(index) {
            Some(Some(p)) => Ok(PageFill::Borrowed(p)),
            Some(None) => Ok(PageFill::Zero),
            None => Err(Error::UnknownFault),
        }
    }
}

/// `linear struct SnapshotResumeTicket` (§37.2).
#[must_use = "a SnapshotResumeTicket must be discharged by reseed_after_fork"]
#[derive(Debug)]
pub struct SnapshotResumeTicket {
    epoch: u64,
    generation: VmGenId,
    armed: bool,
}
/// `ReseededVaultEpoch` (§37.2).
#[must_use]
#[derive(Debug)]
pub struct ReseededVaultEpoch {
    pub fresh_sealer: Sealer,
    pub fork_epoch_id: u64,
    /// Which entropy sources went into the clone key.
    pub entropy: EntropySources,
}
impl SnapshotResumeTicket {
    /// Validate before either backend writes the generation block.
    pub(crate) fn validate_clone(
        &self,
        epoch: u64,
        generation: VmGenId,
        reseeded: bool,
    ) -> Result<(), ForkError> {
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::fork_validate_ticket(
                self.epoch,
                self.generation,
                epoch,
                generation,
                reseeded,
            )
            .map_err(Into::into)
        }
        #[cfg(not(feature = "vesper-port"))]
        self.rust_validate_clone(epoch, generation, reseeded)
    }

    #[cfg(any(test, not(feature = "vesper-port")))]
    fn rust_validate_clone(
        &self,
        epoch: u64,
        generation: VmGenId,
        reseeded: bool,
    ) -> Result<(), ForkError> {
        if epoch != self.epoch || generation != self.generation {
            return Err(ForkError::TicketMismatch);
        }
        if reseeded {
            return Err(ForkError::AlreadyReseeded);
        }
        Ok(())
    }

    pub fn generation(&self) -> VmGenId {
        self.generation
    }
    pub fn fork_epoch_id(&self) -> u64 {
        self.epoch
    }
    /// `AetherVm::reseed_after_fork`: writes the clone's generation block and
    /// mints its sealer from the root key, generation id, epoch and `entropy`
    /// (gather it after the fork with [`CloneEntropy::gather`]). A ticket for
    /// another clone is handed back unconsumed.
    pub fn reseed_after_fork(
        self,
        master_key: &RootKey,
        clone: &mut ForkClone,
        entropy: CloneEntropy,
    ) -> Result<ReseededVaultEpoch, Box<(ForkError, SnapshotResumeTicket)>> {
        if let Err(error) = self.validate_clone(clone.epoch, clone.generation, clone.reseeded) {
            return Err(Box::new((error, self)));
        }
        let wire = self.wire(clone.image.host_tsc_khz, clone.image.virtio_mmio_count);
        let at = clone.image.genid.page * PAGE_BYTES + clone.image.genid.offset;
        if let Err(e) = clone.write(at, &wire.encode()) {
            return Err(Box::new((e, self)));
        }
        clone.reseeded = true;
        Ok(self.discharge(master_key, entropy))
    }

    /// The clone this ticket belongs to was found and its generation block
    /// written: consume the ticket and mint the sealer.
    pub(crate) fn discharge(
        mut self,
        master_key: &RootKey,
        entropy: CloneEntropy,
    ) -> ReseededVaultEpoch {
        self.armed = false;
        ReseededVaultEpoch {
            fresh_sealer: Sealer::new(
                master_key,
                self.epoch,
                self.generation,
                Some(entropy.bytes()),
            ),
            fork_epoch_id: self.epoch,
            entropy: entropy.sources(),
        }
    }

    /// The `AetherVmGenIdWire` this ticket's clone must see.
    pub(crate) fn wire(&self, host_tsc_khz: u32, virtio_mmio_count: u32) -> VmGenIdWire {
        VmGenIdWire {
            vm_gen_lo: self.generation.lo,
            vm_gen_hi: self.generation.hi,
            host_tsc_khz,
            virtio_mmio_count,
        }
    }
}
impl Drop for SnapshotResumeTicket {
    fn drop(&mut self) {
        if self.armed {
            LEAKED_TICKETS.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "vesper-port")]
    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_fork_counters() {
        use std::hint::black_box;

        const EPOCHS: u64 = 256;
        const NONCES_PER_EPOCH: u64 = 16;
        let run = |issue: fn(&mut u64, u64) -> Option<u64>,
                   nonce: fn(u64, &mut u64, &mut [u8]) -> bool| {
            let mut next = black_box(1);
            let mut output = [0; NONCE_BYTES];
            let mut sum = 0;
            for _ in 0..EPOCHS {
                let epoch = issue(&mut next, EPOCHS).unwrap();
                let mut counter = 0;
                for _ in 0..NONCES_PER_EPOCH {
                    assert!(nonce(epoch, &mut counter, &mut output));
                    let wire = black_box(&output);
                    sum += u64::from(wire[0]) + u64::from(wire[NONCE_COUNTER_OFFSET]);
                }
            }
            sum
        };
        let rust = || run(rust_issue_epoch, rust_next_nonce);
        let port = || run(fork_issue_epoch, fork_next_nonce);
        assert_eq!(rust(), port());
        crate::port_abba::gate("fork_counters", rust, port);
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    fn snapshot_layout_errors_and_precedence_match_without_allocating_guest_ram() {
        let last_offset = PAGE_BYTES - VMGENID_WIRE_BYTES;
        let counts = [
            0,
            1,
            2,
            MAX_SNAPSHOT_PAGES,
            MAX_SNAPSHOT_PAGES + 1,
            usize::MAX,
        ];
        for pages in counts {
            for page in [0, 1, pages.wrapping_sub(1), pages, usize::MAX] {
                for offset in [0, last_offset, last_offset + 1, PAGE_BYTES, usize::MAX] {
                    let location = VmGenIdLocation { page, offset };
                    assert_eq!(
                        validate_layout(pages, location),
                        rust_validate_layout(pages, location)
                    );
                }
            }
        }
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    fn ticket_checks_match_for_every_mismatch_and_reseed_state() {
        let ticket = SnapshotResumeTicket {
            epoch: u64::MAX,
            generation: VmGenId {
                lo: u64::MAX,
                hi: 42,
            },
            armed: false,
        };
        for epoch in [0, ticket.epoch] {
            for lo in [0, ticket.generation.lo] {
                for hi in [0, ticket.generation.hi] {
                    for reseeded in [false, true] {
                        let id = VmGenId { lo, hi };
                        assert_eq!(
                            ticket.validate_clone(epoch, id, reseeded),
                            ticket.rust_validate_clone(epoch, id, reseeded)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn issuing_the_last_epoch_cannot_restart_the_authority() {
        let mut authority = ForkAuthority::new(17);
        authority.next_epoch = u64::MAX;
        assert_eq!(
            authority.issue(),
            Ok((
                u64::MAX,
                VmGenId {
                    lo: u64::MAX,
                    hi: 17
                }
            ))
        );
        assert_eq!(authority.issue(), Err(ForkError::EpochExhausted));
        assert_eq!(authority.issue(), Err(ForkError::EpochExhausted));
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    fn epoch_and_nonce_state_match_on_boundaries_and_retries() {
        let max = u64::from(u32::MAX);
        let cursors = [
            0,
            1,
            2,
            255,
            256,
            max - 1,
            max,
            max + 1,
            u64::MAX - 1,
            u64::MAX,
        ];
        for epoch in cursors {
            for cursor in cursors {
                let (mut rust, mut port) = (cursor, cursor);
                for _ in 0..3 {
                    assert_eq!(
                        fork_issue_epoch(&mut port, epoch),
                        rust_issue_epoch(&mut rust, epoch)
                    );
                    assert_eq!(port, rust);
                }
                let (mut rust, mut port) = (cursor, cursor);
                for len in [
                    0,
                    NONCE_BYTES - 1,
                    NONCE_BYTES + 1,
                    NONCE_BYTES,
                    NONCE_BYTES,
                ] {
                    let mut expected = [0xa5; NONCE_BYTES + 1];
                    let mut actual = expected;
                    assert_eq!(
                        fork_next_nonce(epoch, &mut port, &mut actual[..len]),
                        rust_next_nonce(epoch, &mut rust, &mut expected[..len])
                    );
                    assert_eq!((port, actual), (rust, expected));
                }
            }
        }
    }

    #[test]
    fn nonce_counter_exhaustion_is_typed() {
        let mut auth = ForkAuthority::new(9);
        let root = RootKey::new([1; 32]);
        let mut s = auth.boot_sealer(&root).unwrap();
        s.set_counter_for_test(u64::from(u32::MAX));
        let last = s.next_nonce().unwrap();
        assert_eq!(&last[NONCE_COUNTER_OFFSET..], &u32::MAX.to_le_bytes());
        assert_eq!(s.next_nonce(), Err(ForkError::NonceExhausted));
        s.retire();
    }
}

#[cfg(all(test, feature = "vesper-port"))]
mod overlay_tests {
    use super::*;

    // Separate clones of one frozen image, alternating data and zero pages.
    fn clones(pages: usize) -> (ForkClone, ForkClone) {
        let generation = VmGenId { lo: 1, hi: 0 };
        let image = Arc::new(ImageInner {
            pages: (0..pages)
                .map(|n| (n % 2 == 0).then(|| Arc::new([n as u8 + 1; PAGE_BYTES])))
                .collect(),
            genid: VmGenIdLocation { page: 0, offset: 0 },
            host_tsc_khz: 0,
            virtio_mmio_count: 0,
            snapshot_generation: generation,
        });
        let new = || ForkClone {
            image: Arc::clone(&image),
            private: BTreeMap::new(),
            epoch: 2,
            generation: VmGenId { lo: 2, hi: 0 },
            reseeded: false,
        };
        (new(), new())
    }

    #[test]
    fn checked_segments_reject_malformed_ranges_and_never_touch_output() {
        use crate::binding::{fork_read_page, fork_span, fork_write_page};
        let max = u64::MAX;
        let size = PAGE_BYTES as u64;
        for cap in [u64::from(u32::MAX), max] {
            for pages in [0, 1, cap / size, cap / size + 1, max] {
                for offset in [0, 1, size - 1, size, cap - 1, cap, max] {
                    for length in [0, 1, size - 1, size, cap, max] {
                        let rust = pages
                            .checked_mul(size)
                            .filter(|&total| total <= cap)
                            .and_then(|total| {
                                offset.checked_add(length).filter(|&end| end <= total)
                            })
                            .map(|_| (offset / size, offset % size));
                        assert_eq!(fork_span(pages, size, offset, length, cap), rust);
                    }
                }
            }
        }
        assert_eq!(fork_span(0, 0, 0, 0, max), None);
        let initial = [42; PAGE_BYTES];
        let mut output = initial;
        assert_eq!(fork_write_page(&[1], 0, &[2], &mut output), 0);
        assert_eq!(fork_write_page(&[1; PAGE_BYTES], 0, &[], &mut output), 0);
        assert_eq!(fork_write_page(&[], size, &[2], &mut output), 0);
        assert_eq!(fork_read_page(&initial, max, &mut output), 0);
        assert_eq!(output, initial);
    }

    #[test]
    fn partial_and_repeated_writes_match_the_original_overlay() {
        const PAGES: usize = 5;
        let total = PAGES * PAGE_BYTES;
        let values = [
            0,
            1,
            PAGE_BYTES - 1,
            PAGE_BYTES,
            PAGE_BYTES + 1,
            2 * PAGE_BYTES - 1,
            total - 1,
            total,
            total + 1,
        ];
        let mut data: Vec<_> = (0..=total).map(|i| (i ^ (i >> 8)) as u8).collect();
        for offset in values.into_iter().chain([usize::MAX]) {
            for length in values {
                let (mut rust, mut port) = clones(PAGES);
                for start in [offset, offset.saturating_sub(1), offset] {
                    data.reverse();
                    let expected = rust.rust_write(start, &data[..length]);
                    let actual = port.write(start, &data[..length]);
                    assert_eq!(expected, actual);
                    assert_eq!(rust.private, port.private);
                    let mut expected = vec![0x55; length];
                    let mut actual = expected.clone();
                    assert_eq!(
                        rust.rust_read(start, &mut expected),
                        port.read(start, &mut actual)
                    );
                    assert_eq!(expected, actual);
                    let mut all = vec![0; total];
                    port.read(0, &mut all).unwrap();
                    for (i, page) in all.as_chunks::<PAGE_BYTES>().0.iter().enumerate() {
                        assert_eq!(page, rust.page(i).unwrap());
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_fork_overlay() {
        use std::hint::black_box;
        const PAGES: usize = 16;
        let (mut rust, mut port) = clones(PAGES);
        let bytes = vec![0x5a; PAGES * PAGE_BYTES - 2];
        let mut left = vec![0; bytes.len()];
        let mut right = left.clone();
        let mut baseline = || {
            rust.private.clear();
            rust.rust_write(1, black_box(&bytes)).unwrap();
            rust.rust_read(1, &mut left).unwrap();
            u64::from(black_box(&left)[0])
        };
        let mut candidate = || {
            port.private.clear();
            port.write(1, black_box(&bytes)).unwrap();
            port.read(1, &mut right).unwrap();
            u64::from(black_box(&right)[0])
        };
        assert_eq!(baseline(), candidate());
        crate::port_abba::gate("fork_overlay", baseline, candidate);
        assert_eq!(left, right);
    }
}

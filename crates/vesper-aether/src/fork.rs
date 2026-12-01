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
const NONCE_COUNTER_OFFSET: usize = size_of::<u64>();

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
        #[cfg(feature = "vesper-port")]
        {
            let mut out = [0u8; VMGENID_WIRE_BYTES];
            crate::binding::fork_encode_vmgenid_wire(*self, &mut out);
            out
        }
        #[cfg(not(feature = "vesper-port"))]
        self.encode_reference()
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
        #[cfg(feature = "vesper-port")]
        return crate::binding::fork_decode_vmgenid_wire(bytes).ok_or(ForkError::WrongLength);
        #[cfg(not(feature = "vesper-port"))]
        Self::decode_reference(bytes)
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
        let counter = u32::try_from(self.next).map_err(|_| ForkError::NonceExhausted)?;
        self.next += 1;
        let mut nonce = [0u8; NONCE_BYTES];
        nonce[..NONCE_COUNTER_OFFSET].copy_from_slice(&self.epoch.to_le_bytes());
        nonce[NONCE_COUNTER_OFFSET..].copy_from_slice(&counter.to_le_bytes());
        Ok(nonce)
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
        let epoch = self.next_epoch;
        if epoch == 0 || epoch > self.last_epoch {
            return Err(ForkError::EpochExhausted);
        }
        // Wraps to 0 only after issuing u64::MAX; 0 is then refused above.
        self.next_epoch = epoch.wrapping_add(1);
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

/// `AetherVm::quiesce_and_fork_snapshot`: consumes the VM's sealer. On a
/// malformed layout the sealer is handed back unconsumed with the error.
pub fn quiesce_and_snapshot(
    old_sealer: Sealer,
    memory: QuiescedMemory,
) -> Result<SnapshotImage, Box<(ForkError, Sealer)>> {
    let check = || {
        if memory.pages.is_empty() {
            return Err(ForkError::EmptyImage);
        }
        if memory.pages.len() > MAX_SNAPSHOT_PAGES {
            return Err(ForkError::Budget);
        }
        let end = memory
            .genid
            .offset
            .checked_add(VMGENID_WIRE_BYTES)
            .ok_or(ForkError::InvalidLayout)?;
        if memory.genid.page >= memory.pages.len() || end > PAGE_BYTES {
            return Err(ForkError::InvalidLayout);
        }
        Ok(())
    };
    if let Err(e) = check() {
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
        if clone.epoch != self.epoch || clone.generation != self.generation {
            return Err(Box::new((ForkError::TicketMismatch, self)));
        }
        if clone.reseeded {
            return Err(Box::new((ForkError::AlreadyReseeded, self)));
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

    #[test]
    fn nonce_counter_exhaustion_is_typed() {
        let mut auth = ForkAuthority::new(9);
        let root = RootKey::new([1; 32]);
        let mut s = auth.boot_sealer(&root).unwrap();
        s.set_counter_for_test(u64::from(u32::MAX));
        let last = s.next_nonce().unwrap();
        assert_eq!(&last[8..], &u32::MAX.to_le_bytes());
        assert_eq!(s.next_nonce(), Err(ForkError::NonceExhausted));
        s.retire();
    }
}

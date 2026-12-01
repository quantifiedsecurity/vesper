//! Bounded CPU key/value storage with 16-token pages.
//!
//! The default format stores BF16 as opaque little-endian two-byte elements in
//! `[head, width]` order; no floating-point conversion or finiteness policy is
//! applied to it. [`KvPool::with_format`] can instead store little-endian FP32
//! elements (bit-exact copies of the caller's values) for inference that must
//! not round its cache. The
//! pool owns its backing bytes; a non-clone sequence handle authorizes access.
//! Explicit release is required: dropping a handle does not reclaim its pages.
//! This host ownership protocol does not implement source-language linearity.
use crate::next_owner;

pub const TOKENS_PER_PAGE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KvError {
    InvalidConfig,
    Overflow,
    Budget,
    AllocationFailed,
    SequenceLimit,
    OutOfPages,
    TokenLimit,
    Shape,
    Position,
    ForeignOwner,
    StaleGeneration,
    StaleCheckpoint,
    GenerationExhausted,
    /// The step's element format does not match the pool's [`KvFormat`].
    Format,
}

/// Element encoding of every key/value element in a pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KvFormat {
    /// Opaque little-endian BF16 bit patterns (two bytes per element).
    Bf16,
    /// Little-endian IEEE binary32 bit patterns (four bytes per element).
    F32,
}
impl KvFormat {
    pub const fn element_bytes(self) -> usize {
        match self {
            Self::Bf16 => size_of::<u16>(),
            Self::F32 => size_of::<f32>(),
        }
    }
}
impl std::fmt::Display for KvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for KvError {}

#[derive(Clone, Copy, Debug)]
pub struct KvConfig {
    pub heads: usize,
    pub head_dim: usize,
    pub pages: usize,
    pub max_sequences: usize,
    pub max_tokens_per_sequence: usize,
    /// Payload storage budget; excludes bounded Rust bookkeeping/allocator overhead.
    pub max_bytes: usize,
}
#[derive(Clone, Copy, Debug)]
pub struct Bf16Step<'a> {
    pub heads: usize,
    pub head_dim: usize,
    pub bytes: &'a [u8],
}
#[derive(Debug)]
pub struct KvToken<'a> {
    pub key: &'a [u8],
    pub value: &'a [u8],
}

/// A borrowed page of filled K/V token slots (see [`KvPool::read_page`]).
#[derive(Debug)]
pub struct KvPage<'a> {
    pub first_position: usize,
    pub tokens: usize,
    pub keys: &'a [u8],
    pub values: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    slot: usize,
    generation: u64,
}
/// An exclusive host sequence owner. Intentionally neither Clone nor Copy.
#[must_use = "release the sequence explicitly to reclaim its pages"]
#[derive(Debug)]
pub struct Sequence {
    pool: u64,
    key: Key,
}
/// A speculative boundary, valid only in its originating sequence and epoch.
/// Successful rollback invalidates every checkpoint from that epoch.
#[derive(Debug)]
pub struct Checkpoint {
    pool: u64,
    key: Key,
    epoch: u64,
    tokens: usize,
}
/// Release errors return the live owner so callers can retry on its real pool.
#[derive(Debug)]
pub struct ReleaseFailure {
    pub error: KvError,
    pub sequence: Sequence,
}
impl std::fmt::Display for ReleaseFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}
impl std::error::Error for ReleaseFailure {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KvStats {
    pub active_sequences: usize,
    pub allocated_pages: usize,
    pub free_pages: usize,
    pub payload_bytes: usize,
}

/// Word counts of the flat tables `vesper/src/pool.ves` keeps.
mod table {
    /// `cfg`: heads, head_dim, pages, max_sequences, max_tokens_per_sequence,
    /// token_bytes, page_bytes and page references per slot.
    pub const CFG_WORDS: usize = 8;
    /// The `cfg` word that holds the page references per slot (`refs`).
    #[cfg(test)]
    pub const CFG_REFS: usize = 7;
    /// `kv_layout` output: token_bytes, page_bytes, total bytes and refs.
    pub const LAYOUT_WORDS: usize = 4;
    /// `pages`: owned, owner slot, owner generation, page generation.
    pub const PAGE_WORDS: usize = 4;
    #[cfg(test)]
    pub const PAGE_OWNED: usize = 0;
    #[cfg(test)]
    pub const PAGE_GENERATION: usize = 3;
    /// `slots`: generation, active, epoch, tokens, leased page count.
    pub const SLOT_WORDS: usize = 5;
    #[cfg(test)]
    pub const SLOT_GENERATION: usize = 0;
    #[cfg(test)]
    pub const SLOT_EPOCH: usize = 2;
    /// `leases`: one `(page, generation)` pair per page reference.
    pub const LEASE_WORDS: usize = 2;
}

/// The result codes of `vesper/src/pool.ves`.
mod pool_code {
    pub const OK: u64 = 0;
    pub const OVERFLOW: u64 = 1;
    pub const POSITION: u64 = 2;
    pub const TOKEN_LIMIT: u64 = 3;
    pub const STALE_GENERATION: u64 = 4;
    pub const OUT_OF_PAGES: u64 = 5;
    pub const GENERATION_EXHAUSTED: u64 = 6;
    pub const SEQUENCE_LIMIT: u64 = 7;
    pub const STALE_CHECKPOINT: u64 = 8;
    pub const SHAPE: u64 = 9;
    pub const FORMAT: u64 = 10;
    pub const INVALID_CONFIG: u64 = 11;
    pub const BUDGET: u64 = 12;
}

/// The port-backed pool: the same storage, with flat tables that
/// `vesper/src/pool.ves` keeps (four words per page, five per slot, and
/// `2 * refs` lease words per slot; `cfg` is the layout it reads).
#[derive(Debug)]
pub struct KvPool {
    identity: u64,
    config: KvConfig,
    format: KvFormat,
    token_bytes: usize,
    /// Read by the unit tests; the port reads it from `cfg`.
    #[cfg_attr(not(test), allow(dead_code))]
    page_bytes: usize,
    storage: Vec<u8>,
    pages: Vec<u64>,
    slots: Vec<u64>,
    leases: Vec<u64>,
    cfg: [u64; table::CFG_WORDS],
}

fn reserved<T>(count: usize) -> Result<Vec<T>, KvError> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(count)
        .map_err(|_| KvError::AllocationFailed)?;
    Ok(result)
}

/// A code of `vesper/src/pool.ves` as a result.
fn code(c: u64) -> Result<(), KvError> {
    Err(match c {
        pool_code::OK => return Ok(()),
        pool_code::OVERFLOW => KvError::Overflow,
        pool_code::POSITION => KvError::Position,
        pool_code::TOKEN_LIMIT => KvError::TokenLimit,
        pool_code::STALE_GENERATION => KvError::StaleGeneration,
        pool_code::OUT_OF_PAGES => KvError::OutOfPages,
        pool_code::GENERATION_EXHAUSTED => KvError::GenerationExhausted,
        pool_code::SEQUENCE_LIMIT => KvError::SequenceLimit,
        pool_code::STALE_CHECKPOINT => KvError::StaleCheckpoint,
        pool_code::SHAPE => KvError::Shape,
        pool_code::FORMAT => KvError::Format,
        pool_code::INVALID_CONFIG => KvError::InvalidConfig,
        pool_code::BUDGET => KvError::Budget,
        _ => KvError::ForeignOwner,
    })
}

fn port<E: crate::port::IntoFailure>(r: Result<u64, E>) -> Result<(), KvError> {
    code(crate::port::must(r))
}

// FP32 steps are lent as their native bytes, which are the little-endian
// bytes the Rust build stores only on a little-endian target.
const _: () = assert!(
    cfg!(target_endian = "little"),
    "the K/V port stores native f32 bytes"
);

impl KvPool {
    /// Allocates payload and bounded sequence tables once. Append/read/rollback/
    /// release allocate no additional backing storage.
    pub fn new(config: KvConfig) -> Result<Self, KvError> {
        Self::with_format(config, KvFormat::Bf16)
    }
    /// As [`KvPool::new`], storing elements in `format`. The byte budget counts
    /// the format's element size.
    pub fn with_format(config: KvConfig, format: KvFormat) -> Result<Self, KvError> {
        let words = [
            config.heads,
            config.head_dim,
            config.pages,
            config.max_sequences,
            config.max_tokens_per_sequence,
            config.max_bytes,
            format.element_bytes(),
        ]
        .map(|v| v as u64);
        let mut layout = [0u64; table::LAYOUT_WORDS];
        port(crate::port::binding::kv_layout(&words, &mut layout))?;
        let [token_bytes, page_bytes, bytes, refs] = layout.map(|v| v as usize);
        let identity = next_owner().map_err(|_| KvError::GenerationExhausted)?;
        let zeroed = |n: usize| {
            let mut v: Vec<u64> = reserved(n)?;
            v.resize(n, 0);
            Ok::<_, KvError>(v)
        };
        let mut storage = reserved(bytes)?;
        storage.resize(bytes, 0);
        let pages = zeroed(table::PAGE_WORDS * config.pages)?;
        let slots = zeroed(table::SLOT_WORDS * config.max_sequences)?;
        let leases = zeroed(table::LEASE_WORDS * refs * config.max_sequences)?;
        let cfg = [
            config.heads,
            config.head_dim,
            config.pages,
            config.max_sequences,
            config.max_tokens_per_sequence,
            token_bytes,
            page_bytes,
            refs,
        ]
        .map(|v| v as u64);
        Ok(Self {
            identity,
            config,
            format,
            token_bytes,
            page_bytes,
            storage,
            pages,
            slots,
            leases,
            cfg,
        })
    }
    pub fn config(&self) -> KvConfig {
        self.config
    }
    pub fn format(&self) -> KvFormat {
        self.format
    }
    pub fn stats(&self) -> KvStats {
        let mut out = [0u64; 2];
        crate::port::must(crate::port::binding::kv_stats(
            &self.pages,
            &self.slots,
            &mut out,
        ));
        let allocated_pages = out[1] as usize;
        KvStats {
            active_sequences: out[0] as usize,
            allocated_pages,
            free_pages: self.config.pages - allocated_pages,
            payload_bytes: self.storage.len(),
        }
    }
    pub fn begin(&mut self) -> Result<Sequence, KvError> {
        let mut out = [0u64; 2];
        port(crate::port::binding::kv_begin(&mut self.slots, &mut out))?;
        Ok(Sequence {
            pool: self.identity,
            key: Key {
                slot: out[0] as usize,
                generation: out[1],
            },
        })
    }
    /// The pool identity check, which stays in Rust.
    fn owned(&self, sequence: &Sequence) -> Result<(), KvError> {
        if sequence.pool != self.identity {
            return Err(KvError::ForeignOwner);
        }
        Ok(())
    }
    fn counts(&self, sequence: &Sequence) -> Result<[u64; 2], KvError> {
        self.owned(sequence)?;
        let mut out = [0u64; 2];
        port(crate::port::binding::kv_len(
            &self.slots,
            sequence.key.slot as u64,
            sequence.key.generation,
            &mut out,
        ))?;
        Ok(out)
    }
    pub fn len(&self, sequence: &Sequence) -> Result<usize, KvError> {
        Ok(self.counts(sequence)?[0] as usize)
    }
    pub fn is_empty(&self, sequence: &Sequence) -> Result<bool, KvError> {
        Ok(self.len(sequence)? == 0)
    }
    fn append_bytes(
        &mut self,
        sequence: &Sequence,
        position: usize,
        format_ok: bool,
        shape_ok: bool,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), KvError> {
        self.owned(sequence)?;
        port(crate::port::binding::kv_append(
            &mut self.storage,
            &mut self.pages,
            &mut self.slots,
            &mut self.leases,
            &self.cfg,
            sequence.key.slot as u64,
            sequence.key.generation,
            position as u64,
            format_ok,
            shape_ok,
            key,
            value,
        ))
    }
    /// `position` must equal the current length. Both complete K/V steps are
    /// validated before allocation or mutation; errors retain the sequence.
    pub fn append(
        &mut self,
        sequence: &mut Sequence,
        position: usize,
        key: Bf16Step<'_>,
        value: Bf16Step<'_>,
    ) -> Result<(), KvError> {
        let shape_ok = [key, value]
            .iter()
            .all(|s| s.heads == self.config.heads && s.head_dim == self.config.head_dim);
        let format_ok = self.format == KvFormat::Bf16;
        self.append_bytes(
            sequence,
            position,
            format_ok,
            shape_ok,
            key.bytes,
            value.bytes,
        )
    }
    /// Appends one `[heads, head_dim]` FP32 key/value step to an
    /// [`KvFormat::F32`] pool. Values are stored bit-exactly (including NaN
    /// payloads); the same validation and no-allocation rules as
    /// [`KvPool::append`] apply.
    pub fn append_f32(
        &mut self,
        sequence: &mut Sequence,
        position: usize,
        key: &[f32],
        value: &[f32],
    ) -> Result<(), KvError> {
        let format_ok = self.format == KvFormat::F32;
        self.append_bytes(
            sequence,
            position,
            format_ok,
            true,
            bytemuck::cast_slice(key),
            bytemuck::cast_slice(value),
        )
    }
    pub fn read(&self, sequence: &Sequence, position: usize) -> Result<KvToken<'_>, KvError> {
        self.owned(sequence)?;
        let mut out = [0u64; 1];
        port(crate::port::binding::kv_read(
            &self.pages,
            &self.slots,
            &self.leases,
            &self.cfg,
            sequence.key.slot as u64,
            sequence.key.generation,
            position as u64,
            &mut out,
        ))?;
        let start = out[0] as usize;
        let value = start + TOKENS_PER_PAGE * self.token_bytes;
        Ok(KvToken {
            key: &self.storage[start..start + self.token_bytes],
            value: &self.storage[value..value + self.token_bytes],
        })
    }
    pub fn read_head(
        &self,
        sequence: &Sequence,
        position: usize,
        head: usize,
    ) -> Result<KvToken<'_>, KvError> {
        if head >= self.config.heads {
            return Err(KvError::Shape);
        }
        let token = self.read(sequence, position)?;
        let bytes = self.config.head_dim * self.format.element_bytes();
        let start = head * bytes;
        Ok(KvToken {
            key: &token.key[start..start + bytes],
            value: &token.value[start..start + bytes],
        })
    }
    /// Number of pages currently leased by `sequence`.
    pub fn page_count(&self, sequence: &Sequence) -> Result<usize, KvError> {
        Ok(self.counts(sequence)?[1] as usize)
    }
    /// Borrowed view of one leased page: only its filled token slots, keys and
    /// values each laid out as `[token, head, width]` elements of the pool's
    /// format. The page's lease is validated against its current owner.
    /// Scalar-kernel attention over the first `tokens` tokens of `sequence`
    /// (`crate::attention`, which has checked the shapes): one port call
    /// that reads every page through the same lease checks as
    /// [`KvPool::read_page`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attend(
        &self,
        sequence: &Sequence,
        query: &[f32],
        scores: &mut [f32],
        out: &mut [f32],
        query_heads: usize,
        tokens: usize,
        online: bool,
    ) -> Result<(), crate::Error> {
        self.owned(sequence).map_err(crate::Error::Kv)?;
        let mut block = [0u32; TOKENS_PER_PAGE];
        let mut page = [0u64; 3];
        let status = crate::port::check(
            crate::port::binding::attend(
                &self.storage,
                &self.pages,
                &self.slots,
                &self.leases,
                &self.cfg,
                sequence.key.slot as u64,
                sequence.key.generation,
                crate::port::bits(query),
                crate::port::bits_mut(scores),
                &mut block,
                crate::port::bits_mut(out),
                &mut page,
                query_heads as u64,
                tokens as u64,
                online,
                self.format == KvFormat::F32,
            ),
            |_| crate::Error::NonFinite,
        )?;
        code(status).map_err(crate::Error::Kv)
    }
    pub fn read_page(&self, sequence: &Sequence, index: usize) -> Result<KvPage<'_>, KvError> {
        self.owned(sequence)?;
        let mut out = [0u64; 3];
        port(crate::port::binding::kv_read_page(
            &self.pages,
            &self.slots,
            &self.leases,
            &self.cfg,
            sequence.key.slot as u64,
            sequence.key.generation,
            index as u64,
            &mut out,
        ))?;
        let [first, tokens, start] = out.map(|v| v as usize);
        let plane = TOKENS_PER_PAGE * self.token_bytes;
        let used = tokens * self.token_bytes;
        Ok(KvPage {
            first_position: first,
            tokens,
            keys: &self.storage[start..start + used],
            values: &self.storage[start + plane..start + plane + used],
        })
    }
    pub fn checkpoint(&self, sequence: &Sequence) -> Result<Checkpoint, KvError> {
        self.owned(sequence)?;
        let mut out = [0u64; 2];
        port(crate::port::binding::kv_checkpoint(
            &self.slots,
            sequence.key.slot as u64,
            sequence.key.generation,
            &mut out,
        ))?;
        Ok(Checkpoint {
            pool: self.identity,
            key: sequence.key,
            epoch: out[0],
            tokens: out[1] as usize,
        })
    }
    /// Roll back to an epoch-bound checkpoint. Clears every removed token's
    /// bytes (including the retained page tail) and frees/zeros complete pages.
    /// A failed rollback leaves both owner and all stored bytes unchanged.
    pub fn rollback(
        &mut self,
        sequence: &mut Sequence,
        checkpoint: &Checkpoint,
    ) -> Result<(), KvError> {
        self.owned(sequence)?;
        let same_owner = checkpoint.pool == self.identity && checkpoint.key == sequence.key;
        port(crate::port::binding::kv_rollback(
            &mut self.storage,
            &mut self.pages,
            &mut self.slots,
            &self.leases,
            &self.cfg,
            sequence.key.slot as u64,
            sequence.key.generation,
            same_owner,
            checkpoint.epoch,
            checkpoint.tokens as u64,
        ))
    }
    /// Rolls `sequence` back to its first `tokens` tokens, as [`Self::rollback`]
    /// to a checkpoint taken at that length would (bytes cleared, whole pages
    /// freed, outstanding checkpoints invalidated). `tokens` above the current
    /// length is a [`KvError::StaleCheckpoint`].
    pub fn truncate(&mut self, sequence: &mut Sequence, tokens: usize) -> Result<(), KvError> {
        let mut checkpoint = self.checkpoint(sequence)?;
        if tokens > checkpoint.tokens {
            return Err(KvError::StaleCheckpoint);
        }
        checkpoint.tokens = tokens;
        self.rollback(sequence, &checkpoint)
    }
    /// Consumes the sequence only on success; foreign/stale owners are returned
    /// in `ReleaseFailure`. Release is also the explicit cancellation operation.
    pub fn release(&mut self, sequence: Sequence) -> Result<(), ReleaseFailure> {
        let r = self.owned(&sequence).and_then(|()| {
            port(crate::port::binding::kv_release(
                &mut self.storage,
                &mut self.pages,
                &mut self.slots,
                &self.leases,
                &self.cfg,
                sequence.key.slot as u64,
                sequence.key.generation,
            ))
        });
        r.map_err(|error| ReleaseFailure { error, sequence })
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
struct Lease {
    page: usize,
    generation: u64,
}

/// Table access for the unit tests.
#[cfg(test)]
impl KvPool {
    fn test_lease(&self, slot: usize, index: usize) -> Lease {
        let at = table::LEASE_WORDS * self.cfg[table::CFG_REFS] as usize * slot
            + table::LEASE_WORDS * index;
        Lease {
            page: self.leases[at] as usize,
            generation: self.leases[at + 1],
        }
    }
    fn test_page_free(&self, page: usize) -> bool {
        self.pages[table::PAGE_WORDS * page + table::PAGE_OWNED] == 0
    }
    fn test_page_generation(&self, page: usize) -> u64 {
        self.pages[table::PAGE_WORDS * page + table::PAGE_GENERATION]
    }
    fn test_set_page_generation(&mut self, page: usize, generation: u64) {
        self.pages[table::PAGE_WORDS * page + table::PAGE_GENERATION] = generation;
    }
    fn test_set_epoch(&mut self, slot: usize, epoch: u64) {
        self.slots[table::SLOT_WORDS * slot + table::SLOT_EPOCH] = epoch;
    }
    fn test_set_generation(&mut self, slot: usize, generation: u64) {
        self.slots[table::SLOT_WORDS * slot + table::SLOT_GENERATION] = generation;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pool() -> KvPool {
        KvPool::new(KvConfig {
            heads: 1,
            head_dim: 1,
            pages: 2,
            max_sequences: 1,
            max_tokens_per_sequence: 32,
            max_bytes: 128,
        })
        .unwrap()
    }
    fn add(pool: &mut KvPool, seq: &mut Sequence, pos: usize) -> Result<(), KvError> {
        let step = Bf16Step {
            heads: 1,
            head_dim: 1,
            bytes: &[0xff, 0x7f],
        };
        pool.append(seq, pos, step, step)
    }
    #[test]
    fn truncated_tails_and_released_pages_are_actually_zero() {
        let mut pool = pool();
        let mut seq = pool.begin().unwrap();
        add(&mut pool, &mut seq, 0).unwrap();
        let mark = pool.checkpoint(&seq).unwrap();
        for i in 1..17 {
            add(&mut pool, &mut seq, i).unwrap();
        }
        pool.rollback(&mut seq, &mark).unwrap();
        let lease = pool.test_lease(0, 0);
        let start = lease.page * pool.page_bytes;
        assert_eq!(&pool.storage[start..start + 2], &[0xff, 0x7f]);
        assert!(pool.storage[start + 2..start + 32].iter().all(|b| *b == 0));
        assert!(pool.storage[start + 34..start + 64].iter().all(|b| *b == 0));
        for i in 0..pool.config.pages {
            if pool.test_page_free(i) {
                assert!(pool.storage[i * 64..i * 64 + 64].iter().all(|b| *b == 0));
            }
        }
        pool.release(seq).unwrap();
        assert!(pool.storage.iter().all(|b| *b == 0));
    }
    #[test]
    fn generation_exhaustion_and_stale_handles_fail_without_mutation() {
        let mut pool = pool();
        let mut seq = pool.begin().unwrap();
        for i in 0..16 {
            add(&mut pool, &mut seq, i).unwrap();
        }
        let free = (0..pool.config.pages)
            .position(|p| pool.test_page_free(p))
            .unwrap();
        pool.test_set_page_generation(free, u64::MAX);
        let before = pool.storage.clone();
        let stats = pool.stats();
        assert_eq!(
            add(&mut pool, &mut seq, 16),
            Err(KvError::GenerationExhausted)
        );
        assert_eq!(pool.storage, before);
        assert_eq!(pool.stats(), stats);
        assert_eq!(pool.len(&seq), Ok(16));
        let checkpoint = pool.checkpoint(&seq).unwrap();
        pool.test_set_epoch(0, u64::MAX);
        let exhausted = Checkpoint {
            epoch: u64::MAX,
            ..checkpoint
        };
        assert_eq!(
            pool.rollback(&mut seq, &exhausted),
            Err(KvError::GenerationExhausted)
        );
        assert_eq!(pool.storage, before);
        assert_eq!(
            pool.checkpoint(&seq).unwrap_err(),
            KvError::GenerationExhausted
        );
        let stale = Sequence {
            pool: seq.pool,
            key: Key {
                generation: seq.key.generation - 1,
                ..seq.key
            },
        };
        assert_eq!(pool.read(&stale, 0).unwrap_err(), KvError::StaleGeneration);
        let failed = pool.release(stale).unwrap_err();
        assert_eq!(failed.error, KvError::StaleGeneration);
        assert_eq!(pool.storage, before);
        pool.release(seq).unwrap();
        pool.test_set_generation(0, u64::MAX);
        let stats = pool.stats();
        assert_eq!(pool.begin().unwrap_err(), KvError::GenerationExhausted);
        assert_eq!(pool.stats(), stats);
    }
    #[test]
    fn page_generation_mismatch_is_checked_before_append_read_rollback_release() {
        let mut pool = pool();
        let mut seq = pool.begin().unwrap();
        add(&mut pool, &mut seq, 0).unwrap();
        let mark = pool.checkpoint(&seq).unwrap();
        let lease = pool.test_lease(0, 0);
        let bumped = pool.test_page_generation(lease.page) + 1;
        pool.test_set_page_generation(lease.page, bumped);
        let before = pool.storage.clone();
        assert_eq!(pool.read(&seq, 0).unwrap_err(), KvError::StaleGeneration);
        assert_eq!(add(&mut pool, &mut seq, 1), Err(KvError::StaleGeneration));
        assert_eq!(
            pool.rollback(&mut seq, &mark),
            Err(KvError::StaleGeneration)
        );
        let failed = pool.release(seq).unwrap_err();
        assert_eq!(failed.error, KvError::StaleGeneration);
        assert_eq!(pool.storage, before);
        pool.test_set_page_generation(lease.page, lease.generation);
        pool.release(failed.sequence).unwrap();
    }
}

//! Opt-in Vesper codec for parked activations. The native ABI uses flat
//! buffers, so journal frames cross the boundary in entry order.

use super::{
    ActivationCheckpoint, AddressPolicy, CheckpointError, CheckpointLimits, JournalEntry,
    ParkPoint, ResumeTag, StackShape,
};
use crate::port::vesper::{
    CheckpointHeader, JournalHeader, RestoreFault, chrono_checkpoint_decode,
    chrono_checkpoint_encode, chrono_stack_displacement, chrono_verify_journal,
    chrono_verify_rebuilt, vesper__chrono__checkpoint__CheckpointFault as Fault,
    vesper__chrono__checkpoint__CheckpointLimits as Limits,
    vesper__chrono__checkpoint__LimitField as Field, vesper__chrono__checkpoint__ParkPoint as Park,
    vesper__chrono__checkpoint__StackWord as Word,
};

impl From<ParkPoint> for Park {
    fn from(point: ParkPoint) -> Self {
        Self {
            evidence_depth: point.evidence_depth,
            op: point.op,
            flags: point.flags,
            arg0: point.arg0,
            arg1: point.arg1,
        }
    }
}

impl From<Park> for ParkPoint {
    fn from(point: Park) -> Self {
        Self {
            evidence_depth: point.evidence_depth,
            op: point.op,
            flags: point.flags,
            arg0: point.arg0,
            arg1: point.arg1,
        }
    }
}

fn fault(error: Fault) -> CheckpointError {
    match error {
        Fault::Short { needed, available } => CheckpointError::Truncated {
            needed: needed as usize,
            available: available as usize,
        },
        Fault::BadMagic => CheckpointError::BadMagic,
        Fault::Version(v) => CheckpointError::UnsupportedVersion(v),
        Fault::Corrupt => CheckpointError::Corrupt,
        Fault::TrailingBytes(n) => CheckpointError::TrailingBytes(n as usize),
        Fault::TooLarge { what, len, max } => CheckpointError::TooLarge {
            what: match what {
                Field::Frame => "data",
                Field::StackWords => "stack words",
                Field::Journal => "journal",
                Field::JournalFrame => "journal data",
                Field::Image => "image",
            },
            len: len as usize,
            max: max as usize,
        },
        Fault::BadResumeTag(b) => CheckpointError::BadResumeTag(b),
        Fault::BadFlag(b) => CheckpointError::BadFlag(b),
        Fault::NoSuchEpoch(epoch) => CheckpointError::NoSuchEpoch(epoch),
    }
}

fn header(cp: &ActivationCheckpoint) -> CheckpointHeader {
    CheckpointHeader {
        fiber_id: cp.fiber_id,
        generation: cp.generation,
        park: cp.park.into(),
        anchor: cp.stack.as_ref().map(|stack| stack.anchor),
        has_image: cp.image.is_some(),
    }
}

fn words(cp: &ActivationCheckpoint) -> Vec<Word> {
    let mut words = Vec::new();
    if let Some(stack) = &cp.stack {
        words.extend(stack.words.iter().map(|&(slot, target)| Word {
            slot,
            target: target as u64,
        }));
    }
    words
}

fn journal_header(entry: &JournalEntry) -> JournalHeader {
    JournalHeader {
        park: entry.park.into(),
        value: entry.value,
        tag: entry.tag.to_u8(),
        len: entry.data.len() as u64,
    }
}

/// Encode an activation in the current format. Returns `None` if a count
/// or byte length does not fit in its 32-bit wire field.
pub fn encode(cp: &ActivationCheckpoint) -> Option<Vec<u8>> {
    let mut entries = Vec::with_capacity(cp.journal.len());
    let mut frames = Vec::new();
    for entry in &cp.journal {
        entries.push(journal_header(entry));
        frames.extend_from_slice(&entry.data);
    }
    let mut bytes = Vec::new();
    chrono_checkpoint_encode(
        header(cp),
        &cp.data_at_park,
        &cp.data,
        &words(cp),
        &entries,
        &frames,
        cp.image.as_deref().unwrap_or_default(),
        &mut bytes,
    )
    .then_some(bytes)
}

pub use crate::port::vesper::{
    chrono_bundle_limits as bundle_limits,
    vesper__chrono_2bundle__bundle__BundleLimits as BundleLimits,
};

/// The native bundle and recorder retain their status words. The codec
/// reports structured errors once the bundle has been authenticated.
#[derive(Debug)]
pub enum EpochError {
    Unencodable,
    Recorder(u32),
    Bundle { status: u32, detail: u64 },
    Checkpoint(CheckpointError),
}

pub fn capture_epoch(
    recorder: &mut crate::ring::vesper::FlightRecorder,
    time_ns: u64,
    checkpoint: &ActivationCheckpoint,
) -> Result<u32, EpochError> {
    let bytes = encode(checkpoint).ok_or(EpochError::Unencodable)?;
    crate::ring::vesper::capture_snapshot(recorder, time_ns, &bytes).map_err(EpochError::Recorder)
}

pub fn open_epoch(
    bytes: &[u8],
    key: &[u8],
    limits: BundleLimits,
    epoch: u32,
    checkpoint_limits: &CheckpointLimits,
) -> Result<(u64, ActivationCheckpoint), EpochError> {
    let mut detail = 0;
    let mut image = Vec::new();
    let start =
        crate::port::vesper::chrono_open_epoch(bytes, key, limits, epoch, &mut detail, &mut image)
            .map_err(|status| EpochError::Bundle { status, detail })?
            .ok_or(EpochError::Checkpoint(CheckpointError::NoSuchEpoch(epoch)))?;
    Ok((
        start,
        decode(&image, checkpoint_limits).map_err(EpochError::Checkpoint)?,
    ))
}

/// Verify the BLAKE3 trailer and decode either checkpoint version.
pub fn decode(
    bytes: &[u8],
    limits: &CheckpointLimits,
) -> Result<ActivationCheckpoint, CheckpointError> {
    let limits = Limits {
        max_data_bytes: limits.max_data_bytes as u64,
        max_journal: limits.max_journal as u64,
        max_stack_words: limits.max_stack_words as u64,
        max_image_bytes: limits.max_image_bytes as u64,
    };
    let mut data_at_park = Vec::new();
    let mut data = Vec::new();
    let mut words = Vec::new();
    let mut entries = Vec::new();
    let mut frames = Vec::new();
    let mut image = Vec::new();
    let header = chrono_checkpoint_decode(
        bytes,
        limits,
        &mut data_at_park,
        &mut data,
        &mut words,
        &mut entries,
        &mut frames,
        &mut image,
    )
    .map_err(fault)?;
    let stack = header.anchor.map(|anchor| StackShape {
        anchor,
        words: words
            .into_iter()
            .map(|word| (word.slot, word.target as i64))
            .collect(),
    });
    let mut rest = frames.as_slice();
    let mut journal = Vec::with_capacity(entries.len());
    for entry in entries {
        let frame = rest
            .split_off(..entry.len as usize)
            .ok_or(CheckpointError::Corrupt)?;
        journal.push(JournalEntry {
            park: entry.park.into(),
            tag: ResumeTag::from_u8(entry.tag).ok_or(CheckpointError::BadResumeTag(entry.tag))?,
            data: frame.to_vec(),
            value: entry.value,
        });
    }
    if !rest.is_empty() {
        return Err(CheckpointError::Corrupt);
    }
    Ok(ActivationCheckpoint {
        fiber_id: header.fiber_id,
        generation: header.generation,
        park: header.park.into(),
        data_at_park,
        data,
        stack,
        journal,
        image: header.has_image.then_some(image),
    })
}

fn restore_fault(error: RestoreFault) -> CheckpointError {
    match error {
        RestoreFault::Diverged {
            index,
            expected,
            found,
        } => CheckpointError::Diverged {
            park_index: index as usize,
            expected: expected.into(),
            found: found.into(),
        },
        RestoreFault::FrameSize { expected, found } => CheckpointError::DataSize {
            expected: expected as usize,
            found: found as usize,
        },
        RestoreFault::ParkMismatch => CheckpointError::Mismatch("park"),
        RestoreFault::GenerationMismatch => CheckpointError::Mismatch("generation"),
        RestoreFault::FrameMismatch => CheckpointError::Mismatch("data frame"),
        RestoreFault::DeliverySizeMismatch => CheckpointError::Mismatch("data frame size"),
        RestoreFault::ShapeMismatch => CheckpointError::Mismatch("stack shape"),
        RestoreFault::Relocated { captured, restored } => {
            CheckpointError::Relocated { captured, restored }
        }
        RestoreFault::AddressUnknown => CheckpointError::AddressUnknown,
    }
}

#[cfg(vesper_watch)]
pub(super) fn verify_image(
    saved: &ActivationCheckpoint,
    image: &vesper_fiber_abi::FiberImage,
) -> Result<(), CheckpointError> {
    use crate::port::vesper::{ImageMismatch, chrono_verify_image};

    let field = match chrono_verify_image(
        header(saved),
        &saved.data,
        image.fiber_id(),
        image.generation(),
        image.data(),
    ) {
        None => return Ok(()),
        Some(ImageMismatch::FiberId) => "fiber id",
        Some(ImageMismatch::Generation) => "generation",
        Some(ImageMismatch::Data) => "data frame",
    };
    Err(CheckpointError::ImageMismatch(field))
}

#[cfg(vesper_watch)]
pub(super) fn same_park(expected: ParkPoint, actual: ParkPoint) -> bool {
    crate::port::vesper::chrono_same_park(expected.into(), actual.into())
}

/// Check a park and its frame length before replaying the recorded delivery.
pub fn verify_entry(
    index: usize,
    entry: &JournalEntry,
    found: ParkPoint,
    data_len: usize,
) -> Result<(), CheckpointError> {
    match chrono_verify_journal(
        index as u64,
        journal_header(entry),
        found.into(),
        data_len as u64,
    ) {
        Some(error) => Err(restore_fault(error)),
        None => Ok(()),
    }
}

/// Compare the rebuilt activation with its captured park before reapplying deliveries.
pub fn verify_rebuilt(
    saved: &ActivationCheckpoint,
    current: &ActivationCheckpoint,
) -> Result<(), CheckpointError> {
    match chrono_verify_rebuilt(
        header(saved),
        &saved.data_at_park,
        saved.data.len() as u64,
        &words(saved),
        header(current),
        &current.data_at_park,
        current.data.len() as u64,
        &words(current),
    ) {
        Some(error) => Err(restore_fault(error)),
        None => Ok(()),
    }
}

/// Check stack placement and return the signed displacement of the stack anchor.
pub fn displacement(
    captured: Option<u64>,
    restored: Option<u64>,
    policy: AddressPolicy,
) -> Result<i64, CheckpointError> {
    chrono_stack_displacement(captured, restored, policy == AddressPolicy::SameAddress)
        .map(|offset| offset as i64)
        .map_err(restore_fault)
}

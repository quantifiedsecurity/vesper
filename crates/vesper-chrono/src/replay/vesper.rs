//! Replay of a sealed recording or a borrowed bundle. A caller's
//! [`Replayer`] owns the reconstructed state.

use super::{
    BundleError, FlightEvent, LineageError, OBLIGATION_HOP_BYTES, ObligationId, ReplayError,
    Replayer, TraceCursor,
};
use crate::port::vesper::{
    ReplayOpenFault, chrono_replay_batch, chrono_replay_cursor, chrono_replay_first,
    chrono_replay_lineage, chrono_replay_open, chrono_replay_plan, chrono_replay_reverse,
    chrono_replay_seek, vesper__chrono__replay__ReplaySession as Native,
    vesper__chrono__replay__ReplayWindow as Window,
    vesper__chrono_2bundle__wire__TraceCursor as Cursor,
};

pub use crate::checkpoint::vesper::{BundleLimits, bundle_limits};

pub(super) fn lineage_error(obligation_id: ObligationId, code: u32) -> ReplayError {
    const UNKNOWN: u32 = 1;
    const EVICTED: u32 = 2;
    match code {
        UNKNOWN => ReplayError::Lineage(LineageError::UnknownObligation { obligation_id }),
        EVICTED => ReplayError::Lineage(LineageError::CreationEvicted { obligation_id }),
        _ => ReplayError::Bundle(BundleError::LimitExceeded("scratch")),
    }
}

/// Restore before reporting a history gap. Redacted snapshots must never
/// reach the callback, even when the following records were also evicted.
fn begin<R: Replayer>(
    replayer: &R,
    plan: &Window,
    first_retained: u64,
    image: impl FnOnce(u64) -> Result<R::State, String>,
) -> Result<R::State, ReplayError> {
    const EVICTED: u32 = 6;
    const REDACTED: u32 = 7;
    let lamport_seq = plan.err_seq;
    match plan.err_code {
        0 | EVICTED => {}
        REDACTED => return Err(ReplayError::NotReplayable { lamport_seq }),
        _ => return Err(ReplayError::SeqOutOfRange { lamport_seq }),
    }
    let state = if plan.has_snapshot {
        image(plan.snapshot_idx).map_err(|message| ReplayError::Step {
            lamport_seq: plan.from_seq - 1,
            message,
        })?
    } else {
        replayer.initial()
    };
    if plan.err_code == EVICTED {
        return Err(ReplayError::HistoryEvicted {
            needed_from: plan.from_seq,
            first_retained,
        });
    }
    Ok(state)
}

pub(super) mod borrowed {
    use super::{ReplayError, Replayer, TraceCursor, begin};
    use crate::bundle::Bundle;
    use crate::port::vesper::{
        chrono_replay_cursor_at, chrono_replay_previous, chrono_replay_seek_cursor,
        chrono_replay_window, vesper__chrono_2bundle__redact__RedactionEntry as Redaction,
    };
    use crate::redact::RedactionTarget;
    use crate::timeline::vesper::{ChronoTimelineIndex, SnapshotEpoch, new_index, record_snapshot};

    /// Retain only search metadata. Event payloads and snapshot images
    /// remain in the caller's bundle, including on close.
    pub(crate) struct Planner {
        timeline: ChronoTimelineIndex,
        redactions: Vec<Redaction>,
        // Scalar slices cross the ABI without packing every event per query.
        writes: std::collections::HashMap<u64, Vec<u64>>,
    }

    impl Planner {
        pub(crate) fn new(bundle: &Bundle) -> Self {
            let mut timeline = new_index();
            for (offset, snapshot) in bundle.snapshots.iter().enumerate() {
                let epoch = SnapshotEpoch {
                    epoch_id: snapshot.epoch_id,
                    start_lamport_seq: snapshot.start_lamport_seq,
                    arena_cow_offset: offset as u64,
                };
                assert_eq!(
                    record_snapshot(&mut timeline, epoch),
                    0,
                    "validated snapshot"
                );
            }
            // A single image may have many redacted fields. Bound the ABI
            // projection to one entry per retained snapshot.
            let mut seen = vec![false; bundle.snapshots.len()];
            let redactions = bundle
                .redactions
                .iter()
                .filter_map(|entry| {
                    let RedactionTarget::Snapshot { epoch_id } = entry.target else {
                        return None;
                    };
                    let index = bundle
                        .snapshots
                        .binary_search_by_key(&epoch_id, |s| s.epoch_id)
                        .ok()?;
                    if std::mem::replace(&mut seen[index], true) {
                        return None;
                    }
                    let (target_tag, target_val) = entry.target.tag();
                    Some(Redaction {
                        target_tag,
                        target_val,
                        offset: entry.offset,
                        len: entry.len,
                    })
                })
                .collect();
            Self {
                timeline,
                redactions,
                writes: std::collections::HashMap::new(),
            }
        }

        pub(crate) fn index_write(&mut self, place_hash: u64, seq: u64) {
            self.writes.entry(place_hash).or_default().push(seq);
        }

        pub(crate) fn reverse(
            &self,
            place_hash: u64,
            before_seq: u64,
        ) -> (Result<TraceCursor, ReplayError>, u32) {
            let writes = self.writes.get(&place_hash).map_or(&[][..], Vec::as_slice);
            let result = crate::port::vesper::chrono_replay_reverse_cursor(
                &self.timeline,
                writes,
                before_seq,
            );
            let cursor = if result.found {
                Ok(result.cursor.into())
            } else {
                Err(ReplayError::NoEarlierWrite {
                    place_hash,
                    before_seq,
                })
            };
            (cursor, result.probes)
        }

        pub(crate) fn cursor_at(&self, seq: u64) -> TraceCursor {
            chrono_replay_cursor_at(&self.timeline, seq).into()
        }

        pub(crate) fn seek(
            &self,
            bundle: &Bundle,
            lamport_seq: u64,
        ) -> Result<TraceCursor, ReplayError> {
            chrono_replay_seek_cursor(
                &self.timeline,
                bundle.first_seq,
                bundle.next_seq,
                lamport_seq,
            )
            .map(Into::into)
            .map_err(|_| ReplayError::SeqOutOfRange { lamport_seq })
        }

        pub(crate) fn state_at_from<R: Replayer>(
            &self,
            bundle: &Bundle,
            replayer: &R,
            seq: u64,
            snapshots: bool,
        ) -> Result<R::State, ReplayError> {
            let plan = chrono_replay_window(
                &self.timeline,
                &self.redactions,
                bundle.first_seq,
                bundle.next_seq,
                seq,
                snapshots,
            );
            let mut state = begin(replayer, &plan, bundle.first_seq, |idx| {
                replayer.restore(&bundle.snapshots[idx as usize].image)
            })?;
            for lamport_seq in plan.from_seq..=plan.to_seq {
                let record = bundle
                    .record(lamport_seq)
                    .ok_or(ReplayError::SeqOutOfRange { lamport_seq })?;
                if replayer.models(record.effect_id)
                    && (record.digest || bundle.is_redacted(lamport_seq))
                {
                    return Err(ReplayError::NotReplayable { lamport_seq });
                }
                replayer
                    .apply(&mut state, &record.as_event())
                    .map_err(|message| ReplayError::Step {
                        lamport_seq,
                        message,
                    })?;
            }
            Ok(state)
        }

        pub(crate) fn step_back<R: Replayer>(
            &self,
            bundle: &Bundle,
            replayer: &R,
            cursor: &mut TraceCursor,
        ) -> Result<(TraceCursor, R::State), ReplayError> {
            let seq = chrono_replay_previous(bundle.first_seq, cursor.lamport_seq)
                .map_err(|_| ReplayError::AtStart)?;
            let state = self.state_at_from(bundle, replayer, seq, true)?;
            *cursor = self.cursor_at(seq);
            Ok((*cursor, state))
        }
    }
}

/// Keep the native bundle status and index diagnostics on rejection.
#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    Bundle { status: u32, detail: u64 },
    Index { status: u32, detail: Vec<u64> },
}

impl From<Cursor> for TraceCursor {
    fn from(cursor: Cursor) -> Self {
        Self {
            epoch_id: cursor.epoch_id,
            lamport_seq: cursor.lamport_seq,
        }
    }
}

/// Close the session explicitly to release the recording and its indexes.
#[must_use = "a ReplaySession must be closed with close()"]
pub struct ReplaySession {
    native: Native,
    closed: bool,
}

impl ReplaySession {
    pub fn open_bundle(bytes: &[u8], key: &[u8], limits: BundleLimits) -> Result<Self, OpenError> {
        let mut index_detail = Vec::new();
        let native = chrono_replay_open(bytes, key, limits, &mut index_detail).map_err(
            |fault| match fault {
                ReplayOpenFault::BundleRejected(status, detail) => {
                    OpenError::Bundle { status, detail }
                }
                ReplayOpenFault::IndexRejected(status) => OpenError::Index {
                    status,
                    detail: index_detail,
                },
            },
        )?;
        Ok(Self {
            native,
            closed: false,
        })
    }

    pub fn cursor(&self) -> TraceCursor {
        chrono_replay_cursor(&self.native).into()
    }

    pub fn seek(&mut self, lamport_seq: u64) -> Result<TraceCursor, ReplayError> {
        chrono_replay_seek(&mut self.native, lamport_seq)
            .map(Into::into)
            .map_err(|_| ReplayError::SeqOutOfRange { lamport_seq })
    }

    pub fn reverse_watch_inout(&mut self, place_hash: u64) -> Result<TraceCursor, ReplayError> {
        let before_seq = self.cursor().lamport_seq;
        chrono_replay_reverse(&mut self.native, place_hash)
            .map(Into::into)
            .map_err(|_| ReplayError::NoEarlierWrite {
                place_hash,
                before_seq,
            })
    }

    pub fn query_linear_lineage_into(
        &self,
        obligation_id: ObligationId,
        scratch: &mut [u8],
    ) -> Result<usize, ReplayError> {
        let wire = chrono_replay_lineage(&self.native, obligation_id, scratch.len() as u64)
            .map_err(|code| lineage_error(obligation_id, code))?;
        scratch[..wire.len()].copy_from_slice(&wire);
        Ok(wire.len() / OBLIGATION_HOP_BYTES)
    }

    pub fn state_at<R: Replayer>(&self, replayer: &R, seq: u64) -> Result<R::State, ReplayError> {
        self.state_at_from(replayer, seq, true)
    }

    /// Restore before checking eviction so that an invalid image has the
    /// same error precedence as in [`super::ReplaySession::state_at_from`].
    pub fn state_at_from<R: Replayer>(
        &self,
        replayer: &R,
        seq: u64,
        use_snapshots: bool,
    ) -> Result<R::State, ReplayError> {
        let mut image = Vec::new();
        let plan = chrono_replay_plan(&self.native, seq, use_snapshots, &mut image);
        let mut state = begin(replayer, &plan, chrono_replay_first(&self.native), |_| {
            replayer.restore(&image)
        })?;
        let mut lamport_seq = plan.from_seq;
        while lamport_seq <= plan.to_seq {
            let mut payload = Vec::new();
            let events = chrono_replay_batch(&self.native, lamport_seq, plan.to_seq, &mut payload);
            if events.is_empty() {
                return Err(ReplayError::SeqOutOfRange { lamport_seq });
            }
            let mut remaining = payload.as_slice();
            for event in events {
                if replayer.models(event.effect_id) && (event.digest || event.redacted) {
                    return Err(ReplayError::NotReplayable { lamport_seq });
                }
                let (data, rest) = remaining.split_at(event.payload_len as usize);
                remaining = rest;
                let record = FlightEvent {
                    lamport_seq,
                    fiber_id: event.fiber_id,
                    time_ns: event.time_ns,
                    effect_id: event.effect_id,
                    op_tag: event.op_tag,
                    digest: event.digest,
                    payload: data,
                };
                replayer
                    .apply(&mut state, &record)
                    .map_err(|message| ReplayError::Step {
                        lamport_seq,
                        message,
                    })?;
                lamport_seq += 1;
            }
        }
        Ok(state)
    }

    /// Commit the cursor move only after all callbacks succeeded.
    pub fn step_back<R: Replayer>(
        &mut self,
        replayer: &R,
    ) -> Result<(TraceCursor, R::State), ReplayError> {
        let current = self.cursor().lamport_seq;
        let target =
            crate::port::vesper::chrono_replay_previous(chrono_replay_first(&self.native), current)
                .map_err(|_| ReplayError::AtStart)?;
        let state = self.state_at(replayer, target)?;
        Ok((self.seek(target)?, state))
    }

    pub fn close(mut self) {
        self.closed = true;
    }
}

impl Drop for ReplaySession {
    fn drop(&mut self) {
        if !self.closed {
            super::report_leak();
        }
    }
}

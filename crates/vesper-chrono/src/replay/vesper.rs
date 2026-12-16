//! Opt-in replay of a sealed recording. Vesper owns the bundle, indexes
//! and cursor. A caller's [`Replayer`] owns the reconstructed state.

use super::{
    BundleError, FlightEvent, LineageError, OBLIGATION_HOP_BYTES, ObligationId, ReplayError,
    Replayer, TraceCursor,
};
use crate::port::vesper::{
    ReplayOpenFault, chrono_replay_batch, chrono_replay_cursor, chrono_replay_first,
    chrono_replay_lineage, chrono_replay_open, chrono_replay_plan, chrono_replay_reverse,
    chrono_replay_seek, vesper__chrono__replay__ReplaySession as Native,
    vesper__chrono_2bundle__wire__TraceCursor as Cursor,
};

pub use crate::checkpoint::vesper::{BundleLimits, bundle_limits};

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
        const UNKNOWN: u32 = 1;
        const EVICTED: u32 = 2;
        let wire = chrono_replay_lineage(&self.native, obligation_id, scratch.len() as u64)
            .map_err(|code| match code {
                UNKNOWN => ReplayError::Lineage(LineageError::UnknownObligation { obligation_id }),
                EVICTED => ReplayError::Lineage(LineageError::CreationEvicted { obligation_id }),
                _ => ReplayError::Bundle(BundleError::LimitExceeded("scratch")),
            })?;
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
        const EVICTED: u32 = 6;
        const REDACTED: u32 = 7;
        let mut image = Vec::new();
        let plan = chrono_replay_plan(&self.native, seq, use_snapshots, &mut image);
        let lamport_seq = plan.err_seq;
        match plan.err_code {
            0 | EVICTED => {}
            REDACTED => return Err(ReplayError::NotReplayable { lamport_seq }),
            _ => return Err(ReplayError::SeqOutOfRange { lamport_seq }),
        }
        let mut state = if plan.has_snapshot {
            replayer
                .restore(&image)
                .map_err(|message| ReplayError::Step {
                    lamport_seq: plan.from_seq - 1,
                    message,
                })?
        } else {
            replayer.initial()
        };
        if plan.err_code == EVICTED {
            return Err(ReplayError::HistoryEvicted {
                needed_from: plan.from_seq,
                first_retained: chrono_replay_first(&self.native),
            });
        }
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
        if current <= chrono_replay_first(&self.native) {
            return Err(ReplayError::AtStart);
        }
        let target = current - 1;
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

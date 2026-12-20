//! The replicated-log endpoint ([`Replica`]) over the Vesper consensus kernel
//! in `vesper/src/replog.ves`.
//!
//! The host supplies the transport, drives elections and delivery, and
//! persists the state returned by [`Replica::persistent`] before it releases a
//! vote, proposal or append reply. The Raft election restriction and the
//! AppendEntries consistency rule are Vesper code; [`crate::raft`] holds the
//! wire types. `@vesper/chorus-warp` (`vesper/warp`) runs the replicated log
//! over mutually authenticated Warp QUIC streams.

use crate::durable::PersistentState;
use crate::port::{self, binding};
use crate::raft::{AppendAck, Entry, RaftAppendWireHeader, VoteReq, WireError, encode_batch};

#[derive(Debug)]
pub enum ReplogError {
    Config(&'static str),
}

/// `replog_validate_cfg` results (`ReplogCfgErr`, `vesper/src/replog.ves`).
mod replog_cfg_err {
    pub(super) const OK: u64 = 0;
}

/// One Vesper replicated-log endpoint for a transport supplied by the host.
/// The host drives elections and delivery, and must persist the state returned
/// by [`Self::persistent`] before releasing a vote, proposal or append reply.
/// This endpoint uses a fixed membership and an uncompacted log.
pub struct Replica {
    id: u64,
    core: binding::vesper__chorus__replog__ReplogCore,
}

impl Replica {
    /// Restore only the durable term, vote and log. The applied prefix is
    /// already committed. A leader must reestablish any later commit index.
    pub fn recover(
        nodes: u32,
        id: u32,
        applied: usize,
        state: &PersistentState,
    ) -> Result<Self, ReplogError> {
        if binding::p2_replog_validate_cfg(nodes.into(), crate::raft::MAX_BATCH.into())
            != replog_cfg_err::OK
            || id >= nodes
            || state.voted_for.is_some_and(|v| v >= nodes)
        {
            return Err(ReplogError::Config("invalid replica membership"));
        }
        if state.snapshot_index != 0
            || state.snapshot_term != 0
            || !state.snapshot_image.is_empty()
            || applied > state.log.len()
        {
            return Err(ReplogError::Config(
                "expected an uncompacted log covering the applied prefix",
            ));
        }
        let entries: Vec<_> = state
            .log
            .iter()
            .map(|e| binding::repr::vesper__chorus__wire__RaftEntry {
                term: e.term,
                cmd: e.cmd,
            })
            .collect();
        let id = u64::from(id);
        let core = binding::p2_replica_recover(
            nodes.into(),
            id,
            state.term,
            state.voted_for.map_or(port::NONE, u64::from),
            applied as u64,
            &entries,
        );
        Ok(Self { id, core })
    }

    fn term(&self) -> u64 {
        self.core.as_ref().nd_term().as_slice()[self.id as usize]
    }

    pub fn committed(&self) -> usize {
        self.core.as_ref().nd_commit().as_slice()[self.id as usize] as usize
    }

    pub fn persistent(&self) -> PersistentState {
        let i = self.id as usize;
        let state = self.core.as_ref();
        let first = state.nd_log_off().as_slice()[i] as usize;
        let len = state.nd_log_len().as_slice()[i] as usize;
        let log = (first..first + len)
            .map(|pos| {
                let e = state.log_pool().get(pos).expect("Chorus log slot");
                Entry {
                    term: e.term,
                    cmd: e.cmd,
                }
            })
            .collect();
        let vote = state.nd_voted_for().as_slice()[i];
        PersistentState {
            term: self.term(),
            voted_for: (vote != port::NONE).then_some(vote as u32),
            log,
            ..PersistentState::default()
        }
    }

    /// Begin a new term and return the encoded RequestVote, if newer.
    pub fn campaign(&mut self, term: u64) -> Option<Vec<u8>> {
        if !binding::p2_replog_start_elect(&mut self.core, self.id, term) {
            return None;
        }
        let prep = binding::p2_replog_prep_vote(&mut self.core, self.id);
        let mut frame = vec![0; VoteReq::LEN];
        binding::p2_votereq_encode(&prep.req, &mut frame);
        Some(frame)
    }

    pub fn vote(&mut self, frame: &[u8]) -> Result<(u64, bool), WireError> {
        let req = binding::p2_votereq_decode(frame).map_err(port::wire_err_to_raft)?;
        let vote = binding::p2_replog_on_vote_req(&mut self.core, self.id, &req);
        Ok((vote.term, vote.grant.get()))
    }

    /// The caller counts distinct grants for this campaign, including this node.
    pub fn elect(&mut self, votes: u64, now: u64) -> bool {
        let term = self.term();
        let elected = binding::p2_replog_finish_elect(&mut self.core, now, self.id, term, votes);
        if elected {
            binding::p2_replog_begin_lead(&mut self.core, self.id);
        }
        elected
    }

    pub fn propose(&mut self, cmd: u64) {
        binding::p2_replica_propose(&mut self.core, self.id, cmd);
    }

    /// Return the last index sent and the encoded AppendEntries batch.
    pub fn prepare(&mut self, peer: u32) -> Option<(u64, Vec<u8>)> {
        let peer = u64::from(peer);
        if peer == self.id || peer >= self.core.as_ref().n() {
            return None;
        }
        let prep = binding::p2_replog_prep_append(&mut self.core, self.id, peer);
        let off = prep.entry_off as usize;
        let len = prep.entry_len as usize;
        let pool = self.core.as_ref().log_pool();
        let entries: Vec<Entry> = (off..off + len)
            .map(|idx| {
                let e = pool.get(idx).expect("log entry");
                Entry {
                    term: e.term,
                    cmd: e.cmd,
                }
            })
            .collect();
        let header = RaftAppendWireHeader {
            term: prep.header.term,
            leader_id: prep.header.leader_id.get(),
            follower_slot: prep.header.follower_slot.get(),
            prev_log_index: prep.header.prev_log_index,
            prev_log_term: prep.header.prev_log_term,
            leader_commit: prep.header.leader_commit,
        };
        Some((prep.sent_last, encode_batch(&header, &entries)))
    }

    pub fn append(&mut self, frame: &[u8]) -> Result<Vec<u8>, WireError> {
        let mut entries = Vec::new();
        let header =
            binding::p2_batch_decode(frame, &mut entries).map_err(port::wire_err_to_raft)?;
        let raw: Vec<_> = entries
            .iter()
            .map(binding::repr::vesper__chorus__wire__RaftEntry::from_value)
            .collect();
        let result = binding::p2_replog_on_append_req(&mut self.core, self.id, &header, &raw);
        let mut reply = vec![0; AppendAck::LEN];
        binding::p2_ack_encode(&result.ack, &mut reply);
        Ok(reply)
    }

    /// Process the response to the current term's batch. A false result
    /// ends this round of leadership.
    pub fn acknowledge(
        &mut self,
        peer: u32,
        last: u64,
        now: u64,
        frame: &[u8],
    ) -> Result<bool, WireError> {
        let peer = u64::from(peer);
        if peer == self.id || peer >= self.core.as_ref().n() {
            return Ok(false);
        }
        let ack = binding::p2_ack_decode(frame).map_err(port::wire_err_to_raft)?;
        let term = self.term();
        if u64::from(ack.follower_id.get()) != peer || ack.term < term {
            return Ok(false);
        }
        let decision = binding::p2_replog_on_append_resp(
            &mut self.core,
            now,
            self.id,
            peer,
            term,
            last,
            &ack,
            ack.accepted.get(),
        );
        Ok(decision.keep_leading.get() && !decision.has_violation.get())
    }
}

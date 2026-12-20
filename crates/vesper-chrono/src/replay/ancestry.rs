//! Borrow compact, immutable lineage metadata across the replay ABI.
use super::vesper::lineage_error;
use super::{
    BundleError, OBLIGATION_HOP_BYTES, ObligationHop, ObligationId, ObligationLineage, Provenance,
    ReplayError,
};
use crate::port::vesper::{
    chrono_replay_ancestry, chrono_replay_chain, chrono_replay_encode_hops,
    vesper__chrono_2bundle__wire__ObligationHopWire as Wire,
};

pub(super) struct Index {
    first: ObligationId,
    parents: Vec<ObligationId>,
    truncated: Vec<ObligationId>,
}

impl Index {
    pub(super) fn new(lineage: &ObligationLineage) -> Self {
        let (first, parents) = lineage.replay_parents();
        Self {
            first,
            parents,
            truncated: lineage.truncated().collect(),
        }
    }

    pub(super) fn chain<'a>(
        &self,
        lineage: &'a ObligationLineage,
        id: ObligationId,
    ) -> Result<&'a [ObligationHop], ReplayError> {
        let retained =
            chrono_replay_chain(self.first, self.parents.len() as u64, &self.truncated, id)
                .map_err(|code| lineage_error(id, code))?;
        Ok(lineage.retained_hops(retained))
    }

    pub(super) fn provenance(
        &self,
        lineage: &ObligationLineage,
        id: ObligationId,
    ) -> Result<Provenance, ReplayError> {
        let mut ids = Vec::new();
        let evicted =
            chrono_replay_ancestry(self.first, &self.parents, &self.truncated, id, &mut ids)
                .map_err(|code| lineage_error(id, code))?;
        let chains = ids
            .into_iter()
            .map(|ancestor| (ancestor, lineage.retained_hops(ancestor).to_vec()))
            .collect();
        Ok(Provenance {
            chains,
            evicted_ancestor: (evicted != 0).then_some(evicted),
        })
    }
}

pub(super) const BATCH_HOPS: usize = 64;

pub(super) fn encode(
    chain: &[ObligationHop],
    mut scratch: &mut [u8],
) -> Result<usize, ReplayError> {
    const EMPTY: Wire = Wire {
        lamport_seq: 0,
        fiber_id: 0,
        source_span_id: 0,
        hop_kind_tag: 0,
    };
    let mut wire = [EMPTY; BATCH_HOPS];
    let mut remaining = chain.len();
    for batch in chain.chunks(BATCH_HOPS) {
        for (out, hop) in wire.iter_mut().zip(batch) {
            *out = Wire {
                lamport_seq: hop.lamport_seq,
                fiber_id: hop.fiber_id,
                source_span_id: hop.source_span_id,
                hop_kind_tag: hop.kind.tag(),
            };
        }
        if !chrono_replay_encode_hops(&wire[..batch.len()], remaining as u64, scratch) {
            return Err(ReplayError::Bundle(BundleError::LimitExceeded("scratch")));
        }
        remaining -= batch.len();
        scratch = &mut scratch[batch.len() * OBLIGATION_HOP_BYTES..];
    }
    Ok(chain.len())
}

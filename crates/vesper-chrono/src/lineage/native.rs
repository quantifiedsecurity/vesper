//! Vesper validates the transition before the host updates borrowed chain
//! storage. Keep successor arithmetic in the host for overflow-check parity.
use super::{
    HopKind, LineageError, ObligationHop, ObligationId, ObligationLineage, ObligationStatus,
};
use crate::port::vesper::{
    chrono_lineage_audit, chrono_lineage_change, chrono_lineage_mint_id, chrono_lineage_select,
    chrono_lineage_status, vesper__chrono__mutable_1lineage__ChainStatus as Status,
    vesper__chrono__mutable_1lineage__LineageChange as Change,
    vesper__chrono__mutable_1lineage__MintId as MintId,
    vesper__chrono__mutable_1lineage__RecordFacts as Facts,
};

impl ObligationLineage {
    fn largest_evicted(&self) -> ObligationId {
        self.truncated.last().copied().unwrap_or_default()
    }

    /// Mint the next obligation id with a creation record.
    pub fn mint(
        &mut self,
        lamport_seq: u64,
        fiber_id: u64,
        source_span_id: u32,
        parent: Option<ObligationId>,
    ) -> Result<ObligationId, LineageError> {
        let id = match chrono_lineage_mint_id(
            self.next_id,
            self.base,
            self.allow_truncated_prefix,
            self.largest_evicted(),
        ) {
            MintId::Exact(id) => id,
            MintId::SuccessorOf(last) => last + 1,
        };
        self.record(
            id,
            ObligationHop {
                lamport_seq,
                fiber_id,
                source_span_id,
                kind: HopKind::Mint { parent },
            },
        )?;
        Ok(id)
    }

    /// Append one hop, enforcing order, monotonic mint ids and a single terminal.
    pub fn record(&mut self, id: ObligationId, hop: ObligationHop) -> Result<(), LineageError> {
        let parent = match hop.kind {
            HopKind::Mint { parent } => parent,
            _ => None,
        };
        let change = chrono_lineage_change(Facts {
            id,
            seq: hop.lamport_seq,
            tag: hop.kind.tag(),
            parent,
            parent_retained: parent.is_some_and(|p| self.chains.contains_key(&p)),
            prior_tag: self
                .chains
                .get(&id)
                .and_then(|chain| chain.last())
                .map(|h| h.kind.tag()),
            creation_evicted: self.truncated.contains(&id),
            last_seq: self.last_seq,
            allow_truncated: self.allow_truncated_prefix,
            base: self.base,
            largest_evicted: self.largest_evicted(),
            next_id: self.next_id,
        });
        match change {
            Change::Mint(next) => {
                self.base.get_or_insert(id);
                self.next_id = next;
                self.chains.insert(id, vec![hop]);
            }
            Change::Append => self.chains.get_mut(&id).expect("retained chain").push(hop),
            Change::RememberEvicted => {
                self.truncated.insert(id);
            }
            Change::Exhausted => {
                // The first mint fixes the window base before its successor
                // is checked, even when the successor cannot be represented.
                self.base.get_or_insert(id);
                return Err(LineageError::IdExhausted);
            }
            Change::OutOfOrder(previous) => {
                return Err(LineageError::OutOfOrder {
                    previous,
                    got: hop.lamport_seq,
                });
            }
            Change::Unknown => return Err(LineageError::UnknownObligation { obligation_id: id }),
            Change::DoubleMint => return Err(LineageError::DoubleMint { obligation_id: id }),
            Change::NonMonotonic(expected) => {
                return Err(LineageError::NonMonotonicId { expected, got: id });
            }
            Change::AfterPrefix(last) => {
                return Err(LineageError::NonMonotonicId {
                    expected: last + 1,
                    got: id,
                });
            }
            Change::UnknownParent(parent) => return Err(LineageError::UnknownParent { parent }),
            Change::AfterTerminal => return Err(LineageError::AfterTerminal { obligation_id: id }),
        }
        self.last_seq = Some(hop.lamport_seq);
        Ok(())
    }

    pub fn status(&self, id: ObligationId) -> Result<ObligationStatus, LineageError> {
        let tag = self.chain(id)?.last().expect("retained mint").kind.tag();
        Ok(match chrono_lineage_status(tag) {
            Status::Live => ObligationStatus::Live,
            Status::Discharged => ObligationStatus::Discharged,
            Status::Leaked => ObligationStatus::Leaked,
        })
    }

    fn select(&self, leaks: bool) -> Vec<ObligationId> {
        let (ids, tags): (Vec<_>, Vec<_>) = self
            .chains
            .iter()
            .map(|(&id, chain)| (id, chain.last().expect("retained mint").kind.tag()))
            .unzip();
        chrono_lineage_select(&ids, &tags, leaks)
    }

    /// Obligations that have no terminal record.
    pub fn open_obligations(&self) -> Vec<ObligationId> {
        self.select(false)
    }

    pub fn leaked(&self) -> Vec<ObligationId> {
        self.select(true)
    }

    /// Check that each chain starts at its only mint and has no hop after a terminal.
    pub fn audit_complete(&self) -> bool {
        let mut tags = Vec::new();
        self.chains.values().all(|chain| {
            tags.clear();
            tags.extend(chain.iter().map(|hop| hop.kind.tag()));
            chrono_lineage_audit(&tags)
        })
    }
}

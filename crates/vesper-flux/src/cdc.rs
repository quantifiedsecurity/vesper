use super::{Circuit, Executor, TickInput};
use crate::{Budget, CELL_BYTES, Error, ZSet, zset::Accumulator};
#[cfg(test)]
use std::ops::Range;

/// Most source bindings one policy (and one checkpoint) may hold.
pub(crate) const MAX_BINDINGS: usize = 1024;
/// Most records one CDC batch may hold.
const MAX_BATCH_RECORDS: usize = 65536;
/// Most bytes one CDC batch may hold.
const MAX_BATCH_BYTES: usize = 8 * 1024 * 1024;

/// Padding-free wire value, encoded explicitly as exactly 32 little-endian bytes.
/// Timestamp is arbitrary signed event time; ingestion never advances a frontier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdcHeader {
    pub source_lsn: u64,
    pub event_ts_ms: i64,
    pub z_weight: i64,
    pub partition_id: u32,
    pub schema_id: u16,
    pub flags: u16,
}
impl CdcHeader {
    pub const BYTES: usize = 32;
    /// Each field's bytes in the encoded header.
    #[cfg(test)]
    const LSN: Range<usize> = 0..8;
    #[cfg(test)]
    const EVENT_TS: Range<usize> = 8..16;
    #[cfg(test)]
    const WEIGHT: Range<usize> = 16..24;
    #[cfg(test)]
    const PARTITION: Range<usize> = 24..28;
    #[cfg(test)]
    const SCHEMA: Range<usize> = 28..30;
    #[cfg(test)]
    const FLAGS: Range<usize> = 30..32;
    pub fn encode(self) -> [u8; Self::BYTES] {
        crate::port::cdc_encode_header(
            self.source_lsn,
            self.event_ts_ms,
            self.z_weight,
            self.partition_id,
            self.schema_id,
            self.flags,
        )
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        crate::port::cdc_decode_header(bytes)
    }
    #[cfg(test)]
    pub(crate) fn encode_ref(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[Self::LSN].copy_from_slice(&self.source_lsn.to_le_bytes());
        out[Self::EVENT_TS].copy_from_slice(&self.event_ts_ms.to_le_bytes());
        out[Self::WEIGHT].copy_from_slice(&self.z_weight.to_le_bytes());
        out[Self::PARTITION].copy_from_slice(&self.partition_id.to_le_bytes());
        out[Self::SCHEMA].copy_from_slice(&self.schema_id.to_le_bytes());
        out[Self::FLAGS].copy_from_slice(&self.flags.to_le_bytes());
        out
    }
    #[cfg(test)]
    pub(crate) fn decode_ref(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != Self::BYTES {
            return Err(Error::Cdc("header length"));
        }
        Ok(Self {
            source_lsn: u64::from_le_bytes(
                bytes[Self::LSN]
                    .try_into()
                    .map_err(|_| Error::Cdc("header"))?,
            ),
            event_ts_ms: i64::from_le_bytes(
                bytes[Self::EVENT_TS]
                    .try_into()
                    .map_err(|_| Error::Cdc("header"))?,
            ),
            z_weight: i64::from_le_bytes(
                bytes[Self::WEIGHT]
                    .try_into()
                    .map_err(|_| Error::Cdc("header"))?,
            ),
            partition_id: u32::from_le_bytes(
                bytes[Self::PARTITION]
                    .try_into()
                    .map_err(|_| Error::Cdc("header"))?,
            ),
            schema_id: u16::from_le_bytes(
                bytes[Self::SCHEMA]
                    .try_into()
                    .map_err(|_| Error::Cdc("header"))?,
            ),
            flags: u16::from_le_bytes(
                bytes[Self::FLAGS]
                    .try_into()
                    .map_err(|_| Error::Cdc("header"))?,
            ),
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightPolicy {
    Unit,
    NonZero,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceBinding {
    pub partition_id: u32,
    pub schema_id: u16,
    pub input: usize,
    pub first_lsn: u64,
    pub weights: WeightPolicy,
}
/// Restricted offset policy: LSNs are consecutive integer record numbers, not
/// arbitrary byte offsets or compacted-source cursors. Partition IDs are unique,
/// sorted in canonical order; one fixed schema per partition. Several partitions
/// can feed the same circuit input. Every record has a 32-byte header followed by
/// exactly input_width * 8 signed LE row bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CdcPolicy {
    pub bindings: Vec<SourceBinding>,
    pub max_batch_bytes: usize,
    pub max_records: usize,
}
impl CdcPolicy {
    pub(super) fn validate(&self, circuit: &Circuit) -> Result<(), Error> {
        let binding_inputs: Vec<u64> = self.bindings.iter().map(|b| b.input as u64).collect();
        let binding_partitions: Vec<u64> = self
            .bindings
            .iter()
            .map(|b| u64::from(b.partition_id))
            .collect();
        crate::port::cdc_validate_policy(
            self.max_records,
            self.max_batch_bytes,
            circuit.limits.max_input_entries,
            circuit.inputs.len(),
            &binding_inputs,
            &binding_partitions,
            MAX_BINDINGS,
            MAX_BATCH_RECORDS,
            MAX_BATCH_BYTES,
        )
    }

    #[cfg(test)]
    fn validate_ref(&self, circuit: &Circuit) -> Result<(), Error> {
        if self.bindings.is_empty()
            || self.bindings.len() > MAX_BINDINGS
            || self.max_records == 0
            || self.max_records > MAX_BATCH_RECORDS
            || self.max_records > circuit.limits.max_input_entries
            || self.max_batch_bytes == 0
            || self.max_batch_bytes > MAX_BATCH_BYTES
        {
            return Err(Error::Limit("CDC policy"));
        }
        let mut previous = None;
        for binding in &self.bindings {
            if binding.input >= circuit.inputs.len() {
                return Err(Error::Schema);
            }
            if previous.is_some_and(|p| p >= binding.partition_id) {
                return Err(Error::Cdc("partition order"));
            }
            previous = Some(binding.partition_id);
        }
        Ok(())
    }
    pub(crate) fn binding(&self, header: CdcHeader) -> Result<usize, Error> {
        let i = self
            .bindings
            .binary_search_by_key(&header.partition_id, |b| b.partition_id)
            .map_err(|_| Error::Cdc("partition"))?;
        let binding = &self.bindings[i];
        if header.schema_id != binding.schema_id {
            return Err(Error::Cdc("schema"));
        }
        if header.flags != 0 {
            return Err(Error::Cdc("reserved flags"));
        }
        if header.z_weight == 0
            || (binding.weights == WeightPolicy::Unit && ![-1, 1].contains(&header.z_weight))
        {
            return Err(Error::Cdc("weight"));
        }
        Ok(i)
    }
}
#[derive(Debug)]
pub(super) struct SourceState {
    pub(super) policy: CdcPolicy,
    /// Next required LSN. No record at MAX is accepted: its successor must fit.
    pub(super) next: Vec<u64>,
}
#[derive(Debug)]
pub struct Ingested {
    pub delta: ZSet,
    pub records: usize,
    pub max_event_ts_ms: i64,
}
impl Executor {
    /// Bind once before the first tick. Raw ticks are disabled in source mode.
    pub fn bind_sources(&mut self, policy: &CdcPolicy) -> Result<(), Error> {
        if self.ticks != 0 || self.source.is_some() {
            return Err(Error::SourceMode);
        }
        policy.validate(&self.circuit)?;
        self.source = Some(SourceState {
            policy: policy.clone(),
            next: policy.bindings.iter().map(|b| b.first_lsn).collect(),
        });
        Ok(())
    }
    pub fn next_source_lsn(&self, partition_id: u32) -> Option<u64> {
        let source = self.source.as_ref()?;
        let i = source
            .policy
            .bindings
            .binary_search_by_key(&partition_id, |b| b.partition_id)
            .ok()?;
        Some(source.next[i])
    }
    /// Encode a policy/schema-valid record. Future LSNs can be prepared; exact
    /// consecutive ordering is checked transactionally by ingest_cdc.
    pub fn encode_cdc_record(&self, header: CdcHeader, row: &[i64]) -> Result<Vec<u8>, Error> {
        let source = self.source.as_ref().ok_or(Error::SourceMode)?;
        let i = source.policy.binding(header)?;
        let width = self.circuit.inputs[source.policy.bindings[i].input];
        if row.len() != width {
            return Err(Error::Schema);
        }
        header.source_lsn.checked_add(1).ok_or(Error::Overflow)?;
        let size = width
            .checked_mul(CELL_BYTES)
            .and_then(|n| n.checked_add(CdcHeader::BYTES))
            .ok_or(Error::Overflow)?;
        if size > source.policy.max_batch_bytes {
            return Err(Error::Limit("CDC bytes"));
        }
        let mut bytes = Vec::with_capacity(size);
        bytes.extend_from_slice(&header.encode());
        for value in row {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        Ok(bytes)
    }
    /// Decode the entire borrowed batch, then run a real differentiated tick.
    /// Only after success are source offsets published alongside all integrals.
    /// Empty batches, duplicate/gapped/reordered LSNs and unknown flags fail.
    pub fn ingest_cdc(&mut self, bytes: &[u8]) -> Result<Ingested, Error> {
        let source = self.source.as_ref().ok_or(Error::SourceMode)?;
        if bytes.is_empty() {
            return Err(Error::Cdc("empty batch"));
        }
        if bytes.len() > source.policy.max_batch_bytes {
            return Err(Error::Limit("CDC bytes"));
        }
        let mut next = source.next.clone();
        let mut acc = Accumulator::new(&self.circuit.inputs, self.circuit.limits)?;
        let mut budget = Budget::new(self.circuit.limits);
        // The record loop runs in Vesper (vesper/src/cdc.ves), in this
        // module's order of charges and checks.
        let (records, max_ts) = crate::port::cdc_ingest(
            &mut acc,
            bytes,
            &source.policy,
            &self.circuit.inputs,
            &mut next,
            &mut budget,
        )?;
        let deltas = acc.finish()?;
        let delta = self.tick_inner(&TickInput { deltas })?;
        // No fallible operations after tick commits.
        self.source.as_mut().expect("validated bound source").next = next;
        Ok(Ingested {
            delta,
            records,
            max_event_ts_ms: max_ts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CircuitBuilder, Limits, WeightPolicy};

    #[test]
    fn cdc_policy_validate_matches_reference() {
        let mut builder = CircuitBuilder::new(Limits::default()).expect("valid limits");
        let a = builder.input(1).expect("valid input");
        let circuit = builder.finish(a).expect("valid circuit");
        let base = SourceBinding {
            partition_id: 1,
            schema_id: 1,
            input: 0,
            first_lsn: 0,
            weights: WeightPolicy::Unit,
        };
        let policies = [
            CdcPolicy {
                bindings: vec![],
                max_batch_bytes: 1024,
                max_records: 8,
            },
            CdcPolicy {
                bindings: vec![base.clone()],
                max_batch_bytes: 0,
                max_records: 8,
            },
            CdcPolicy {
                bindings: vec![base.clone()],
                max_batch_bytes: 1024,
                max_records: 0,
            },
            CdcPolicy {
                bindings: vec![SourceBinding {
                    input: 1,
                    ..base.clone()
                }],
                max_batch_bytes: 1024,
                max_records: 8,
            },
            CdcPolicy {
                bindings: vec![
                    base.clone(),
                    SourceBinding {
                        partition_id: 1,
                        ..base.clone()
                    },
                ],
                max_batch_bytes: 1024,
                max_records: 8,
            },
            CdcPolicy {
                bindings: vec![
                    base,
                    SourceBinding {
                        partition_id: 2,
                        schema_id: 1,
                        input: 0,
                        first_lsn: 10,
                        weights: WeightPolicy::NonZero,
                    },
                ],
                max_batch_bytes: 1024,
                max_records: 8,
            },
        ];
        for policy in &policies {
            assert_eq!(policy.validate(&circuit), policy.validate_ref(&circuit));
        }
    }

    #[test]
    fn cdc_header_matches_reference() {
        for header in [
            CdcHeader {
                source_lsn: 0,
                event_ts_ms: 0,
                z_weight: 0,
                partition_id: 0,
                schema_id: 0,
                flags: 0,
            },
            CdcHeader {
                source_lsn: u64::MAX,
                event_ts_ms: i64::MIN,
                z_weight: i64::MAX,
                partition_id: u32::MAX,
                schema_id: u16::MAX,
                flags: 0x1234,
            },
        ] {
            let bytes = header.encode();
            assert_eq!(bytes, header.encode_ref());
            assert_eq!(CdcHeader::decode(&bytes), CdcHeader::decode_ref(&bytes));
        }
        assert_eq!(CdcHeader::decode(&[0; 31]), CdcHeader::decode_ref(&[0; 31]));
        assert_eq!(CdcHeader::decode(&[0; 33]), CdcHeader::decode_ref(&[0; 33]));
    }
}

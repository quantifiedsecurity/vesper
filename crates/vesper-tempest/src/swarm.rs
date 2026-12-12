use crate::binding::{self, Observation, repr};
use crate::transport::{Request, Snapshot, Startup, Worker};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::path::Path;
use vesper_chorus::raft::{Checker, Entry, QuorumRule};
use vesper_chorus::simnet::SplitMix;

pub(crate) const NODE_COUNTS: [u32; 3] = [3, 5, 7];
const MAX_APPENDS_PER_PHASE: u64 = 3;
/// Consecutive seeds sweep all byte positions in the fault window.
pub const MAX_PREFIX_BYTES: u64 = 64;
const ROUND_NS: u64 = 50_000;
const SECOND_CRASH_DELAY_NS: u64 = 1_000_000;

// Each Vesper library has a process-wide allocation counter. Keep concurrent
// in-process callers from racing those counters. Workers have separate heaps.
static COORDINATOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Recovery {
    pub node: u32,
    pub torn_bytes: u32,
    pub reused_wal: bool,
    pub cut_ns: u64,
    pub reopened_ns: u64,
    pub recovered_prefix: Vec<u64>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Epoch {
    pub previous_leader: u32,
    pub new_leader: u32,
    pub recoveries: Vec<Recovery>,
    pub quorum_lost: bool,
    pub elected_ns: u64,
    pub quiesced_ns: u64,
    pub committed_len: usize,
}

/// Logical times and seeded choices are independent of process IDs, OS
/// scheduling, temporary paths and ephemeral TCP ports.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Report {
    pub seed: u64,
    pub nodes: u32,
    pub epochs: Vec<Epoch>,
    pub blocked_rpcs: u64,
    pub checks: u64,
    pub committed: Vec<u64>,
    pub final_reads: Vec<Vec<u64>>,
    /// Tempest invoke and outcome records in time order, paired by op index.
    #[serde(skip)]
    pub wire_history: Vec<u8>,
}

/// One isolation and WAL cut. Tempest schedules relative to the start of
/// the fault cycle. Two staggered cycles can be active at the same time.
struct Fault {
    plan: binding::Plan,
    links: Vec<bool>,
}

struct Outage {
    before: Snapshot,
    startup: Startup,
}

impl Fault {
    fn new(nodes: u32, victim: u32, seed: u64, base: u64) -> Result<Self> {
        let mut links = Vec::new();
        let tear = (1 + seed % MAX_PREFIX_BYTES) as u32;
        let mut plan = binding::plan(nodes, victim, tear, &mut links).to_value();
        ensure!(
            links.len() == (nodes * nodes) as usize
                && plan.victim == victim
                && plan.torn == tear
                && plan.start < plan.heal
                && plan.heal < plan.quiesced,
            "invalid Tempest plan {plan:?}"
        );
        plan.start += base;
        plan.heal += base;
        plan.quiesced += base;
        Ok(Self { plan, links })
    }
}

#[derive(Default)]
struct History {
    ops: Vec<repr::Observation>,
    values: Vec<u64>,
}

impl History {
    fn append(&mut self, process: u32, invoke: u64, finish: u64, value: u64) {
        self.ops.push(repr::Observation::from_value(&Observation {
            process,
            invoke,
            finish,
            read: false,
            interrupted_at: 0,
            value_or_start: value,
            count: 0,
        }));
    }

    fn read(&mut self, process: u32, invoke: u64, finish: u64, values: &[u64]) {
        self.ops.push(repr::Observation::from_value(&Observation {
            process,
            invoke,
            finish,
            read: true,
            interrupted_at: 0,
            value_or_start: self.values.len() as u64,
            count: values.len() as u64,
        }));
        self.values.extend_from_slice(values);
    }

    fn wire_history(&self) -> Vec<u8> {
        let mut events = Vec::new();
        for (index, op) in self.ops.iter().enumerate() {
            // The client stopped at the crash. Only Elle sees the longer
            // interval ending when the new leader observed the append.
            let outcome = if op.interrupted_at == 0 {
                op.finish
            } else {
                op.interrupted_at
            };
            events.push((op.invoke, index, false));
            events.push((outcome, index, true));
        }
        events.sort_unstable();
        let mut bytes = Vec::new();
        for (_, index, outcome) in events {
            binding::wire_event(&self.ops[index], index as u64, outcome, &mut bytes);
        }
        bytes
    }

    fn verify(&self) -> Result<()> {
        ensure!(
            binding::consistent(&self.ops, &self.values),
            "Elle rejected history {:?}, read buffer {:?}",
            self.ops,
            self.values
        );
        Ok(())
    }
}

struct Swarm<'a> {
    exe: &'a Path,
    root: &'a Path,
    workers: Vec<Worker>,
    checker: Checker,
    history: History,
    now: u64,
    term: u64,
    nodes: u32,
    client_base: u32,
    blocked: u64,
    links: Option<Vec<bool>>,
    committed: Vec<u64>,
}

impl Swarm<'_> {
    fn node(&mut self, id: u32) -> &mut Worker {
        &mut self.workers[id as usize]
    }

    fn deliver(&mut self, src: u32, dst: u32) -> bool {
        let allowed = self
            .links
            .as_ref()
            .is_none_or(|links| links[(src * self.nodes + dst) as usize]);
        if !allowed {
            self.blocked += 1;
        }
        allowed
    }

    fn elect(&mut self, candidate: u32, offset: i64) -> Result<bool> {
        self.term += 1;
        let term = self.term;
        let frame: Vec<u8> = self.node(candidate).call(Request::Campaign(term))?;
        let mut votes = 1;
        for peer in 0..self.nodes {
            if peer != candidate && self.deliver(candidate, peer) {
                let (voted_term, granted): (u64, bool) =
                    self.node(peer).call(Request::Vote(frame.clone()))?;
                if self.deliver(peer, candidate) {
                    ensure!(voted_term == term, "unexpected vote term {voted_term}");
                    votes += u64::from(granted);
                }
            }
        }
        let now = self
            .now
            .checked_add_signed(offset)
            .context("local clock overflow")?;
        let won = self.node(candidate).call(Request::Elect { votes, now })?;
        if won {
            self.checker.leader_elected(self.now, term, candidate);
        }
        Ok(won)
    }

    // Relay the encoded frames unchanged. Only the leader interprets ACKs
    // and advances its match indices and commit index.
    fn round(&mut self, leader: u32) -> Result<usize> {
        self.now += ROUND_NS;
        let now = self.now;
        let mut committed = 0;
        for peer in 0..self.nodes {
            if peer == leader || !self.deliver(leader, peer) {
                continue;
            }
            let (last, batch): (u64, Vec<u8>) = self.node(leader).call(Request::Prepare(peer))?;
            let frame: Vec<u8> = self.node(peer).call(Request::Append(batch))?;
            if self.deliver(peer, leader) {
                committed = self.node(leader).call(Request::Acknowledge {
                    peer,
                    last,
                    now,
                    frame,
                })?;
            }
        }
        Ok(committed)
    }

    fn replicate(&mut self, leader: u32, value: u64) -> Result<()> {
        let index: usize = self.node(leader).call(Request::Propose(value))?;
        ensure!(
            index == self.committed.len() + 1,
            "unexpected proposal index {index}"
        );
        ensure!(
            self.round(leader)? == index,
            "proposal {index} did not reach a majority"
        );
        self.committed.push(value);
        Ok(())
    }

    fn write(&mut self, leader: u32, value: u64) -> Result<()> {
        let invoke = self.now;
        self.replicate(leader, value)?;
        let applied: usize = self.node(leader).call(Request::Apply)?;
        ensure!(
            applied == self.committed.len(),
            "leader acknowledged before application"
        );
        self.history
            .append(self.client_base + leader, invoke, self.now, value);
        self.now += 1;
        Ok(())
    }

    fn read(&mut self, node: u32) -> Result<Vec<u64>> {
        let snapshot: Snapshot = self.node(node).call(Request::Inspect)?;
        self.history.read(
            self.client_base + node,
            self.now,
            self.now + 1,
            &snapshot.values,
        );
        self.now += ROUND_NS;
        Ok(snapshot.values)
    }

    // Hold a real serializable Quarry transaction across another client's
    // quorum append. Both scans must return the same pre-append prefix.
    fn read_across_write(&mut self, leader: u32, reader: u32, value: u64) -> Result<()> {
        let invoke = self.now;
        let first: Vec<u64> = self.node(leader).call(Request::BeginRead)?;
        ensure!(first == self.committed, "stale initial snapshot");
        self.now += 1;
        self.write(leader, value)?;
        let second: Vec<u64> = self.node(leader).call(Request::FinishRead)?;
        ensure!(second == first, "snapshot changed across concurrent append");
        self.history
            .read(self.client_base + reader, invoke, self.now, &second);
        self.now += 1;
        Ok(())
    }

    // Keep the checker across elections and restarts. Its committed prefix
    // includes entries for which the client never received a response.
    fn inspect(&mut self) -> Result<bool> {
        let mut logs = Vec::new();
        let mut converged = true;
        for id in 0..self.nodes {
            let snapshot: Snapshot = self.node(id).call(Request::Inspect)?;
            let log: Vec<_> = snapshot
                .log
                .into_iter()
                .map(|(term, cmd)| Entry { term, cmd })
                .collect();
            ensure!(
                snapshot.values.len() <= snapshot.committed && snapshot.committed <= log.len(),
                "invalid commit or applied index on node {id}"
            );
            ensure!(
                self.committed.starts_with(&snapshot.values)
                    && log[..snapshot.committed]
                        .iter()
                        .map(|entry| entry.cmd)
                        .eq(self.committed.iter().take(snapshot.committed).copied()),
                "unexpected committed log or rows on node {id}"
            );
            self.checker
                .committed(self.now, id, &log, snapshot.committed as u64);
            converged &= snapshot.values == self.committed && log.len() == self.committed.len();
            logs.push(log);
        }
        let refs: Vec<_> = logs.iter().map(Vec::as_slice).collect();
        for i in 0..logs.len() {
            self.checker.logs_changed(self.now, i, &refs);
        }
        ensure!(
            self.checker.violation.is_none(),
            "Chorus violation: {:?}",
            self.checker.violation
        );
        Ok(converged)
    }

    fn settle(&mut self, leader: u32, deadline: u64) -> Result<()> {
        loop {
            ensure!(
                self.now + ROUND_NS <= deadline,
                "no convergence by {deadline}ns"
            );
            self.round(leader)?;
            for worker in &mut self.workers {
                worker.call::<usize>(Request::Apply)?;
            }
            if self.inspect()? {
                return Ok(());
            }
        }
    }
    fn cut(&mut self, fault: &Fault) -> Result<Outage> {
        let plan = &fault.plan;
        ensure!(self.now <= plan.start, "missed fault deadline");
        self.now = plan.start;
        // A link must be permitted by every active partition.
        if let Some(links) = &mut self.links {
            for (allowed, &next) in links.iter_mut().zip(&fault.links) {
                *allowed &= next;
            }
        } else {
            self.links = Some(fault.links.clone());
        }
        ensure!(
            !self.elect(plan.victim, plan.offset)?,
            "isolated node elected"
        );
        let snapshot: Snapshot = self.node(plan.victim).call(Request::Inspect)?;
        ensure!(
            snapshot.committed == self.committed.len()
                && snapshot.values.len() + 1 == snapshot.committed
                && self.committed.starts_with(&snapshot.values)
                && snapshot
                    .log
                    .iter()
                    .map(|&(_, cmd)| cmd)
                    .eq(self.committed.iter().copied()),
            "expected exactly one pending application on node {}",
            plan.victim
        );
        let startup = self.node(plan.victim).cut(plan.torn)?;
        Ok(Outage {
            before: snapshot,
            startup,
        })
    }

    fn reopen(&mut self, fault: &Fault, outage: &Outage) -> Result<Recovery> {
        let before = &outage.before;
        let plan = &fault.plan;
        ensure!(self.now <= plan.heal, "missed recovery deadline");
        self.now = plan.heal;
        let id = plan.victim;
        let dir = self.root.join(id.to_string());
        self.workers[id as usize] = Worker::start(self.exe, &dir, id, self.nodes, outage.startup)?;
        // Inspect before any catch-up traffic could conceal a lost term,
        // vote, log entry or already-acknowledged Quarry transaction.
        let after: Snapshot = self.node(id).call(Request::Inspect)?;
        ensure!(
            after.term == before.term
                && after.voted_for == before.voted_for
                && after.log == before.log
                && after.values == before.values
                && after.committed == after.values.len(),
            "wrong state on cold restart of node {id}: {after:?}"
        );
        Ok(Recovery {
            node: id,
            torn_bytes: plan.torn,
            reused_wal: outage.startup == Startup::Overwrite,
            cut_ns: plan.start,
            reopened_ns: self.now,
            recovered_prefix: after.values,
        })
    }

    fn epoch(
        &mut self,
        rng: &mut SplitMix,
        leader: u32,
        follower: Option<u32>,
        seed: u64,
    ) -> Result<Epoch> {
        let primary = Fault::new(self.nodes, leader, seed, self.now)?;
        let secondary = follower
            .map(|id| {
                Fault::new(
                    self.nodes,
                    id,
                    seed.wrapping_add(1),
                    self.now + SECOND_CRASH_DELAY_NS,
                )
            })
            .transpose()?;
        let eligible: Vec<_> = (0..self.nodes)
            .filter(|&id| id != leader && Some(id) != follower)
            .collect();
        let replacement = eligible[rng.range(0, (eligible.len() - 1) as u64) as usize];

        // In a directional majority ring grants cannot get back. Probe
        // this again after recovery, without resetting votes or terms.
        let mut ring = Vec::new();
        binding::majority_ring(self.nodes, &mut ring);
        ensure!(ring.len() == primary.links.len(), "missing majority ring");
        self.links = Some(ring);
        ensure!(!self.elect(leader, 0)?, "one-way votes elected a leader");
        self.links = None;
        ensure!(self.elect(leader, 0)?, "initial election failed");
        for _ in 0..rng.range(1, MAX_APPENDS_PER_PHASE) {
            self.write(leader, rng.next_u64())?;
        }
        self.read_across_write(leader, replacement, rng.next_u64())?;
        self.settle(leader, primary.plan.start)?;
        ensure!(
            self.read(leader)? == self.committed,
            "inconsistent leader read"
        );

        let pending = rng.next_u64();
        let invoked = self.now;
        self.replicate(leader, pending)?;
        // Advertise the new commit index before interrupting a follower's
        // application of the same entry in the overlapping schedule.
        if secondary.is_some() {
            self.round(leader)?;
        }
        self.inspect()?;
        let primary_state = self.cut(&primary)?;
        let interrupted = self.history.ops.len();
        self.history
            .append(self.client_base + leader, invoked, self.now, pending);
        self.history.ops[interrupted].interrupted_at = self.now;
        let second_cut = if let Some(fault) = &secondary {
            Some((fault, self.cut(fault)?))
        } else {
            None
        };

        let down = 1 + u32::from(second_cut.is_some());
        let quorum_lost = self.nodes - down < QuorumRule::Majority.size(self.nodes);
        let mut recoveries = Vec::new();
        if quorum_lost {
            ensure!(!self.elect(replacement, 0)?, "minority elected a leader");
            // The first restart restores a majority. Keep the second
            // process down and its links blocked through failover.
            recoveries.push(self.reopen(&primary, &primary_state)?);
            self.links = secondary.as_ref().map(|f| f.links.clone());
        }
        ensure!(
            self.elect(replacement, 0)?,
            "surviving majority failed to elect"
        );
        let elected_ns = self.now;
        for _ in 0..rng.range(1, MAX_APPENDS_PER_PHASE) {
            self.write(replacement, rng.next_u64())?;
        }
        let observed = self.read(replacement)?;
        ensure!(
            observed == self.committed,
            "lost a quorum write after failover: {observed:?}"
        );
        // Resolve only after a different client observes the value. The
        // wire history keeps the indeterminate response and retires its client.
        self.history.ops[interrupted].finish = self.now;
        if !quorum_lost {
            recoveries.push(self.reopen(&primary, &primary_state)?);
        }
        let mut quiesced_ns = primary.plan.quiesced;
        if let Some((fault, state)) = second_cut {
            recoveries.push(self.reopen(fault, &state)?);
            quiesced_ns = fault.plan.quiesced;
        }
        self.links = None;
        self.settle(replacement, quiesced_ns)?;
        self.now = quiesced_ns;
        self.client_base += self.nodes;
        self.history.ops.sort_by_key(|op| op.invoke);
        self.history.verify()?;
        Ok(Epoch {
            previous_leader: leader,
            new_leader: replacement,
            recoveries,
            quorum_lost,
            elected_ns,
            quiesced_ns,
            committed_len: self.committed.len(),
        })
    }
}

/// Run three recovery epochs over the same durable stores, with fresh
/// client identities each time. The middle epoch also crashes the node
/// recovered in the first, while the new leader is down.
pub fn run(exe: &Path, nodes: u32, seed: u64) -> Result<Report> {
    ensure!(NODE_COUNTS.contains(&nodes), "expected 3, 5 or 7 nodes");
    let _guard = COORDINATOR
        .lock()
        .map_err(|_| anyhow::anyhow!("coordinator poisoned"))?;
    let initial_allocations = (
        binding::live_allocations(),
        vesper_chorus::port_live_allocations(),
    );
    let mut rng = SplitMix(seed);
    let initial = rng.range(0, u64::from(nodes - 1)) as u32;
    let root = tempfile::tempdir()?;
    let mut swarm = Swarm {
        exe,
        root: root.path(),
        workers: (0..nodes)
            .map(|id| {
                Worker::start(
                    exe,
                    &root.path().join(id.to_string()),
                    id,
                    nodes,
                    Startup::Fresh,
                )
            })
            .collect::<Result<_>>()?,
        checker: Checker::default(),
        history: History::default(),
        now: 0,
        term: 0,
        nodes,
        client_base: 0,
        blocked: 0,
        links: None,
        committed: Vec::new(),
    };
    let first = swarm
        .epoch(&mut rng, initial, None, seed)
        .context("first failover")?;
    let overlap = swarm
        .epoch(
            &mut rng,
            first.new_leader,
            Some(initial),
            seed.wrapping_add(1),
        )
        .context("overlapping failures")?;
    let last_seed = rng.next_u64();
    let last = swarm
        .epoch(&mut rng, overlap.new_leader, None, last_seed)
        .context("post-recovery failover")?;
    let mut final_reads = Vec::new();
    for id in 0..nodes {
        final_reads.push(swarm.read(id)?);
    }
    swarm.history.verify()?;
    let wire_history = swarm.history.wire_history();
    ensure!(
        final_reads.iter().all(|v| *v == swarm.committed),
        "replicas disagree"
    );
    for worker in &mut swarm.workers {
        worker.shutdown()?;
    }
    let report = Report {
        seed,
        nodes,
        epochs: vec![first, overlap, last],
        blocked_rpcs: swarm.blocked,
        checks: swarm.checker.checks,
        committed: swarm.committed,
        final_reads,
        wire_history,
    };
    drop(swarm.checker);
    drop(swarm.workers);
    root.close()?;
    ensure!(
        (
            binding::live_allocations(),
            vesper_chorus::port_live_allocations()
        ) == initial_allocations,
        "leaked coordinator allocations"
    );
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elle_checks_the_values_and_real_time_of_observed_reads() {
        for (values, valid) in [
            (&[7, 9][..], true),
            (&[7][..], false),
            (&[9, 7][..], false),
            (&[7, 9, 11][..], false),
            (&[7, 9, 9][..], false),
        ] {
            let mut history = History::default();
            history.append(0, 1, 2, 7);
            history.append(1, 3, 4, 9);
            history.read(2, 5, 6, values);
            assert_eq!(history.verify().is_ok(), valid, "{values:?}");
        }
    }
}

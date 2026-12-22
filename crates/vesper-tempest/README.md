# Tempest live swarm

Run from the repository root with a node count of 3, 5 or 7 and a decimal
`u64` seed. The default is five replicas and seed 1. Seeds 0 through 63
exercise every WAL prefix length in the fault window.

```text
cargo +1.100.0 run -p vesper-tempest -- 5 1
cargo +1.100.0 run -p vesper-tempest -- 3 42 history.bin
```

Each replica is a separate process with its own Chorus `DurableLog<FsDisk>`
and a Quarry store backed by `FsDevice` through a WAL fault injector. The coordinator
relays Chorus RequestVote, AppendEntries and reply frames over loopback TCP.
It controls delivery order and logical time. Only the Vesper Chorus replica
engine decides votes, log changes and quorum commits. Each process syncs
its Raft state before replying. A client acknowledgement also requires a
durable Quarry transaction. The worker calls the Vesper replica engine
through `vesper_chorus::replog::Replica`. The Tempest adapter imports
only the history checker, encoder and nemesis modules. This keeps the
Chorus source graph out of the Tempest package check and links one copy
of the replication engine.

## Vesper coordinator

`packages/vesper-tempest-coordinator` (`@vesper-test/tempest-coordinator`) is
the same coordinator written in Vesper: process spawn, loopback TCP with
4-byte length-prefixed JSON frames, the epoch schedule, the Raft checker and
the Elle check. It takes the replica executable as its first argument: the
`--replica` mode of this crate's binary or the Vesper replica below.

```text
vesper build packages/vesper-tempest-coordinator -o vesper-tempest-coordinator
vesper-tempest-coordinator target/debug/vesper-tempest 5 1 history.bin
```

`tests/vesper_swarm.rs` runs both coordinators over the same replicas for all
three cluster sizes and seeds 0 through 63 and `u64::MAX`, and requires equal
reports and byte-equal histories.

## Vesper replica

`packages/vesper-tempest-replica` (`@vesper-test/tempest-replica`) is the
replica process in Vesper: it connects to the coordinator, opens the Chorus
`DurableLog` and the Quarry store, recovers the applied prefix from the Quarry
rows and serves every request of the coordinator with the same JSON replies as
the Rust replica. `CutWal` cuts the next write of the Quarry log short
(`arm_wal_cut` of `@vesper/quarry-device`) and ends the process with the exit
code the coordinator reads.

`tests/vesper_replica_worker.rs` drives a cluster of three workers of each
kind with the same generated requests, cut writes and restarts and requires
equal replies, equal starts and equal exits. `tests/vesper_swarm.rs` also runs
the Vesper coordinator over Vesper replicas and requires the report and history
of the Rust coordinator over Rust replicas.

## Recovery schedule

Each run drives three epochs against the same directories, Raft checker
and initially empty list. The first and last epochs crash the current
leader. The middle epoch crashes the leader and then crashes the node
recovered in the first epoch while that leader is still down.

1. Probe a directional majority ring. Peers receive vote requests, but
   their replies cannot get back. Heal, elect a leader and append to
   the list. Keep a serializable Quarry read open on
   the leader while another client completes a quorum append. Scan again
   in the same transaction and require the original snapshot.
2. Replicate one more append to a quorum. Apply the Tempest isolation
   topology, strobe the isolated candidate's logical election timestamp
   and verify that it cannot win. While applying the committed append,
   write and sync a seeded 1–64 byte prefix of the Quarry WAL batch and
   exit the process before the client gets a reply.
3. During the overlap, interrupt the second replica while it applies
   the same entry. With three nodes, require the lone survivor's election
   to fail and restart the first victim to restore a quorum. With five
   or seven nodes, require the remaining majority to elect a new leader
   and commit writes before either victim returns.
4. Read the list from the replacement leader. Only after that read
   confirms the interrupted append does Elle count it as committed.
   Its original wire outcome stays indeterminate and its logical client
   retires permanently.
5. On each restart, inspect both stores before catch-up. Require the
   exact previous term, vote, log and applied rows. Quarry can reuse an
   old WAL region. The injector records whether stale bytes remained
   after the short write. Only in that case can an invalid frame count
   as evidence of the cut.
6. Heal, require convergence by the virtual deadline and check the
   cumulative history with Elle. After the last epoch read every replica
   with fresh clients. Check for leaked transactions, locks, pins and
   Vesper allocations, reap the workers and remove their directories.

## Replay and scope

The JSON report lists the leaders, down intervals, recovered prefixes and
commit counts per epoch, then the committed values and final reads.
Reuse the node count and seed to reproduce the schedule. The optional
third argument creates a new binary file of 40-byte little-endian
`@vesper-test/tempest::history` records. Pair events by operation index
since invocations and responses can overlap. Append payloads contain the value
and successful read payloads contain the length. The Elle checker consumes
the full observed lists. The harness fails on divergence, a rejected
history, an unexpected process exit or a transport error.

The workload is bounded and coordinator-driven. It tests real files and
process restarts with an injected short write. Hardware power loss,
external Maelstrom transport and autonomous Raft timers are outside this
harness. The Lean proofs concern the symmetry, graph and page-cache
models in Chapter 25. They assume the relevant symmetry and edge-order
laws and make no claim about the compiled implementations.

The integration suite sweeps all 64 prefix lengths on all three cluster
sizes and compares the report and binary history across replays for each
size. The standalone Lean model uses `#guard_msgs` to require axiom-free
proofs in the repository's Lean CI task.

```text
vesper check crates/vesper-tempest/vesper
aspect crate tempest check
vesper test packages/vesper-tempest
lean lean/TempestConsistency.lean
```

# Tempest live swarm

`@vesper-test/tempest-coordinator` runs a replicated append-only list on real
processes and checks what its clients saw. Each replica is a
`packages/vesper-tempest-replica` process with its own Chorus `DurableLog` and
Quarry store. The coordinator relays Chorus RequestVote, AppendEntries and
reply frames over loopback TCP as 4-byte length-prefixed JSON, and controls
delivery order and logical time. Each replica syncs its Raft state before
replying, and a client acknowledgement also requires a durable Quarry
transaction. It runs on Linux.

```text
vesper build packages/vesper-tempest-coordinator -o vesper-tempest-coordinator
vesper build packages/vesper-tempest-replica -o vesper-tempest-replica
./vesper-tempest-coordinator ./vesper-tempest-replica 5 1 history.bin
```

The arguments are the replica executable as an absolute path, a node count of
3, 5 or 7, a decimal `u64` seed and an optional file for the binary history.
Seeds 0 through 63 exercise every WAL prefix length in the fault window.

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

`tests/cli/tempest` replays the recorded report and history of every cluster
size for seeds 0 through 63 and `u64::MAX`.

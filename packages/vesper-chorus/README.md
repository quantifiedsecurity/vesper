# vesper-chorus

`@vesper/chorus` implements [manuscript §37](../../docs/manuscript/README.md)
(Vesper Chorus): choreographies, endpoint projection, linear session channels,
a Raft-style replicated log and a software RDMA lease model.

## Choreography front end

`choreography::parsed` reads a textual global protocol: roles, messages
`A -> B: Label(T);`, choices `A -> B { L(T) { .. } .. }`, local actions
`A: act;`, `rec X { .. }`, `continue X;` and `end;`. It checks well-formedness:
declared roles, no self-messages, unique labels, bound and guarded recursion,
no unused roles, and size and depth limits.

`choreography::role_projection` performs endpoint projection with full branch
merging. A role that is not told about a choice must behave identically in
every branch, or merge receptions from one peer into a labelled `Offer`. An
unmergeable choreography is rejected with the role, the choice, the branch path
and the two conflicting behaviours.

`choreography::explore_parsed` runs all projections together under
asynchronous FIFO semantics and reports deadlocks, unexpected messages and
orphans within a state budget. The module `display` writes the text of errors
and local types.

## Sessions

The module `typed` holds linear typed sessions. A protocol is a value whose
type is built from `Send`, `Recv`, `Select`, `Offer`, `Broadcast`, `Gather`,
`Act`, `Rec`, `Var`, `Outer` and `End`. Every operation consumes the
`Session` and returns it at the next state, so an operation the protocol does
not allow has no method to call, and a consumed state cannot be used again.

`typed::bind` checks that the protocol is the choreography's projection for
the role. A monitor checks every frame on both sides, so a peer that does not
use these types is refused at the receiving boundary. `RawSession` is the
monitored session without a protocol type. The auditor in the module
`session` counts opened, closed, faulted and leaked sessions.

A transport implements `typed::Transport`. `MemoryNet` holds frames in
memory, and `SimNetCore` (module `simnet`) is a simulated network with
reordering and duplication.

## Replicated log

The module `replica` is one node's replicated-log endpoint for a transport the
caller supplies. It campaigns, votes, counts an election, proposes, prepares a
batch for a peer, applies a batch and processes the reply, all on encoded
frames. The caller persists each changed term, vote or log before it releases
the reply. The modules `raft`, `wire` and `replog` hold the Raft state
machine, wire codecs, quorum rules and invariant checker.

## RDMA lease model

The module `rdma` models memory region registration and write leases on a
software NIC. A source buffer stays immutable until the completion of the
write that borrows it. A region and a lease are `linear`, so giving one up
takes an explicit call.

## Related packages

- [`@vesper/chorus-sim`](../vesper-chorus-sim) (Linux only) runs a Raft
  cluster of simulated nodes under SimPulse, with seeded partitions, loss,
  reordering, duplication, clock skew, crash and restart, snapshots and
  membership change. It also runs role programs over the simulated network.
- [`@vesper/chorus-durable`](../vesper-chorus-durable) keeps a Raft server's
  term, vote, snapshot and log in files, over a real directory or a simulated
  disk that loses unsynced data and tears writes.
- [`@vesper/chorus-warp`](../vesper-chorus-warp/README.md) carries monitored
  session frames and the replicated log over Warp QUIC with mutual TLS.

## Tests

| Replay | Covers |
| --- | --- |
| `tests/executable/chorus-display` | parsing, projection, exploration and error text |
| `tests/executable/chorus-session` | typed sessions over `MemoryNet` and the simulated network |
| `tests/cli/chorus-typestate` | programs that use a session wrongly are refused by `vesper check` |
| `tests/executable/chorus-replica` | the replicated-log endpoint |
| `tests/executable/chorus-quorum` | the quorum rule against the majority table of the Lean model |
| `tests/executable/chorus-rdma` | the RDMA lease model |
| `tests/executable/chorus-sim-1` to `chorus-sim-4` | the simulation drivers and the durable log |
| `tests/executable/chorus-warp` | the Warp transport |

`aspect ci check-chorus-lean-models` checks the Lean models of quorums and
session duality. The proofs cover the models, not the Vesper packages.

## Limits

There is no `@choreography` macro and no Paxos. Warp runs on its software NIC,
and the RDMA model has no hardware behind it.

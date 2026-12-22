# vesper-chorus

Host library for [manuscript §37](../../docs/manuscript/README.md) (Vesper Chorus): choreographies, endpoint
projection, linear session channels, a Raft-style replication model under
SimPulse, and a software RDMA lease model.

The decisions are Vesper, in the `@vesper/chorus` package under
[`vesper/src`](vesper/src), which `build.rs` links into every build: the
choreography front end (parsing, well-formedness, endpoint projection with
merging, binary duality and the bounded asynchronous explorer), the SimNet
core, the session monitor and auditor, the Raft wire codecs, checker and
cluster, and the replicated-log core. The Rust in `src/` provides the public
API and typestate `Session` types, the `DurableLog` and `Disk` file glue, the
transports' trait glue. [`vesper/warp`](vesper/warp/README.md) holds
`@vesper/chorus-warp`, the Warp QUIC transport for Chorus sessions.

Vesper callers use the front end through `vesper/src/choreography.ves`
(parsing, projection and exploration over a parsed choreography) and
`vesper/src/display.ves` (the text of errors and local types).
[`tests/executable/chorus-display`](../../tests/executable/chorus-display)
replays the recorded answers for a corpus of valid and malformed sources.

- `parse_choreography` reads the textual global protocol (roles, messages
  `A -> B: Label(T);`, choices `A -> B { L(T) { .. } .. }`, local actions
  `A: act;`, `rec X { .. }`, `continue X;`, `end;`) and checks
  well-formedness (declared roles, no self-messages, unique labels, bound and
  guarded recursion, no unused roles, size and depth limits).
- `project` performs endpoint projection with full branch merging: a role
  not told about a choice must behave identically in every branch, or merge
  receptions from one peer into a labelled `Offer`. Unmergeable choreographies
  are rejected with the role, the choice, the branch path and the two
  conflicting behaviours. `check::explore` runs all projections together
  under asynchronous FIFO semantics and reports deadlocks, unexpected
  messages and orphans within a state budget.
- `session::Session<P>` is a typestate channel over `Send`, `Recv`, `Select`,
  `Offer`, `Act`, `Rec`/`Var` and `End`, plus n-ary choices
  (`SelectN`/`OfferN` over a `branches![..]` list: `select(&msg)` picks the
  branch by message type, and `offer()` returns a `Choice` matched with
  `split`) and fan-out/fan-in (`Broadcast`/`Gather` over a `roles![..]`
  list). `Session::bind` checks that the Rust protocol type equals the
  projection; every frame is checked again by a dynamic monitor on the
  receiving side. Transports: `MemoryNet` (threads), `simnet::SimNet`
  (SimPulse-scheduled delivery with reordering and duplication). The Warp
  QUIC transport is the Vesper package `@vesper/chorus-warp`.
- `@vesper/chorus-warp` joins simulated hosts pairwise with Vesper Warp QUIC
  connections on the software NIC over a seeded lossy link (loss,
  reordering, duplication, partitions). Each direction of a session is one
  unidirectional QUIC stream; closing sends FIN, dropping or faulting sends
  an abandon marker the peer sees as `PeerGone`, and malformed peer bytes
  are `NetFail::Malformed`. Every link is opened by Warp's TLS 1.3
  handshake with mutual authentication against a PKI with one certificate
  per host; key updates and connection close run under session traffic.
- `replog::Replica` is one replicated-log endpoint over the Vesper
  consensus kernel (Raft elections and the AppendEntries consistency
  rule). The host supplies the transport; `@vesper/chorus-warp`'s
  `replica::replicate` runs a cluster over Warp streams under loss and
  per-term partitions and checks that every log converges to the leader's.
- `raft::run_cluster` runs leader election and log replication on 5 or 7
  simulated nodes under SimPulse with seeded asymmetric partitions, loss,
  reordering, duplication, clock skew and crash/restart, checking election
  safety, log matching and committed-prefix agreement throughout. Optional
  depth: snapshots with InstallSnapshot (`snapshot_threshold`) and
  single-server membership change (`initial_members`,
  `membership_per_mille`), and durable servers (`durable`,
  `torn_crash_per_mille`) that persist through a `DurableLog` before they
  answer and recover from their simulated disks after crashes.
  `packages/vesper-chorus-sim` (`@vesper/chorus-sim`, Linux only) is the same
  cluster in Vesper (`run_cluster`, `replay_cluster`), and also runs role
  programs over the simulated network (`run_roles`);
  `tests/executable/chorus-sim-1` to `chorus-sim-4` check it, including
  against digests that the Rust drivers produce.
- `durable::DurableLog` keeps a Raft server's term, vote, snapshot and log
  in files (atomic replacement, CRC-32C log records, truncation in place,
  torn-tail recovery) on a `Disk`: `FsDisk` (real files) or `SimDisk`, a
  model that loses unsynced data, tears writes and fails between
  operations. `packages/vesper-chorus-durable` (`@vesper/chorus-durable`)
  is the same log over real files or a `SimDisk` in Vesper;
  `tests/vesper_durable.rs` runs generated scripts of operations, crashes
  and damaged files on both and requires equal results, states, counters
  and file bytes.
- `replog::Replica` is one node's replicated-log endpoint for a transport
  the caller supplies: it campaigns, votes, counts an election, proposes,
  prepares a batch for a peer, applies a batch and processes the reply, all
  on encoded frames. The module `replica` of `@vesper/chorus`
  (`vesper/src/replica.ves`) is the same endpoint in Vesper;
  `tests/vesper_replica.rs` runs generated scripts of operations, cut and
  damaged frames and rebuilds on three replicas of each and requires equal
  results, terms, votes, commit indexes and logs.
- `rdma::RdmaFabric` models region registration and `InFlightRdmaWrite`
  leases that keep the source buffer immutable until the completion. The
  module `rdma` of `@vesper/chorus` (`vesper/src/rdma.ves`) is the same model
  in Vesper, where a region and a lease are `linear`, so abandoning one takes
  an explicit call. `tests/executable/chorus-rdma` replays recorded answers
  of the Rust model against it.

```rust
use vesper_chorus::{parse_choreography, project};

let chor = parse_choreography(
    "roles C, S;
     C -> S: Req(u64);
     S -> C { Ok(u64) { } Busy() { C -> S: Retry(); } }",
)
.unwrap();
assert_eq!(
    project(&chor, "C").unwrap().render(&chor),
    "S!Req(u64); offer S { Busy(): S!Retry(); end, Ok(u64): end }"
);
```

Out-of-order use of a session does not compile:

```compile_fail
use vesper_chorus::session::{End, Send, Session};
use vesper_chorus::{role, unit_message};
role!(B = "B");
unit_message!(Ping = "Ping");
fn misuse(s: Session<Send<B, Ping, End>>) {
    let _ = s.recv(); // a `Send` state has no `recv`
}
```

Nor does reusing a consumed state:

```compile_fail
use vesper_chorus::session::{End, Send, Session};
use vesper_chorus::{role, unit_message};
role!(B = "B");
unit_message!(Ping = "Ping");
fn twice(s: Session<Send<B, Ping, End>>) {
    let _a = s.send(&Ping);
    let _b = s.send(&Ping); // `s` was moved by the first send
}
```

Limits: Rust ownership plus run-time auditing stands in for the Vesper
source typing of `Session[P]`; it is not an implementation of those rules.
There is no `@choreography` macro, no Paxos, no real network or kernel NIC
(Warp runs on its software NIC) and no real RDMA NIC.

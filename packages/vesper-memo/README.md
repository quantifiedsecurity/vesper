# @vesper/memo

Memo tables with salsa-style invalidation for incremental queries: inputs
whose setters start a new revision, derived queries memoized per (query,
input), deep verification of a memo's reads in order, re-execution, and early
cutoff (backdating) for queries whose values compare, but not for `no_eq`
ones.

What a query reads and returns comes from an oracle (`Oracle` in
`src/memo.ves`); a client puts its query functions there. `Db` holds the
tables (`db_new`, `input_new`, `input_set`, `fetch`), and `db_log` returns
the log of executed and validated queries. `memo_replay` in `src/lib.ves`
replays a recorded sequence of edits and returns that log.

No package depends on it; the Stage 2 gate builds it.

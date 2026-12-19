//! Chapter 7.2 end-to-end compiler conformance tests (§7.2 Vesper Pact:
//! Colorless Modal and Effect-Polymorphic Traits).
//!
//! Opaque-box CLI suite exercising `vesper check`, `vesper run`, and `vesper build`
//! across:
//! - Tier 1: Positive conformance across `copy`, `affine`, and `linear` items and
//!   accumulators, defaulted vs. explicit effect-row parameters (`r: eff = []`),
//!   multi-row effect unions (`eff [r1 | r2]`), higher-order effect-polymorphic
//!   reducers, and bounded associated-type projections (`S::Item`).
//! - Tier 2: Negative conformance with exact diagnostic codes (`E0601`, `E0606`,
//!   `E0608`, `E0402`).
//! - Tier 3: Native executable and `wasm32-wasip2` multi-backend compilation.

#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;

const DIAG_INVALID_ASSOC_CONSTRAINT: &str = "E0601";
const DIAG_ASSOC_MODE_VIOLATION: &str = "E0606";
const DIAG_CONFORMANCE_MISMATCH: &str = "E0608";
const DIAG_LINEAR_ACROSS_ABORT: &str = "E0402";

const EXPECTED_42: &str = "42";
const EXPECTED_42_EXIT: u64 = 42;
const WASM_TARGET: &str = "wasm32-wasip2";

const PURE_COPY_FOLD_PROGRAM: &str = r#"pub trait Source[r: eff = []] {
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

pub fn fold_source[S, T, Acc, r1: eff, r2: eff](
    inout src: S,
    sink init: Acc,
    f: fn(sink Acc, sink T) -> Acc eff [r2],
) -> Acc eff [r1 | r2]
where
    S: Source[r1, Item = T],
{
    let mut acc = init;
    loop {
        match src.next() {
            Option::Some(item) => { acc = f(sink acc, sink item); },
            Option::None => break acc,
        }
    }
}

copy struct RangeCounter {
    cur: u64,
    end: u64,
}

impl Source for RangeCounter {
    type Item = u64;

    fn next(inout self) -> Option[u64] {
        if self.cur < self.end {
            let v = self.cur;
            self.cur = v +% 1;
            Option::Some(v)
        } else {
            Option::None
        }
    }
}

fn add_step(sink acc: u64, sink x: u64) -> u64 {
    acc +% x
}

fn main() -> u64 {
    let mut src = RangeCounter { cur: 1, end: 7 };
    fold_source(inout src, 21, add_step)
}
"#;

const LINEAR_FOLD_PROGRAM: &str = r#"pub trait Source[r: eff = []] {
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

pub fn fold_source[S, T, Acc, r1: eff, r2: eff](
    inout src: S,
    sink init: Acc,
    f: fn(sink Acc, sink T) -> Acc eff [r2],
) -> Acc eff [r1 | r2]
where
    S: Source[r1, Item = T],
{
    let mut acc = init;
    loop {
        match src.next() {
            Option::Some(item) => { acc = f(sink acc, sink item); },
            Option::None => break acc,
        }
    }
}

linear struct Token {
    weight: u64,
}

linear struct Ledger {
    total: u64,
}

copy struct MintSource {
    remaining: u64,
}

impl Source for MintSource {
    type Item = Token;

    fn next(inout self) -> Option[Token] {
        if self.remaining == 0 {
            Option::None
        } else {
            let w = self.remaining *% 7;
            self.remaining = self.remaining -% 1;
            Option::Some(Token { weight: w })
        }
    }
}

fn settle(sink ledger: Ledger, sink tok: Token) -> Ledger {
    let Ledger { total } = ledger;
    let Token { weight } = tok;
    Ledger { total: total +% weight }
}

fn main() -> u64 {
    let mut mint = MintSource { remaining: 3 };
    let settled = fold_source(inout mint, sink Ledger { total: 0 }, settle);
    let Ledger { total } = settled;
    total
}
"#;

const EFFECTFUL_MULTIROW_FOLD_PROGRAM: &str = r#"effect Pull {
    fn next_delta() -> u64;
}

effect Metric {
    fn bonus() -> u64;
}

pub trait Source[r: eff = []] {
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

pub fn fold_source[S, T, Acc, r1: eff, r2: eff](
    inout src: S,
    sink init: Acc,
    f: fn(sink Acc, sink T) -> Acc eff [r2],
) -> Acc eff [r1 | r2]
where
    S: Source[r1, Item = T],
{
    let mut acc = init;
    loop {
        match src.next() {
            Option::Some(item) => { acc = f(sink acc, sink item); },
            Option::None => break acc,
        }
    }
}

copy struct EffectSource {
    steps: u64,
}

impl Source[[Pull]] for EffectSource {
    type Item = u64;

    fn next(inout self) -> Option[u64] eff [Pull] {
        if self.steps == 0 {
            Option::None
        } else {
            self.steps = self.steps -% 1;
            Option::Some(Pull::next_delta())
        }
    }
}

fn reducer_with_metric(sink acc: u64, sink item: u64) -> u64 eff [Metric] {
    acc +% item +% Metric::bonus()
}

fn main() -> u64 {
    let mut src = EffectSource { steps: 3 };
    handle Metric in {
        handle Pull in {
            fold_source(inout src, 0, reducer_with_metric)
        } with {
            return v => v,
            next_delta(k) => k(12),
        }
    } with {
        return sum => sum,
        bonus(k) => k(2),
    }
}
"#;

// ============================================================================
// Tier 1: Positive Conformance & Execution
// ============================================================================

#[test]
fn tier1_defaulted_effect_row_pure_copy_fold_runs() {
    assert_accepted("ch7_2_t1_pure_copy_fold", PURE_COPY_FOLD_PROGRAM);
    assert_run_prints(
        "ch7_2_t1_pure_copy_fold_run",
        PURE_COPY_FOLD_PROGRAM,
        EXPECTED_42,
    );
}

#[test]
fn tier1_linear_associated_item_and_linear_accumulator_fold_runs() {
    assert_accepted("ch7_2_t1_linear_fold", LINEAR_FOLD_PROGRAM);
    assert_run_prints("ch7_2_t1_linear_fold_run", LINEAR_FOLD_PROGRAM, EXPECTED_42);
}

#[test]
fn tier1_orthogonal_effect_rows_union_fold_runs() {
    assert_accepted("ch7_2_t1_effectful_fold", EFFECTFUL_MULTIROW_FOLD_PROGRAM);
    assert_run_prints(
        "ch7_2_t1_effectful_fold_run",
        EFFECTFUL_MULTIROW_FOLD_PROGRAM,
        EXPECTED_42,
    );
}

#[test]
fn tier1_affine_item_and_bounded_associated_projection_runs() {
    let source = r#"pub trait Source[r: eff = []] {
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

affine struct Packet {
    payload: u64,
}

copy struct SinglePacket {
    emitted: bool,
}

impl Source for SinglePacket {
    type Item = Packet;

    fn next(inout self) -> Option[Packet] {
        if self.emitted {
            Option::None
        } else {
            self.emitted = true;
            Option::Some(Packet { payload: 42 })
        }
    }
}

fn first_item[S, T, r: eff](inout src: S) -> Option[S::Item] eff [r]
where
    S: Source[r, Item = T],
{
    src.next()
}

fn main() -> u64 {
    let mut src = SinglePacket { emitted: false };
    match first_item(inout src) {
        Option::Some(pkt) => pkt.payload,
        Option::None => 0,
    }
}
"#;
    assert_accepted("ch7_2_t1_affine_projection", source);
    assert_run_prints("ch7_2_t1_affine_projection_run", source, EXPECTED_42);
}

// ============================================================================
// Tier 2: Negative Conformance (Exact Diagnostic Codes)
// ============================================================================

const PACT_AND_LINEARITY_REJECTIONS: &[Rejected] = &[
    Rejected {
        name: "unknown_assoc_type_in_bound",
        code: DIAG_INVALID_ASSOC_CONSTRAINT,
        needle: "",
        source: "pub trait Source[r: eff = []] { type Item: mod linear; fn next(inout self) -> Option[Self::Item] eff [r]; }\nfn bad[S](inout src: S) where S: Source[Missing = u64] {}\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "duplicate_assoc_type_equality_in_bound",
        code: DIAG_INVALID_ASSOC_CONSTRAINT,
        needle: "",
        source: "pub trait Source[r: eff = []] { type Item: mod linear; fn next(inout self) -> Option[Self::Item] eff [r]; }\nfn bad[S](inout src: S) where S: Source[Item = u64, Item = u64] {}\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "assoc_type_equality_on_impl_head",
        code: DIAG_INVALID_ASSOC_CONSTRAINT,
        needle: "",
        source: "pub trait Source[r: eff = []] { type Item: mod linear; fn next(inout self) -> Option[Self::Item] eff [r]; }\ncopy struct C {}\nimpl Source[Item = u64] for C { type Item = u64; fn next(inout self) -> Option[u64] { Option::None } }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "bound_assoc_violates_copy_modal_bound",
        code: DIAG_ASSOC_MODE_VIOLATION,
        needle: "",
        source: "pub trait CopySource[r: eff = []] { type Item: mod copy; fn next(inout self) -> Option[Self::Item] eff [r]; }\nlinear struct Token { id: u64 }\nfn bad[S](inout src: S) where S: CopySource[Item = Token] {}\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "impl_assoc_violates_copy_modal_bound",
        code: DIAG_ASSOC_MODE_VIOLATION,
        needle: "",
        source: "pub trait CopySource[r: eff = []] { type Item: mod copy; fn next(inout self) -> Option[Self::Item] eff [r]; }\nlinear struct Token { id: u64 }\ncopy struct BadSrc {}\nimpl CopySource for BadSrc { type Item = Token; fn next(inout self) -> Option[Token] { Option::None } }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "conformance_assoc_type_mismatch_at_call_site",
        code: DIAG_CONFORMANCE_MISMATCH,
        needle: "",
        source: "pub trait Source[r: eff = []] { type Item: mod linear; fn next(inout self) -> Option[Self::Item] eff [r]; }\ncopy struct BoolSrc {}\nimpl Source for BoolSrc { type Item = bool; fn next(inout self) -> Option[bool] { Option::None } }\nfn expect_u64[S](inout src: S) -> Option[u64] where S: Source[Item = u64] { src.next() }\nfn main() -> u64 { let mut s = BoolSrc {}; let _ = expect_u64(inout s); 0 }",
    },
    Rejected {
        name: "live_linear_obligation_across_open_multirow_effect_call",
        code: DIAG_LINEAR_ACROSS_ABORT,
        needle: "",
        source: "linear struct Guard { id: u64 }\nfn release(sink g: Guard) -> u64 { let Guard { id } = g; id }\nfn run_open[r1: eff, r2: eff](both: fn() eff [r1 | r2]) -> u64 eff [r1 | r2] { let g = Guard { id: 1 }; both(); release(sink g) }\nfn main() -> u64 { 0 }",
    },
];

#[test]
fn tier2_pact_modal_bound_equality_and_t_let_rejections() {
    assert_all_rejected(PACT_AND_LINEARITY_REJECTIONS);
}

// ============================================================================
// Tier 3: Native Executable & Wasm Multi-Backend Compilation
// ============================================================================

#[test]
fn tier3_chapter7_2_native_executables_exit_with_expected_answer() {
    assert_executable_exits(
        "ch7_2_t3_copy_exe",
        PURE_COPY_FOLD_PROGRAM,
        EXPECTED_42_EXIT,
    );
    assert_executable_exits("ch7_2_t3_linear_exe", LINEAR_FOLD_PROGRAM, EXPECTED_42_EXIT);
    assert_executable_exits(
        "ch7_2_t3_effect_exe",
        EFFECTFUL_MULTIROW_FOLD_PROGRAM,
        EXPECTED_42_EXIT,
    );
}

#[test]
fn tier1_manuscript_tiled_seq_and_tcp_frame_write_txn_matrix_runs() {
    let source = r#"effect Net {
    fn recv_frame() -> u64;
}

effect Cancel {
    fn check_cancelled() -> bool;
}

effect Storage {
    fn append_wal(frame_bytes: u64);
}

copy struct IoError {
    code: u64,
}

pub trait Source[r: eff = []] {
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

pub fn fold_source[S, T, Acc, r1: eff, r2: eff](
    inout src: S,
    sink init: Acc,
    f: fn(sink Acc, sink T) -> Acc eff [r2],
) -> Acc eff [r1 | r2]
where
    S: Source[r1, Item = T],
{
    let mut acc = init;
    loop {
        match src.next() {
            Option::Some(item) => { acc = f(sink acc, sink item); },
            Option::None => break acc,
        }
    }
}

tiled(4) copy struct TileSample {
    hot value: u64,
}

struct TiledSource {
    seq: TiledSeq[TileSample],
    idx: u64,
}

impl Source for TiledSource {
    type Item = u64;

    fn next(inout self) -> Option[u64] {
        if self.idx < self.seq.len() {
            let i = self.idx;
            self.idx = i +% 1;
            match self.seq.try_get(i) {
                Option::Some(row) => Option::Some(row.value),
                Option::None => Option::None,
            }
        } else {
            Option::None
        }
    }
}

linear struct TcpFrame {
    payload: u64,
}

linear struct WriteTxn {
    committed_bytes: u64,
}

copy struct TcpFrameSource {
    remaining: u64,
}

impl Source[[Net, Cancel]] for TcpFrameSource {
    type Item = TcpFrame;

    fn next(inout self) -> Option[TcpFrame] eff [Net, Cancel] {
        if Cancel::check_cancelled() || self.remaining == 0 {
            Option::None
        } else {
            self.remaining = self.remaining -% 1;
            Option::Some(TcpFrame { payload: Net::recv_frame() })
        }
    }
}

fn apply_frame_to_txn(sink txn: WriteTxn, sink frame: TcpFrame) -> WriteTxn eff [Storage, Fail[IoError]] {
    let WriteTxn { committed_bytes } = txn;
    let TcpFrame { payload } = frame;
    if payload == 0 {
        Fail::raise(IoError { code: 1 })
    } else {
        Storage::append_wal(payload);
        WriteTxn { committed_bytes: committed_bytes +% payload }
    }
}

fn sum_pure(sink a: u64, sink b: u64) -> u64 {
    a +% b
}

fn main() -> u64 {
    let mut tiles = TiledSeq[TileSample]::new();
    tiles.push(TileSample { value: 10 });
    tiles.push(TileSample { value: 12 });
    let mut tile_src = TiledSource { seq: tiles, idx: 0 };
    let pure_sum = fold_source(inout tile_src, 0, sum_pure);

    let mut tcp = TcpFrameSource { remaining: 2 };
    let net_sum = handle Storage in {
        handle Cancel in {
            handle Net in {
                handle Fail[IoError] in {
                    let txn = fold_source(inout tcp, sink WriteTxn { committed_bytes: 0 }, apply_frame_to_txn);
                    let WriteTxn { committed_bytes } = txn;
                    committed_bytes
                } with {
                    return ok => ok,
                    raise(_err, _k) => 0,
                }
            } with {
                return v => v,
                recv_frame(k) => k(10),
            }
        } with {
            return v => v,
            check_cancelled(k) => k(false),
        }
    } with {
        return v => v,
        append_wal(_bytes, k) => k(()),
    };
    pure_sum +% net_sum
}
"#;
    assert_accepted("ch7_2_t1_manuscript_matrix", source);
    assert_run_prints("ch7_2_t1_manuscript_matrix_run", source, EXPECTED_42);
}

#[test]
fn tier3_chapter7_2_wasm_builds_succeed() {
    assert_build_ok("ch7_2_t3_copy_wasm", PURE_COPY_FOLD_PROGRAM, WASM_TARGET);
    assert_build_ok("ch7_2_t3_linear_wasm", LINEAR_FOLD_PROGRAM, WASM_TARGET);
    assert_build_ok(
        "ch7_2_t3_effect_wasm",
        EFFECTFUL_MULTIROW_FOLD_PROGRAM,
        WASM_TARGET,
    );
}

//! Foreign memory viewed in place (§16.3, Rust-exit gap wave 1 lane 8,
//! #1505), moved off the Rust `foreign_memory` test (#6851, part of #6801):
//! `Pinned[T]` buffers whose address C keeps until the program releases
//! them, and `linear extern mapping` memory that C owns and Vesper reads
//! and writes in place.
//!
//! `tests/ffi/foreign_memory` is the AF_XDP-shaped receive path: its C
//! library (`c/xsk.c`, a socket and kernel stand-in with a real `mmap`ed
//! ring) writes frames into the UMEM it kept and Vesper checksums them in
//! place. The evaluator refuses foreign memory, so the package runs as an
//! executable that exits 0 when every entry returns its value and no
//! socket or ring is left live.
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "foreign_memory";

/// The library name in `sys/xsk.vsys` (`link = "static"`).
const LIBRARY: &str = "vesper_xsk";

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn objects_receive_through_a_c_library_and_munmap() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("xsk");
    let package = ffi::package(PACKAGE);
    ffi::static_archive(&t.0, &[&package.join("c/xsk.c")], LIBRARY);
    let status = ffi::build_and_run(&package, &t.0.join("xsk.bin"), &t.0);
    assert_eq!(status, Some(ALL_MATCH), "the number of the failed check");
}

/// The file the misuse cases write in a copy of the package.
const LIB: &str = "src/lib.ves";

/// The prefix of the front end's diagnostic for each refusal kind.
const BUFFER_MISUSE: &str = "BufferMisuse";
const HANDLE_MISUSE: &str = "HandleMisuse";

/// Moving a field out of a linear aggregate.
const MOVE_OUT_OF_LINEAR: &str = "E0306";

/// What every misuse program starts with.
const PRELUDE: &str = "
fn umem() -> Pinned[u8] {
    let mut b = ChunkSeq::with_capacity[u8](32768);
    b.resize(32768, 0);
    Pinned { data: b }
}
fn release(sink p: Pinned[u8]) {
    let Pinned { data } = p;
}
fn grow(inout s: ChunkSeq[u8]) {
    s.push(0);
}
";

/// `check` on the package with `body` after the prelude.
fn check(body: &str) -> ffi::Outcome {
    ffi::check_copy(
        &ffi::package(PACKAGE),
        &[(LIB, &format!("{PRELUDE}\n{body}"))],
    )
}

fn refused(body: &str) -> ffi::Outcome {
    let outcome = check(body);
    assert!(!outcome.ok, "accepted:\n{body}");
    outcome
}

fn accepted(body: &str) {
    let outcome = check(body);
    assert!(outcome.ok, "refused:\n{body}\n{}", outcome.text);
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn foreign_memory_never_moves_while_c_may_hold_it() {
    for body in [
        // Growing reallocates; shrinking and clearing change the length.
        "fn f(inout r: Ring) { r.data.push(1); }",
        "fn f(inout r: Ring) { r.data.truncate(0); }",
        "fn f(inout r: Ring) { r.data.clear(); }",
        "fn f(inout r: Ring) { r.data.reserve(64); }",
        "fn f(inout p: Pinned[u8]) { p.data.push(1); }",
        "fn f(inout p: Pinned[u8]) { p.data.resize(1, 0); }",
        // Lending the whole sequence `inout` lets the callee grow it.
        "fn f(inout r: Ring) { grow(inout r.data); }",
        "fn f(inout p: Pinned[u8]) { grow(inout p.data); }",
        // Replacing or exchanging it.
        "fn f(inout r: Ring) { r.data = ChunkSeq::new[u8](); }",
        "fn f(inout r: Ring, inout s: ChunkSeq[u8]) { swap(inout r.data, inout s); }",
        // Through a field path, a match binding, a `let` and a generic.
        "linear struct Pair { r: Ring, n: u64 }\nfn f(inout p: Pair) { p.r.data.push(1); }",
        "fn f(sink o: Option[Ring]) -> u64 eff [Ffi[Xsk]] { match o { Some(r) => { let mut r2 = r; r2.data.push(1); Xsk::xsk_ring_unmap(sink r2); 1 }, None => 0 } }",
        "fn g[T](inout p: Pinned[T], inout s: ChunkSeq[T]) { swap(inout p.data, inout s); }",
        // Through a handler's return clause and an operation clause.
        "effect Ask { fn ask() -> u64; }\nfn f(sink r: Ring) -> u64 eff [Ffi[Xsk]] { handle Ask in { r } with { return m => { let mut m2 = m; m2.data.push(1); Xsk::xsk_ring_unmap(sink m2); 1 }, ask(resume) => resume(0), } }",
        // A view held across a foreign call, which may write the memory:
        // bound, directly or through a function that calls into C, or lent
        // to such a function.
        "fn f(inout s: Socket, in r: Ring) -> u64 eff [Ffi[Xsk]] { let v = r.data.as_slice(); Xsk::xsk_kernel_rx(inout s, 1); v.len() }",
        "fn f(inout s: Socket, in p: Pinned[u8]) -> u64 eff [Ffi[Xsk]] { let v = p.data[0..64]; Xsk::xsk_kernel_rx(inout s, 1); v.len() }",
        "fn pump(inout s: Socket) -> u32 eff [Ffi[Xsk]] { Xsk::xsk_kernel_rx(inout s, 1) }\nfn f(inout s: Socket, in r: Ring) -> u64 eff [Ffi[Xsk]] { let v = r.data.as_slice(); let n = v.len(); pump(inout s); n }",
        "fn pump(inout s: Socket, in v: Slice[u8]) -> u64 eff [Ffi[Xsk]] { Xsk::xsk_kernel_rx(inout s, 1); v.len() }\nfn f(inout s: Socket, in r: Ring) -> u64 eff [Ffi[Xsk]] { pump(inout s, in r.data[0..8]) }",
        "fn pump(inout s: Socket, in v: Slice[u8]) -> u64 eff [Ffi[Xsk]] { Xsk::xsk_kernel_rx(inout s, 1); v.len() }\nfn f(inout s: Socket, in p: Pinned[u8]) -> u64 eff [Ffi[Xsk]] { pump(inout s, in p.data.as_slice()) }",
        "effect Give { fn give(sink r: Ring) -> u64; }\nfn f(sink r: Ring) -> u64 eff [Ffi[Xsk]] { handle Give in { Give::give(sink r) } with { return v => v, give(m, resume) => { let mut m2 = m; m2.data.push(1); Xsk::xsk_ring_unmap(sink m2); resume(1) }, } }",
    ] {
        let outcome = refused(body);
        assert!(
            outcome.text.contains(BUFFER_MISUSE),
            "{body}: {}",
            outcome.text
        );
    }
    // Moving it out is refused, by the checker or by the buffer rule.
    for body in [
        "fn f(sink p: Pinned[u8]) -> ChunkSeq[u8] { let s = p.data; release(sink p); s }",
        "fn f(sink r: Ring) -> u64 eff [Ffi[Xsk]] { let s = r.data; Xsk::xsk_ring_unmap(sink r); s.len() }",
    ] {
        let outcome = refused(body);
        assert!(
            outcome.text.contains(BUFFER_MISUSE) || outcome.has_code(MOVE_OUT_OF_LINEAR),
            "{body}: {}",
            outcome.text
        );
    }
    // Reading, writing and lending views in place are accepted.
    accepted(
        "
        fn sum(in s: Slice[u8]) -> u64 { s.sum_be16() }
        fn zero(inout s: Slice[u8]) { s.fill(0); }
        fn f(inout r: Ring, in p: Pinned[u8]) -> u64 eff [Fail[RuntimeError]] {
            r.data.try_write_u32_le(4, 7);
            r.data.set(8, 1);
            zero(inout r.data[16..32]);
            let n = r.data.len();
            let a = sum(in p.data[0..64]);
            let b = sum(in r.data.as_slice());
            let v = p.data.as_slice();
            wrapping_add(wrapping_add(n, a), wrapping_add(b, v.len()))
        }",
    );
    // A view that ends before the foreign call, and element reads after
    // it, are accepted.
    accepted(
        "
        fn f(inout s: Socket, in r: Ring) -> u64 eff [Ffi[Xsk]] {
            let n = {
                let v = r.data.as_slice();
                v.len()
            };
            Xsk::xsk_kernel_rx(inout s, 1);
            let m = match r.data.try_read_u32_le(0) {
                Some(p) => widen_u64(p),
                None => 0,
            };
            wrapping_add(n, m)
        }",
    );
    // A bound view of a `let mut` owner or an `inout` parameter is
    // accepted; the owner is written and released after the view's block.
    accepted(
        "
        fn g(inout r: Ring) -> u64 {
            let v = r.data.as_slice();
            v.len()
        }
        pub fn f() -> u64 {
            let mut u = umem();
            let n = {
                let v = u.data.as_slice();
                v.len()
            };
            u.data.try_write_u32_le(0, 1);
            release(sink u);
            n
        }",
    );
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn mappings_and_pinned_buffers_are_linear_and_views_cannot_escape() {
    let ring = "match Xsk::xsk_ring_map(in s, 192) { Some(r) => r, None => { Xsk::xsk_socket_free(sink s); release(sink u); return 0; } }";
    let socket = "let mut u = umem(); let s = match Xsk::xsk_socket_new(inout u, 2048) { Some(s) => s, None => { release(sink u); return 0; } };";
    let cases = [
        // Never released.
        (
            format!("pub fn f() -> u64 eff [Ffi[Xsk]] {{ {socket} let r = {ring}; Xsk::xsk_socket_free(sink s); release(sink u); 1 }}"),
            "E0302",
        ),
        ("pub fn f() -> u64 { let u = umem(); 1 }".to_owned(), "E0302"),
        // Used after its release.
        (
            format!("pub fn f() -> u64 eff [Ffi[Xsk]] {{ {socket} let r = {ring}; Xsk::xsk_ring_unmap(sink r); let n = r.data.len(); Xsk::xsk_socket_free(sink s); release(sink u); n }}"),
            "E0303",
        ),
        (
            "pub fn f() -> u64 { let u = umem(); release(sink u); u.data.len() }".to_owned(),
            "E0303",
        ),
        // Released twice.
        (
            format!("pub fn f() -> u64 eff [Ffi[Xsk]] {{ {socket} let r = {ring}; Xsk::xsk_ring_unmap(sink r); Xsk::xsk_ring_unmap(sink r); Xsk::xsk_socket_free(sink s); release(sink u); 1 }}"),
            "E0303",
        ),
        // A bound view keeps its mapping or buffer from being released.
        (
            format!("pub fn f() -> u64 eff [Ffi[Xsk]] {{ {socket} let r = {ring}; let v = r.data.as_slice(); Xsk::xsk_ring_unmap(sink r); Xsk::xsk_socket_free(sink s); release(sink u); v.len() }}"),
            "E1531",
        ),
        (
            "pub fn f() -> u64 { let u = umem(); let v = u.data.as_slice(); release(sink u); v.len() }"
                .to_owned(),
            "E1531",
        ),
        // A view is never returned or stored.
        ("fn f(in r: Ring) -> Slice[u8] { r.data.as_slice() }".to_owned(), "E1520"),
        (
            "struct Holder { v: Slice[u8] }\nfn f(in r: Ring) -> u64 { let h = Holder { v: r.data.as_slice() }; 0 }"
                .to_owned(),
            "E1520",
        ),
        // A bound view of a `let mut` mapping freezes it while in scope:
        // no release and no write through it.
        (
            format!("pub fn f() -> u64 eff [Ffi[Xsk]] {{ {socket} let mut r = {ring}; let v = r.data.as_slice(); let n = v.len(); Xsk::xsk_ring_unmap(sink r); Xsk::xsk_socket_free(sink s); release(sink u); n }}"),
            "E1531",
        ),
        (
            "pub fn f() -> u64 { let mut u = umem(); let v = u.data.as_slice(); u.data.try_write_u32_le(0, 1); let n = v.len(); release(sink u); n }"
                .to_owned(),
            "E1531",
        ),
        // A mutable binding of a view stays refused.
        (
            "pub fn f() -> u64 { let u = umem(); let mut v = u.data.as_slice(); let n = v.len(); release(sink u); n }"
                .to_owned(),
            "E1521",
        ),
        // A live mapping may not cross an abortable effect.
        (
            format!("copy struct E {{ c: u32 }}\npub fn f() -> u64 eff [Ffi[Xsk], Fail[E]] {{ {socket} let r = {ring}; Fail::raise(E {{ c: 1 }}); Xsk::xsk_ring_unmap(sink r); Xsk::xsk_socket_free(sink s); release(sink u); 1 }}"),
            "E0402",
        ),
    ];
    for (body, code) in &cases {
        let outcome = refused(body);
        assert!(
            outcome.has_code(code),
            "{body}: want {code}, got {}",
            outcome.text
        );
    }
    // Only the library creates and releases a mapping.
    for body in [
        "fn f() -> Ring { Ring { data: ChunkSeq::new[u8]() } }",
        "fn f(sink r: Ring) -> ChunkSeq[u8] { let Ring { data } = r; data }",
    ] {
        let outcome = refused(body);
        assert!(
            outcome.text.contains(HANDLE_MISUSE),
            "{body}: {}",
            outcome.text
        );
    }
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn a_derived_pinned_view_ends_at_its_outer_block() {
    let view = "let all = p.data.as_slice(); let tail = all[1..2]; tail.len()";
    let header = "fn f(inout s: Socket, in p: Pinned[u8]) -> u64 eff [Ffi[Xsk]]";
    let call = "Xsk::xsk_kernel_rx(inout s, 1);";
    accepted(&format!("{header} {{ let n = {{ {view} }}; {call} n }}"));

    let outcome = refused(&format!(
        "{header} {{ let all = p.data.as_slice(); let n = {{ let tail = all[1..2]; tail.len() }}; {call} n }}"
    ));
    assert!(outcome.text.contains(BUFFER_MISUSE), "{}", outcome.text);
}

/// What a `.vsys` file of one library looks like around `body`.
fn library(body: &str) -> String {
    format!(
        "sys library L (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\", name = \"l\", \
         artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {{ {body} }}\n"
    )
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn vsys_foreign_memory_declarations_are_validated() {
    const UNUSED: &str = "fn g() -> u64 { 0 }";
    let check = |body: &str| {
        ffi::check_copy(
            &ffi::package(PACKAGE),
            &[("sys/xsk.vsys", &library(body)), (LIB, UNUSED)],
        )
    };
    let refused = |body: &str, needle: &str| {
        let outcome = check(body);
        assert!(!outcome.ok, "accepted: {body}");
        assert!(outcome.text.contains(needle), "{body}: {}", outcome.text);
    };
    let unmap = "fn m_unmap(sink m: M) -> ForeignVal[i32];";
    // A mapping is linear, of an in-place element type, and released.
    refused(
        &format!("affine extern mapping M[u8]; {unmap}"),
        "linear extern mapping",
    );
    refused(&format!("linear extern mapping M[u16]; {unmap}"), "u8, u32");
    refused(
        "linear extern mapping M[u8]; fn m_map(n: u64) -> ForeignVal[Option[M[n]]];",
        "no finalizer",
    );
    // A mapping result names its length parameter, which is an unsigned
    // by-value integer; only a mapping names one.
    for (result, wanted) in [
        ("ForeignVal[Option[M]]", "Option[M[len]]"),
        ("ForeignVal[M]", "Option[M[len]]"),
        ("ForeignVal[NonNull[M]]", "Option[M[len]]"),
        ("ForeignVal[Option[M[k]]]", "by-value u32, u64 or usize"),
        ("ForeignVal[Option[M[s]]]", "by-value u32, u64 or usize"),
    ] {
        refused(
            &format!("linear extern mapping M[u8]; fn m_map(n: u64, s: i64) -> {result}; {unmap}"),
            wanted,
        );
    }
    refused(
        "affine extern type H; fn h(n: u64) -> ForeignVal[Option[H[n]]];",
        "only a mapping",
    );
    // Pinned buffers are lent `in` or `inout`, of in-place elements.
    for body in [
        "fn f(out b: Pinned[u8]) -> ForeignVal[Unit];",
        "fn f(in b: Pinned[u16]) -> ForeignVal[Unit];",
        "affine extern type Pinned; fn f() -> ForeignVal[Unit];",
    ] {
        assert!(!check(body).ok, "accepted: {body}");
    }
    // A mapping and a pinned buffer together.
    let outcome = check(&format!(
        "linear extern mapping M[u32]; fn m_map(n: u64) -> ForeignVal[Option[M[n]]] errno; {unmap} \
         fn use_both(in m: M, inout b: Pinned[u64]) -> ForeignVal[u32];"
    ));
    assert!(outcome.ok, "{}", outcome.text);
}

/// An `@test` over the worked example's receive path.
const EVALUATOR_TEST: &str = "
test {
    @test fn receives() -> bool eff [Ffi[Xsk]] { rx_3() == 0 }
}
";

#[test]
#[ignore = "#1996: `vesper test` is not available in the Rust-free vesper yet"]
fn the_evaluator_refuses_foreign_memory() {
    let package = ffi::package(PACKAGE);
    if !ffi::have_c_tools() {
        return;
    }
    let source = std::fs::read_to_string(package.join("src/main.ves")).unwrap();
    // The evaluator binds dynamic libraries only, and runs `@test`s, not the
    // executable's `main`.
    let vsys = std::fs::read_to_string(package.join("sys/xsk.vsys"))
        .unwrap()
        .replace("link = \"static\"", "link = \"dynamic\"");
    let copy = ffi::copy_package(
        &package,
        &[
            ("sys/xsk.vsys", &vsys),
            ("src/lib.ves", &format!("{source}{EVALUATOR_TEST}")),
        ],
    );
    ffi::shared_library(&copy.0, &package.join("c/xsk.c"), LIBRARY);
    let (ok, text) = ffi::package_tests(&copy.0, &copy.0, &[]);
    assert!(!ok, "{text}");
    assert!(text.contains("foreign memory"), "{text}");
}

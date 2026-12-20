//! SharedPluginRing: two tenants' filter modules over one ring, records
//! transformed in place, and a host-side zero-allocation steady state
//! measured with a counting global allocator, for the shared broker and for
//! `TenantRings` (one ring per tenant).

#![cfg(any(feature = "ring-host", feature = "component-host"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use vesper_nexus::ring::{
    FILTER_EVEN_DOUBLE_WAT, FILTER_THRESHOLD_WAT, FilterError, GRANT_BYTES, RECORD_BYTES,
    StreamFilterBroker, grant_layout,
};

struct Counting;
static ALLOCS: AtomicU64 = AtomicU64::new(0);
thread_local! {
    // Count only on the measuring thread; other tests run concurrently.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
fn counting() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}
// SAFETY: forwards to the system allocator; only counts calls.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new) }
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

const A: u64 = 1;
const B: u64 = 2;
#[cfg(not(target_arch = "wasm32"))]
const PAGE_BYTES: usize = 65536;
#[cfg(not(target_arch = "wasm32"))]
const FILTER_EXPORT: &str = "filter";

fn broker() -> StreamFilterBroker {
    let mut b = StreamFilterBroker::new(8, 4096).unwrap();
    b.add_tenant(A, FILTER_THRESHOLD_WAT.as_bytes(), 1_000_000)
        .unwrap();
    b.add_tenant(B, FILTER_EVEN_DOUBLE_WAT.as_bytes(), 1_000_000)
        .unwrap();
    b
}

fn fill(buf: &mut [u8], records: &[(u64, u64)]) -> u32 {
    for (i, (k, v)) in records.iter().enumerate() {
        let at = i * RECORD_BYTES as usize;
        buf[at..at + 8].copy_from_slice(&k.to_le_bytes());
        buf[at + 8..at + 16].copy_from_slice(&v.to_le_bytes());
    }
    (records.len() as u32) * RECORD_BYTES
}

fn decode(bytes: &[u8]) -> Vec<(u64, u64)> {
    let (records, rest) = bytes.as_chunks::<16>();
    assert!(rest.is_empty(), "partial record");
    records
        .iter()
        .map(|c| {
            (
                u64::from_le_bytes(c[..8].try_into().unwrap()),
                u64::from_le_bytes(c[8..].try_into().unwrap()),
            )
        })
        .collect()
}

#[test]
fn grant_wire_layout_matches_section_30_2() {
    let l = grant_layout();
    assert_eq!((l.size(), l.alignment()), (GRANT_BYTES as usize, 1));
    let fields: Vec<_> = l
        .fields()
        .iter()
        .map(|f| (f.name().to_string(), f.offset(), f.size()))
        .collect();
    assert_eq!(
        fields,
        [
            ("ring_offset".into(), 0, 4),
            ("byte_len".into(), 4, 4),
            ("schema_id".into(), 8, 4),
            ("tenant_flags".into(), 12, 4),
            ("record_timestamp_ns".into(), 16, 8),
        ]
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod interpreted {
    use super::*;
    #[cfg(not(feature = "ring-host"))]
    use vesper_nexus::interpreter::wasm_add_filter as shared_add;
    #[cfg(feature = "ring-host")]
    use vesper_nexus::interpreter::wasm_add_wasmi_filter as shared_add;
    use vesper_nexus::interpreter::*;

    const BUDGET: u64 = 1_000_000;
    const ISSUER: u64 = 19;
    const SLOTS: u64 = 2;
    const STRIDE: u64 = 4096;
    const SCHEMA: u32 = 0xfedc_ba98;
    const STAMP: u64 = 0xfedc_ba98_7654_3210;
    const RECORD: u64 = RECORD_BYTES as u64;

    #[test]
    fn ring_fuel_matches_guest_entry_loop_headers_and_startup() {
        #[cfg(not(feature = "ring-host"))]
        const MAX_BUDGET: u64 = 48;
        #[cfg(feature = "ring-host")]
        const MAX_BUDGET: u64 = 768;
        #[cfg(not(feature = "ring-host"))]
        use wasm_tenant_add as private_add;
        #[cfg(feature = "ring-host")]
        use wasm_tenant_add_wasmi as private_add;
        const ENTRY: &str = r#"(module (import "nexus" "ring" (memory 1))
            (func (export "filter") (param $grant i32) (result i32)
                (i32.store8 (i32.load (local.get $grant)) (i32.const 77))
                (i32.load offset=4 (local.get $grant))))"#;
        const START: &str = r#"(module (import "nexus" "ring" (memory 1))
            (func $s (i32.store8 (i32.const 25) (i32.const 88))) (start $s)
            (func (export "filter") (param $grant i32) (result i32)
                (i32.load offset=4 (local.get $grant))))"#;
        // This binary uses a direct call outside the filter text reader.
        // The callee can run out of fuel independently of the caller.
        const NESTED: &str = r#"(module (import "nexus" "ring" (memory 1))
            (func $size (param i32) (result i32)
                (local i32 i32 i32 i32 i32 i32 i32 i32 i32)
                (i32.load offset=4 (local.get 0)))
            (func (export "filter") (param i32) (result i32)
                (call $size (local.get 0))))"#;
        // Cover the byte debit cliff, overlapping copies, passive data and
        // bounds checks both on a cold call and after translation is paid.
        #[cfg(feature = "ring-host")]
        const BULK: &[&str] = &[
            r#"(module (import "nexus" "ring" (memory 1))
                (func (export "filter") (param $g i32) (result i32)
                    (memory.fill (i32.load (local.get $g)) (i32.const 77) (i32.const 63))
                    (memory.fill (i32.load (local.get $g)) (i32.const 88) (i32.const 128))
                    (memory.copy (i32.load (local.get $g)) (i32.const 0) (i32.const 64))
                    (i32.load offset=4 (local.get $g))))"#,
            r#"(module (import "nexus" "ring" (memory 1))
                (data $p "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
                (func (export "filter") (param $g i32) (result i32)
                    (memory.init $p (i32.load (local.get $g)) (i32.const 0) (i32.const 64))
                    (data.drop $p)
                    (i32.load offset=4 (local.get $g))))"#,
            r#"(module (import "nexus" "ring" (memory 1))
                (func (export "filter") (param $g i32) (result i32)
                    (memory.copy (i32.load (local.get $g)) (i32.const 65535) (i32.const 128))
                    (i32.load offset=4 (local.get $g))))"#,
        ];
        #[cfg(not(feature = "ring-host"))]
        const BULK: &[&str] = &[];
        for text in [
            ENTRY,
            NESTED,
            START,
            FILTER_EVEN_DOUBLE_WAT,
            FILTER_THRESHOLD_WAT,
            INCREMENT_WAT,
        ]
        .into_iter()
        .chain(BULK.iter().copied())
        {
            let binary = wat::parse_str(text).unwrap();
            let source = if text == NESTED || BULK.contains(&text) {
                binary.as_slice()
            } else {
                text.as_bytes()
            };
            for budget in 0..=MAX_BUDGET {
                let mut broker = StreamFilterBroker::new(SLOTS as u32, STRIDE as u32).unwrap();
                let mut h = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
                let mut image = vec![0; PAGE_BYTES];
                let mut private = wasm_tenant_rings(ISSUER);
                let expected = broker.add_tenant(A, &binary, budget);
                let shared = shared_add(&mut h, A, source, &mut image, budget);
                let owned = private_add(&mut private, A, SLOTS, STRIDE, &binary, budget);
                if expected == Err(FilterError::InitOutOfFuel) {
                    assert_eq!(shared, Err(OUT_OF_FUEL), "budget {budget}");
                    assert_eq!(owned, Err(OUT_OF_FUEL), "budget {budget}");
                    continue;
                }
                expected.unwrap();
                shared.unwrap();
                owned.unwrap();
                let lease = broker.lease(A).unwrap();
                let token = wasm_lease_slot(&mut h, A).unwrap();
                let own = wasm_tenant_lease(&mut private, A).unwrap();
                let offset = token.payload as usize;
                if text != START {
                    let input = [(4, 123)];
                    fill(broker.payload_mut(&lease).unwrap(), &input);
                    fill(&mut image[offset..], &input);
                    wasm_tenant_write(
                        &mut private,
                        A,
                        &own,
                        &image[offset..offset + RECORD_BYTES as usize],
                    )
                    .unwrap();
                }
                for _ in 0..2 {
                    let before = broker.metrics(A).unwrap().fuel_consumed;
                    let expected = broker.apply(&lease, RECORD_BYTES, SCHEMA, STAMP);
                    let actual =
                        wasm_apply_filter(&mut h, A, &token, &mut image, RECORD, SCHEMA, STAMP)
                            .unwrap();
                    let tenant =
                        wasm_tenant_apply(&mut private, A, &own, RECORD, SCHEMA, STAMP).unwrap();
                    let cost = broker.metrics(A).unwrap().fuel_consumed - before;
                    for run in [actual, tenant] {
                        assert_eq!(run.consumed, cost, "budget {budget}: {text}");
                        match expected {
                            Ok(n) => assert_eq!(
                                (run.status, run.value),
                                (OK, u64::from(n)),
                                "budget {budget}: {text}"
                            ),
                            Err(FilterError::OutOfFuel) => {
                                assert_eq!(run.status, OUT_OF_FUEL, "budget {budget}: {text}")
                            }
                            Err(FilterError::GuestTrapped(_)) if BULK.contains(&text) => {
                                assert_eq!(run.status, BOUNDS, "budget {budget}: {text}")
                            }
                            Err(ref error) => panic!("{error:?}"),
                        }
                    }
                    let mut output = [0; RECORD_BYTES as usize];
                    wasm_tenant_read(&private, A, &own, false, &mut output).unwrap();
                    let payload = broker.payload(&lease, RECORD_BYTES).unwrap();
                    assert_eq!(payload, &image[offset..offset + output.len()]);
                    assert_eq!(payload, output);
                }
                broker.release(lease).unwrap();
                wasm_release_slot(&mut h, A, &token).unwrap();
                wasm_tenant_release(&mut private, A, &own).unwrap();
            }
        }
    }

    #[test]
    fn unavailable_wasmi_debits_leave_registration_and_image_untouched() {
        const GROW: &str = r#"(module (import "nexus" "ring" (memory 1))
            (func $s (i32.store8 (i32.const 25) (i32.const 88))) (start $s)
            (func (export "filter") (param i32) (result i32)
                (drop (memory.grow (i32.const 1)))
                i32.const 0))"#;
        let binary = wat::parse_str(GROW).unwrap();
        let mut h = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
        let mut image = vec![0; PAGE_BYTES];
        assert_eq!(
            wasm_add_wasmi_filter(&mut h, A, &binary, &mut image, BUDGET),
            Err(LINK_ERROR)
        );
        assert!(image.iter().all(|&v| v == 0));
        assert_eq!(
            wasm_add_filter(&mut h, A, &binary, &mut image, BUDGET),
            Ok(1)
        );
        assert_eq!(image[25], 88);
    }

    fn register(h: &mut FilterRing, tenant: u64, image: &mut [u8], text: &str) {
        shared_add(h, tenant, text.as_bytes(), image, BUDGET).unwrap();
    }

    fn check_grant(actual: PluginGrant, expected: vesper_nexus::ring::PluginSliceGrant) {
        assert_eq!(actual.ring_offset.get(), expected.ring_offset);
        assert_eq!(actual.byte_len.get(), expected.byte_len);
        assert_eq!(actual.schema_id.get(), expected.schema_id);
        assert_eq!(actual.tenant_flags.get(), expected.tenant_flags);
        assert_eq!(actual.record_timestamp_ns, expected.record_timestamp_ns);
    }

    #[test]
    fn publish_and_read_grants_match_the_wire_view() {
        use vesper_nexus::ring::SharedPluginRing;
        #[cfg(feature = "ring-host")]
        use wasmi::{Engine, Store};
        #[cfg(not(feature = "ring-host"))]
        use wasmtime::{Engine, Store};

        let mut store = Store::new(&Engine::default(), ());
        let mut rust = SharedPluginRing::new(&mut store, SLOTS as u32, STRIDE as u32).unwrap();
        let mut image = vec![0; PAGE_BYTES];
        let mut port = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
        let first = rust.lease(A).unwrap();
        let token = wasm_lease_slot(&mut port, A).unwrap();
        let second = rust.lease(B).unwrap();
        let other = wasm_lease_slot(&mut port, B).unwrap();
        let capacity = rust.payload_capacity();
        for (tenant, lease, handle) in [(A, &first, &token), (B, &second, &other)] {
            for (len, schema, flags, timestamp) in [
                (0, 0, 0, 0),
                (1, SCHEMA, 0x8000_0000, STAMP),
                (capacity, u32::MAX, u32::MAX, u64::MAX),
            ] {
                let expected = rust
                    .publish(&mut store, lease, len, schema, flags, timestamp)
                    .unwrap();
                let actual = wasm_publish_grant(
                    &port, tenant, handle, &mut image, len, schema, flags, timestamp,
                )
                .unwrap();
                check_grant(actual, expected);
                assert_eq!(image, rust.memory().data(&store));
                assert_eq!(rust.read_grant(&store, lease).unwrap(), expected);
                assert_eq!(wasm_read_grant(&port, tenant, handle, &image), Ok(actual));
            }
        }
        // The descriptor contents are guest-controlled. The host must
        // locate it by the validated token even after the offset changes.
        let start = rust.grant_offset(&second) as usize;
        let grant = start..start + GRANT_BYTES as usize;
        for seed in u8::MIN..=u8::MAX {
            for (index, byte) in image[grant.clone()].iter_mut().enumerate() {
                *byte = seed.wrapping_add(index as u8);
            }
            rust.memory().data_mut(&mut store)[grant.clone()]
                .copy_from_slice(&image[grant.clone()]);
            let expected = rust.read_grant(&store, &second).unwrap();
            let actual = wasm_read_grant(&port, B, &other, &image).unwrap();
            check_grant(actual, expected);
        }
        assert_eq!(
            wasm_read_grant(&port, A, &token, &image)
                .unwrap()
                .ring_offset
                .get(),
            rust.read_grant(&store, &first).unwrap().ring_offset
        );
        wasm_release_slot(&mut port, A, &token).unwrap();
        wasm_release_slot(&mut port, B, &other).unwrap();
        rust.release(first).unwrap();
        rust.release(second).unwrap();
    }

    #[test]
    fn rejected_grants_preserve_the_image_and_live_lease() {
        let mut port = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
        let mut image = vec![0xa5; PAGE_BYTES];
        let initial = image.clone();
        let old = wasm_lease_slot(&mut port, A).unwrap();
        wasm_release_slot(&mut port, A, &old).unwrap();
        let live = wasm_lease_slot(&mut port, A).unwrap();
        let oversize = u32::try_from(live.capacity).unwrap() + 1;
        for (tenant, lease, size, length, status) in [
            (A, &old, PAGE_BYTES, 0, FOREIGN_LEASE),
            (B, &live, PAGE_BYTES, 0, FOREIGN_LEASE),
            (A, &live, PAGE_BYTES - 1, 0, CONFIG),
            (A, &live, PAGE_BYTES, oversize, BOUNDS),
        ] {
            assert_eq!(
                wasm_publish_grant(
                    &port,
                    tenant,
                    lease,
                    &mut image[..size],
                    length,
                    SCHEMA,
                    0,
                    STAMP
                ),
                Err(status)
            );
            if status != BOUNDS {
                assert_eq!(
                    wasm_read_grant(&port, tenant, lease, &image[..size]),
                    Err(status)
                );
            }
            assert_eq!(image, initial);
        }
        assert_eq!(wasm_release_slot(&mut port, A, &live), Ok(SLOTS));
    }

    #[test]
    fn folded_and_flat_filter_text_matches_the_binary_sections() {
        const CUSTOM: u8 = 0;
        for text in [
            FILTER_THRESHOLD_WAT,
            FILTER_EVEN_DOUBLE_WAT,
            r#"(module (import "nexus" "ring" (memory 1 5))
            (func (export "filter") (param i32) (result i32)
                local.get 0 i32.load offset=4 align=1 i32.const -16 i32.and))"#,
            r#"(module (; (; nested ;) ;) (import "nexus" "ring" (memory 1))
                (global $i (mut i32) (i32.const 0x8000_0000))
                (func $init i32.const -2_147_483_648 global.set $i)
                (start $init) ;; comment
                (func (export "filter") (param $grant i32) (result i32)
                    (if (result i32) (i32.eqz (global.get $i))
                        (then (i32.const 0)) (else (i32.const 0xffff_ffff)))))"#,
        ] {
            let expected = wat::parse_str(text).unwrap();
            let actual = wasm_filter_text(text.as_bytes()).unwrap();
            assert_eq!(wasm_validate_core(&actual), OK);
            // The WAT crate can append a custom section with debug names.
            let rest = expected.strip_prefix(actual.as_slice()).unwrap_or_else(|| {
                panic!("different binary sections for {text}: {expected:?}, {actual:?}")
            });
            assert!(rest.is_empty() || rest.first() == Some(&CUSTOM));
        }
    }

    #[test]
    fn filter_text_integer_boundaries_match_the_wat_encoder() {
        for bit in 0..u64::BITS {
            let base = 1u64 << bit;
            for value in [base - 1, base, !base, 0u64.wrapping_sub(base)] {
                let low = value as u32;
                let signed = value as i64;
                let narrow = low as i32;
                let text = format!(
                    r#"(module (import "nexus" "ring" (memory 1))
                        (func (export "filter") (param i32) (result i32)
                            (drop (i64.eq (i64.const {signed}) (i64.const 0x{value:x})))
                            (i32.eq (i32.const {narrow}) (i32.const {low}))))"#
                );
                let expected = wat::parse_str(&text).unwrap();
                assert_eq!(wasm_filter_text(text.as_bytes()), Ok(expected), "{text}");
            }
        }
    }

    #[test]
    fn text_filters_match_binary_after_registration_and_failed_calls() {
        for text in [FILTER_EVEN_DOUBLE_WAT, FILTER_THRESHOLD_WAT] {
            let binary = wat::parse_str(text).unwrap();
            let mut h = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
            let mut image = vec![0; PAGE_BYTES];
            for (tenant, source) in [(A, text.as_bytes()), (B, &binary[..])] {
                wasm_add_filter(&mut h, tenant, source, &mut image, BUDGET).unwrap();
            }
            for records in [vec![], vec![(1, 9), (2, 100), (4, u64::MAX), (5, 90)]] {
                let mut runs = Vec::new();
                for tenant in [A, B] {
                    let lease = wasm_lease_slot(&mut h, tenant).unwrap();
                    let start = lease.payload as usize;
                    let len = fill(&mut image[start..], &records);
                    assert_eq!(
                        wasm_apply_filter(&mut h, tenant, &lease, &mut image, 1, SCHEMA, STAMP),
                        Err(UNALIGNED_INPUT)
                    );
                    let r = wasm_apply_filter(
                        &mut h,
                        tenant,
                        &lease,
                        &mut image,
                        len.into(),
                        SCHEMA,
                        STAMP,
                    )
                    .unwrap();
                    assert_eq!(r.status, OK);
                    runs.push((r, image[start..start + len as usize].to_vec()));
                    wasm_release_slot(&mut h, tenant, &lease).unwrap();
                }
                assert_eq!(runs[0], runs[1]);
            }
            assert_eq!(wasm_filter_metrics(&h, A), wasm_filter_metrics(&h, B));
        }
    }

    #[test]
    fn invalid_and_unsupported_text_never_publish_a_filter() {
        let mut h = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
        let mut image = vec![0; PAGE_BYTES];
        for (body, status) in [
            ("(i32.const 4294967296)", INVALID),
            ("(i32.const -2147483649)", INVALID),
            ("(i32.const 0x_01)", INVALID),
            ("(i32.const 1__0)", INVALID),
            ("(i32.const 1_)", INVALID),
            ("(i32.const -)", INVALID),
            (
                "(drop (i64.const -9223372036854775809)) i32.const 1",
                INVALID,
            ),
            (
                "(drop (i64.const 18446744073709551616)) i32.const 1",
                INVALID,
            ),
            ("(local $bad, i32) i32.const 0", INVALID),
            ("(local $dup i32) (local $dup i32) i32.const 0", INVALID),
            ("(local.get $missing)", INVALID),
            ("(loop (br $missing))", INVALID),
            ("(i32.load align=3 (i32.const 0))", INVALID),
            ("(i32.add (i32.const 1))", INVALID),
            ("(i32.const 1) (; unfinished", INVALID),
            ("(i32.wrap_i64 (i64.const 1))", UNSUPPORTED_WAT),
            ("(call 0 (local.get 0))", UNSUPPORTED_WAT),
        ] {
            let text = format!(
                r#"(module (import "nexus" "ring" (memory 1))
                (func (export "filter") (param i32) (result i32) {body}))"#
            );
            if status == UNSUPPORTED_WAT {
                let expected = wat::parse_str(&text).unwrap();
                assert_eq!(wasm_validate_core(&expected), OK, "{text}");
            }
            assert_eq!(
                wasm_add_filter(&mut h, A, text.as_bytes(), &mut image, BUDGET),
                Err(status),
                "{text}"
            );
            assert_eq!(wasm_filter_metrics(&h, A), Err(UNKNOWN_TENANT));
        }
        const DEPTH_LIMIT: usize = 64;
        for depth in [DEPTH_LIMIT - 1, DEPTH_LIMIT] {
            let nested = format!(
                r#"(module (import "nexus" "ring" (memory 1))
                   (func (export "filter") (param i32) (result i32) {}(i32.const 1){}))"#,
                "(i32.eqz ".repeat(depth),
                ")".repeat(depth)
            );
            let expected = wat::parse_str(&nested).unwrap();
            let result = wasm_filter_text(nested.as_bytes());
            if depth < DEPTH_LIMIT {
                assert_eq!(result, Ok(expected));
            } else {
                assert_eq!(result, Err(INVALID));
            }
        }
        assert!(image.iter().all(|&x| x == 0));
        register(&mut h, A, &mut image, FILTER_THRESHOLD_WAT);
    }

    #[test]
    fn grants_payloads_and_per_tenant_metrics_match_the_broker() {
        let mut reference = broker();
        let mut h = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
        let mut image = vec![0; PAGE_BYTES];
        let base = image.as_ptr();
        register(&mut h, A, &mut image, FILTER_THRESHOLD_WAT);
        register(&mut h, B, &mut image, FILTER_EVEN_DOUBLE_WAT);
        let expected = [reference.lease(A).unwrap(), reference.lease(B).unwrap()];
        let slots = [
            wasm_lease_slot(&mut h, A).unwrap(),
            wasm_lease_slot(&mut h, B).unwrap(),
        ];
        assert_eq!(wasm_lease_slot(&mut h, A).unwrap_err(), RING_FULL);
        for ((tenant, lease), slot) in [A, B].into_iter().zip(expected).zip(slots) {
            let start = slot.payload as usize;
            let end = start + slot.capacity as usize;
            assert_eq!(slot.slot, u64::from(lease.slot()));
            assert_eq!(
                slot.capacity,
                u64::from(reference.ring().payload_capacity())
            );
            for count in [0, 1, 15, 100, 0] {
                let records: Vec<_> = (0..count).map(|i| (i, i * 37 % 250)).collect();
                let n = fill(reference.payload_mut(&lease).unwrap(), &records);
                assert_eq!(fill(&mut image[start..end], &records), n);
                let written = reference.apply(&lease, n, SCHEMA, STAMP).unwrap();
                let run =
                    wasm_apply_filter(&mut h, tenant, &slot, &mut image, n.into(), SCHEMA, STAMP)
                        .unwrap();
                assert_eq!((run.status, run.value), (OK, u64::from(written)));
                assert_eq!(image.as_ptr(), base);
                assert_eq!(
                    reference.payload(&lease, n).unwrap(),
                    &image[start..start + n as usize]
                );
                let grant = reference.read_grant(&lease).unwrap();
                let mut descriptor = Vec::new();
                for word in [
                    grant.ring_offset,
                    grant.byte_len,
                    grant.schema_id,
                    grant.tenant_flags,
                ] {
                    descriptor.extend(word.to_le_bytes());
                }
                descriptor.extend(grant.record_timestamp_ns.to_le_bytes());
                assert_eq!(&image[start - GRANT_BYTES as usize..start], descriptor);
                let actual = wasm_filter_metrics(&h, tenant).unwrap();
                let want = reference.metrics(tenant).unwrap();
                assert_eq!(actual.udf_invocations, want.udf_invocations);
                assert_eq!(actual.udf_traps, want.udf_traps);
                assert_eq!(actual.bytes_in, want.bytes_in);
                assert_eq!(actual.bytes_out, want.bytes_out);
                assert_eq!(actual.fuel_consumed, want.fuel_consumed);
            }
            reference.release(lease).unwrap();
            wasm_release_slot(&mut h, tenant, &slot).unwrap();
        }
    }

    #[test]
    fn private_leases_cannot_cross_rings_tenants_or_slot_reuse() {
        let mut left = wasm_filter_ring(ISSUER, 1, STRIDE, false).unwrap();
        let mut right = wasm_filter_ring(ISSUER + 1, 1, STRIDE, false).unwrap();
        let mut first = vec![0; PAGE_BYTES];
        let mut second = vec![0; PAGE_BYTES];
        register(&mut left, A, &mut first, FILTER_THRESHOLD_WAT);
        register(&mut right, A, &mut second, FILTER_EVEN_DOUBLE_WAT);
        assert_eq!(
            wasm_add_filter(&mut left, B, &[], &mut first, BUDGET),
            Err(TENANT_BUSY)
        );
        assert_eq!(wasm_lease_slot(&mut left, B).unwrap_err(), UNKNOWN_TENANT);
        let old = wasm_lease_slot(&mut left, A).unwrap();
        let live = wasm_lease_slot(&mut right, A).unwrap();
        assert_eq!(wasm_release_slot(&mut right, A, &old), Err(FOREIGN_LEASE));
        assert_eq!(wasm_release_slot(&mut left, B, &old), Err(FOREIGN_LEASE));
        assert_eq!(wasm_release_slot(&mut left, A, &old), Ok(1));
        assert_eq!(wasm_release_slot(&mut left, A, &old), Err(FOREIGN_LEASE));
        let new = wasm_lease_slot(&mut left, A).unwrap();
        assert_eq!(old.slot, new.slot);
        assert_ne!(old.serial, new.serial);
        let mut forged = new;
        forged.payload += RECORD;
        for (tenant, slot, length, error) in [
            (A, old, RECORD, FOREIGN_LEASE),
            (A, live, RECORD, FOREIGN_LEASE),
            (B, new, RECORD, FOREIGN_LEASE),
            (A, forged, RECORD, FOREIGN_LEASE),
            (A, new, 1, UNALIGNED_INPUT),
            (A, new, STRIDE, BOUNDS),
        ] {
            assert_eq!(
                wasm_apply_filter(&mut left, tenant, &slot, &mut first, length, SCHEMA, STAMP)
                    .unwrap_err(),
                error
            );
        }
        assert_eq!(
            wasm_apply_filter(&mut left, A, &new, &mut [], RECORD, SCHEMA, STAMP).unwrap_err(),
            CONFIG
        );
        assert!(first.iter().all(|&v| v == 0));
        assert_eq!(wasm_filter_metrics(&left, A).unwrap().fuel_consumed, 0);
        assert_eq!(wasm_release_slot(&mut left, A, &new), Ok(1));
        assert_eq!(wasm_release_slot(&mut right, A, &live), Ok(1));
    }

    #[test]
    fn failed_start_wrong_signature_and_traps_keep_the_ring_usable() {
        const START: &str = r#"(module (import "nexus" "ring" (memory 1))
            (func $start (loop br 0)) (start $start)
            (func (export "filter") (param i32) (result i32) i32.const 0))"#;
        const PRIVATE: &str = r#"(module (memory 1) (data (i32.const 0) "x")
            (func (export "filter") (param i32) (result i32) i32.const 0))"#;
        const WRONG: &str = r#"(module (import "nexus" "ring" (memory 1))
            (func (export "filter") (param i64) (result i32) i32.const 0))"#;
        const COUNTER: &str = r#"(module (import "nexus" "ring" (memory 1))
            (global $i (mut i32) (i32.const 0))
            (func (export "filter") (param i32) (result i32)
                (global.set $i (i32.add (global.get $i) (i32.const 1)))
                (if (i32.eq (global.get $i) (i32.const 1)) (then unreachable))
                (if (i32.eq (global.get $i) (i32.const 2)) (then (return (i32.const -1))))
                (if (i32.eq (global.get $i) (i32.const 3)) (then (return (i32.const 1))))
                (if (i32.eq (global.get $i) (i32.const 4)) (then (return (i32.const 32))))
                (if (i32.eq (global.get $i) (i32.const 5)) (then (loop br 0)))
                i32.const 16))"#;
        const LOW_FUEL: u64 = 100;
        let mut h = wasm_filter_ring(ISSUER, SLOTS, STRIDE, true).unwrap();
        let mut image = vec![0; PAGE_BYTES];
        for (text, code) in [
            (START, OUT_OF_FUEL),
            (PRIVATE, LINK_ERROR),
            (WRONG, LINK_ERROR),
        ] {
            let bytes = wat::parse_str(text).unwrap();
            for source in [&bytes[..], text.as_bytes()] {
                assert_eq!(
                    wasm_add_filter(&mut h, A, source, &mut image, LOW_FUEL),
                    Err(code)
                );
            }
            assert_eq!(wasm_filter_metrics(&h, A).unwrap_err(), UNKNOWN_TENANT);
        }
        assert!(image.iter().all(|&b| b == 0));
        let bytes = wat::parse_str(COUNTER).unwrap();
        assert!(bytes.starts_with(&wasm_filter_text(COUNTER.as_bytes()).unwrap()));
        assert_eq!(
            wasm_add_filter(&mut h, A, &bytes, &mut image, LOW_FUEL),
            Ok(1)
        );
        let slot = wasm_lease_slot(&mut h, A).unwrap();
        let mut fuel = 0;
        for status in [
            UNREACHABLE,
            FILTER_CONTRACT,
            FILTER_CONTRACT,
            FILTER_CONTRACT,
            OUT_OF_FUEL,
            OK,
        ] {
            let run =
                wasm_apply_filter(&mut h, A, &slot, &mut image, RECORD, SCHEMA, STAMP).unwrap();
            assert_eq!(run.status, status);
            fuel += run.consumed;
        }
        let stats = wasm_filter_metrics(&h, A).unwrap();
        assert_eq!((stats.udf_traps, stats.udf_invocations), (5, 1));
        assert_eq!(
            (stats.fuel_consumed, stats.bytes_in, stats.bytes_out),
            (fuel, 6 * RECORD, RECORD)
        );
        wasm_release_slot(&mut h, A, &slot).unwrap();
    }
}

#[test]
fn two_tenants_transform_records_in_place() {
    let mut b = broker();
    let base = b.ring_base();
    let records: Vec<(u64, u64)> = (0..100).map(|i| (i, (i * 37) % 250)).collect();
    let la = b.lease(A).unwrap();
    let lb = b.lease(B).unwrap();
    assert_ne!(la.slot(), lb.slot());
    let na = fill(b.payload_mut(&la).unwrap(), &records);
    let nb = fill(b.payload_mut(&lb).unwrap(), &records);
    let pa = b.payload(&la, na).unwrap().as_ptr();
    let wa = b.apply(&la, na, 0x0201, 11).unwrap();
    let wb = b.apply(&lb, nb, 0x0201, 12).unwrap();
    // The guest rewrote the very bytes the producer wrote: same address,
    // same memory, no copy into a guest-owned buffer.
    assert_eq!(b.payload(&la, wa).unwrap().as_ptr(), pa);
    assert_eq!(b.ring_base(), base);
    let want_a: Vec<_> = records.iter().copied().filter(|(_, v)| *v >= 100).collect();
    let want_b: Vec<_> = records
        .iter()
        .filter(|(k, _)| k % 2 == 0)
        .map(|(k, v)| (*k, v * 2))
        .collect();
    assert_eq!(decode(b.payload(&la, wa).unwrap()), want_a);
    assert_eq!(decode(b.payload(&lb, wb).unwrap()), want_b);
    let g = b.read_grant(&la).unwrap();
    assert_eq!(
        (
            g.byte_len,
            g.schema_id,
            g.tenant_flags,
            g.record_timestamp_ns
        ),
        (na, 0x0201, 1, 11)
    );
    assert_eq!(g.ring_offset, la.slot() * 4096 + GRANT_BYTES);
    let ma = b.metrics(A).unwrap();
    assert_eq!(
        (ma.udf_invocations, ma.udf_traps, ma.bytes_in),
        (1, 0, u64::from(na))
    );
    assert!(ma.fuel_consumed > 0);
    b.release(la).unwrap();
    b.release(lb).unwrap();
    assert_eq!(b.ring().leaked_leases(), 0);
}

// With both features enabled the Rust ring uses Wasmi. Keep an independent
// Wasmtime execution for comparing exact fuel in that configuration.
#[cfg(all(
    feature = "ring-host",
    feature = "component-host",
    not(target_arch = "wasm32")
))]
fn wasmtime_filter_cost(bytes: &[u8], image: &[u8], budget: u64) -> u64 {
    use wasmtime::{Config, Engine, Instance, Memory, MemoryType, Module, Store};
    let engine = Engine::new(Config::new().consume_fuel(true)).unwrap();
    let mut store = Store::new(&engine, ());
    let memory = Memory::new(&mut store, MemoryType::new(1, None).unwrap()).unwrap();
    memory.write(&mut store, 0, image).unwrap();
    let module = Module::new(&engine, bytes).unwrap();
    let instance = Instance::new(&mut store, &module, &[memory.into()]).unwrap();
    let filter = instance
        .get_typed_func::<u32, u32>(&mut store, FILTER_EXPORT)
        .unwrap();
    store.set_fuel(budget).unwrap();
    filter.call(&mut store, 0).unwrap();
    budget - store.get_fuel().unwrap()
}

// Add one to the value lane of an in-place (key, value) record.
const INCREMENT_WAT: &str = r#"
    (module (import "nexus" "ring" (memory 1))
      (func (export "filter") (param $grant i32) (result i32)
        (local $at i32)
        (local.set $at (i32.load (local.get $grant)))
        (v128.store (local.get $at)
          (i64x2.add (v128.load (local.get $at)) (v128.const i64x2 0 1)))
        (i32.load offset=4 (local.get $grant))))
"#;

#[test]
fn binary_and_text_filters_transform_the_same_records() {
    const FILTER_BUDGET: u64 = 1_000_000;
    let binary = wat::parse_str(INCREMENT_WAT).expect("binary filter");
    #[cfg(not(target_arch = "wasm32"))]
    {
        let native = vesper_nexus::interpreter::wasm_filter_text(INCREMENT_WAT.as_bytes()).unwrap();
        assert!(binary.starts_with(&native));
    }
    let mut broker = StreamFilterBroker::new(2, 4096).unwrap();
    for (tenant, source) in [(A, INCREMENT_WAT.as_bytes()), (B, binary.as_slice())] {
        broker.add_tenant(tenant, source, FILTER_BUDGET).unwrap();
        let lease = broker.lease(tenant).unwrap();
        for value in [0, 99, u64::MAX] {
            let n = fill(broker.payload_mut(&lease).unwrap(), &[(tenant, value)]);
            #[cfg(not(target_arch = "wasm32"))]
            let prior = broker.metrics(tenant).unwrap().fuel_consumed;
            let written = broker.apply(&lease, n, 1, 0).unwrap();
            assert_eq!(
                decode(broker.payload(&lease, written).unwrap()),
                [(tenant, value.wrapping_add(1))]
            );
            #[cfg(not(target_arch = "wasm32"))]
            {
                use vesper_nexus::interpreter::{OK, wasm_core};
                const OFFSET: std::ops::Range<usize> = 0..4;
                const LENGTH: std::ops::Range<usize> = 4..8;
                let mut image = vec![0; PAGE_BYTES];
                image[OFFSET].copy_from_slice(&GRANT_BYTES.to_le_bytes());
                image[LENGTH].copy_from_slice(&n.to_le_bytes());
                let payload = GRANT_BYTES as usize..(GRANT_BYTES + n) as usize;
                fill(&mut image[payload.clone()], &[(tenant, value)]);
                #[cfg(all(feature = "ring-host", feature = "component-host"))]
                let expected_cost = wasmtime_filter_cost(&binary, &image, FILTER_BUDGET);
                let result = wasm_core(&binary, FILTER_EXPORT, &[0], &mut image, FILTER_BUDGET);
                assert_eq!(result.status, OK);
                assert_eq!(result.value, u64::from(written));
                assert_eq!(&image[payload], broker.payload(&lease, written).unwrap());
                let cost = broker.metrics(tenant).unwrap().fuel_consumed - prior;
                if cfg!(feature = "ring-host") {
                    assert!((1..=FILTER_BUDGET).contains(&cost));
                    assert!((1..=FILTER_BUDGET).contains(&result.consumed));
                } else {
                    assert_eq!(result.consumed, cost);
                }
                #[cfg(all(feature = "ring-host", feature = "component-host"))]
                assert_eq!(result.consumed, expected_cost);
            }
        }
        broker.release(lease).unwrap();
    }
}

#[test]
fn over_budget_and_contract_violations_are_typed_errors() {
    let mut b = StreamFilterBroker::new(2, 1 << 16).unwrap();
    b.add_tenant(A, FILTER_THRESHOLD_WAT.as_bytes(), 500)
        .unwrap();
    // Returns a length past the grant.
    b.add_tenant(
        B,
        br#"(module (import "nexus" "ring" (memory 1))
              (func (export "filter") (param i32) (result i32) (i32.const 999999)))"#,
        1_000,
    )
    .unwrap();
    let records: Vec<(u64, u64)> = (0..2000).map(|i| (i, i)).collect();
    let la = b.lease(A).unwrap();
    let n = fill(b.payload_mut(&la).unwrap(), &records);
    assert_eq!(b.apply(&la, n, 1, 0), Err(FilterError::OutOfFuel));
    let lb = b.lease(B).unwrap();
    assert_eq!(
        b.apply(&lb, 16, 1, 0),
        Err(FilterError::GuestContract {
            returned: 999_999,
            byte_len: 16
        })
    );
    assert!(matches!(
        b.lease(A),
        Err(FilterError::Ring(vesper_nexus::ring::RingError::Exhausted))
    ));
    let cap = b.ring().payload_capacity();
    assert!(matches!(
        b.apply(&la, (cap / RECORD_BYTES + 1) * RECORD_BYTES, 1, 0),
        Err(FilterError::Ring(
            vesper_nexus::ring::RingError::PayloadTooLarge { .. }
        ))
    ));
    assert_eq!(b.metrics(A).unwrap().udf_traps, 1);
    assert_eq!(b.metrics(B).unwrap().udf_traps, 1);
    b.release(la).unwrap();
    b.release(lb).unwrap();
}

#[test]
fn foreign_and_leaked_leases() {
    let mut b1 = broker();
    let mut b2 = broker();
    let l = b1.lease(A).unwrap();
    assert!(b2.payload_mut(&l).is_err());
    let (l, e) = b2.release(l).unwrap_err();
    assert!(matches!(
        e,
        FilterError::Ring(vesper_nexus::ring::RingError::ForeignLease)
    ));
    b1.release(l).unwrap();
    let free = b1.ring().free_slots();
    drop(b1.lease(B).unwrap());
    assert_eq!(b1.ring().leaked_leases(), 1);
    assert_eq!(
        b1.ring().free_slots(),
        free - 1,
        "a leaked slot is not recycled"
    );
}

#[test]
fn host_steady_state_allocates_nothing() {
    let mut b = broker();
    let records: Vec<(u64, u64)> = (0..64).map(|i| (i, i * 3)).collect();
    let step = |b: &mut StreamFilterBroker, i: u64| {
        let tenant = if i.is_multiple_of(2) { A } else { B };
        let lease = b.lease(tenant).unwrap();
        let n = fill(b.payload_mut(&lease).unwrap(), &records);
        let w = b.apply(&lease, n, 0x0201, i).unwrap();
        let out = b.payload(&lease, w).unwrap();
        let first = u64::from_le_bytes(out[..8].try_into().unwrap());
        b.release(lease).unwrap();
        first
    };
    // Warm up the engine and first-call paths.
    for i in 0..64 {
        step(&mut b, i);
    }
    // The counter sees allocations on this thread.
    COUNTING.with(|c| c.set(true));
    drop(std::hint::black_box(Box::new(7u64)));
    COUNTING.with(|c| c.set(false));
    assert_eq!(ALLOCS.swap(0, Ordering::Relaxed), 1);
    COUNTING.with(|c| c.set(true));
    let mut sink = 0u64;
    for i in 0..10_000 {
        sink = sink.wrapping_add(step(&mut b, i));
    }
    COUNTING.with(|c| c.set(false));
    let allocs = ALLOCS.load(Ordering::Relaxed);
    assert!(sink > 0);
    assert_eq!(
        allocs, 0,
        "host-side steady state allocated {allocs} times in 10000 calls"
    );
    let (ma, mb) = (b.metrics(A).unwrap(), b.metrics(B).unwrap());
    assert_eq!(ma.udf_invocations + mb.udf_invocations, 10_064);

    // The same cycle on one ring per tenant. Measured in this test so the
    // two measurements never overlap on the shared counter.
    let mut r = vesper_nexus::TenantRings::new().unwrap();
    r.add_tenant(A, 8, 4096, FILTER_THRESHOLD_WAT.as_bytes(), 1_000_000)
        .unwrap();
    r.add_tenant(B, 8, 4096, FILTER_EVEN_DOUBLE_WAT.as_bytes(), 1_000_000)
        .unwrap();
    let step = |r: &mut vesper_nexus::TenantRings, i: u64| {
        let tenant = if i.is_multiple_of(2) { A } else { B };
        let lease = r.lease(tenant).unwrap();
        let n = fill(r.payload_mut(tenant, &lease).unwrap(), &records);
        let w = r.apply(tenant, &lease, n, 0x0201, i).unwrap();
        let out = r.payload(tenant, &lease, w).unwrap();
        let first = u64::from_le_bytes(out[..8].try_into().unwrap());
        r.release(tenant, lease).unwrap();
        first
    };
    for i in 0..64 {
        step(&mut r, i);
    }
    ALLOCS.store(0, Ordering::Relaxed);
    COUNTING.with(|c| c.set(true));
    let mut sink = 0u64;
    for i in 0..10_000 {
        sink = sink.wrapping_add(step(&mut r, i));
    }
    COUNTING.with(|c| c.set(false));
    let allocs = ALLOCS.load(Ordering::Relaxed);
    assert!(sink > 0);
    assert_eq!(
        allocs, 0,
        "per-tenant rings allocated {allocs} times in 10000 calls"
    );
    let (ma, mb) = (r.metrics(A).unwrap(), r.metrics(B).unwrap());
    assert_eq!(ma.udf_invocations + mb.udf_invocations, 10_064);
}

#[test]
fn partial_records_are_rejected_before_the_guest_runs() {
    let mut b = broker();
    let l = b.lease(A).unwrap();
    // A rejected record followed by one that would pass the filter: with
    // len = 17 the second record lies outside the published input.
    let n = fill(b.payload_mut(&l).unwrap(), &[(1, 5), (2, 500)]);
    assert_eq!(n, 32);
    assert_eq!(
        b.apply(&l, 17, 1, 0),
        Err(FilterError::UnalignedInput { len: 17 })
    );
    assert_eq!(b.metrics(A).unwrap().udf_invocations, 0);
    assert_eq!(
        decode(b.payload(&l, 32).unwrap()),
        vec![(1, 5), (2, 500)],
        "untouched"
    );
    b.release(l).unwrap();
}

#[test]
fn looping_start_function_is_bounded_by_the_call_budget() {
    const INIT_BUDGET: u64 = 10_000;
    let mut b = StreamFilterBroker::new(2, 4096).unwrap();
    let looping = br#"(module (import "nexus" "ring" (memory 1))
        (func $s (loop $l (br $l))) (start $s)
        (func (export "filter") (param i32) (result i32) (i32.const 0)))"#;
    assert_eq!(
        b.add_tenant(A, looping, INIT_BUDGET),
        Err(FilterError::InitOutOfFuel)
    );
    #[cfg(not(target_arch = "wasm32"))]
    {
        use vesper_nexus::interpreter::{OUT_OF_FUEL, wasm_core};
        let bytes = wat::parse_bytes(looping).unwrap();
        let mut image = vec![0; PAGE_BYTES];
        let result = wasm_core(&bytes, FILTER_EXPORT, &[0], &mut image, INIT_BUDGET);
        assert_eq!(result.status, OUT_OF_FUEL);
        assert_eq!(result.consumed, INIT_BUDGET);
    }
    // The broker still serves other tenants.
    b.add_tenant(B, FILTER_EVEN_DOUBLE_WAT.as_bytes(), 1_000_000)
        .unwrap();
    let l = b.lease(B).unwrap();
    let n = fill(b.payload_mut(&l).unwrap(), &[(2, 3)]);
    assert_eq!(b.apply(&l, n, 1, 0), Ok(16));
    b.release(l).unwrap();
}

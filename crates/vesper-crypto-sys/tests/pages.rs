//! The locked secret pages of `src/pages.rs`, through the C ABI Vesper uses
//! and through the Rust API Vault's `SecretSlot` uses.

use std::sync::Mutex;

use vesper_crypto_sys::pages::*;
use vesper_crypto_sys::{LENGTH, OK, live_handles};

/// The live-handle counters are process-wide, so tests that read them run
/// one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

/// Index of the `Pages` counter in `live_handles()`.
const PAGES_COUNTER: usize = 3;
/// Bytes of the secret used throughout.
const SECRET_LEN: usize = 48;

fn new_pages(len: u64, require_lock: u32) -> (*mut Pages, [u8; PAGES_FAIL_LEN]) {
    let mut fail = [0u8; PAGES_FAIL_LEN];
    let p = unsafe { vcr_pages_new(len, require_lock, fail.as_mut_ptr(), fail.len()) };
    (p, fail)
}

fn fail_kind(fail: &[u8; PAGES_FAIL_LEN]) -> u32 {
    u32::from_le_bytes(fail[..FAIL_KIND_BYTES].try_into().unwrap())
}

#[test]
fn pages_round_trip_and_count_handles() {
    let _g = SERIAL.lock().unwrap();
    let before = live_handles()[PAGES_COUNTER];
    let (p, _) = new_pages(SECRET_LEN as u64, 0);
    assert!(!p.is_null());
    assert_eq!(live_handles()[PAGES_COUNTER], before + 1);
    unsafe {
        assert_eq!(vcr_pages_info(p, INFO_LEN), SECRET_LEN as u64);
        assert_eq!(vcr_pages_info(p, INFO_PAGE_ALIGNED), 1);
        assert!(vcr_pages_info(p, INFO_MAPPED_LEN) >= SECRET_LEN as u64);
        assert_eq!(vcr_pages_all_zero(p), 1, "the OS zero-fills new pages");
        let secret: Vec<u8> = (1..=SECRET_LEN as u8).collect();
        assert_eq!(vcr_pages_write(p, 0, secret.as_ptr(), secret.len()), OK);
        assert_eq!(vcr_pages_all_zero(p), 0);
        let mut back = [0u8; SECRET_LEN];
        assert_eq!(vcr_pages_read(p, 0, back.as_mut_ptr(), back.len()), OK);
        assert_eq!(back.to_vec(), secret);
        // A window in the middle.
        let mut mid = [0u8; 4];
        assert_eq!(vcr_pages_read(p, 10, mid.as_mut_ptr(), mid.len()), OK);
        assert_eq!(mid.to_vec(), secret[10..14]);
        assert_eq!(vcr_pages_wipe(p), OK);
        assert_eq!(vcr_pages_all_zero(p), 1);
        vcr_pages_free(p);
        vcr_pages_free(std::ptr::null_mut());
    }
    assert_eq!(live_handles()[PAGES_COUNTER], before);
}

#[test]
fn out_of_range_copies_are_refused_untouched() {
    let _g = SERIAL.lock().unwrap();
    let (p, _) = new_pages(SECRET_LEN as u64, 0);
    let ones = [0xffu8; SECRET_LEN];
    unsafe {
        assert_eq!(vcr_pages_write(p, 1, ones.as_ptr(), ones.len()), LENGTH);
        assert_eq!(vcr_pages_write(p, u64::MAX, ones.as_ptr(), 1), LENGTH);
        assert_eq!(
            vcr_pages_all_zero(p),
            1,
            "a refused write changes no byte of the pages"
        );
        let mut out = [0xaau8; SECRET_LEN + 1];
        assert_eq!(vcr_pages_read(p, 0, out.as_mut_ptr(), out.len()), LENGTH);
        assert_eq!(
            out,
            [0xaau8; SECRET_LEN + 1],
            "a refused read writes nothing"
        );
        // The request, not the page-rounded mapping, bounds access.
        assert!(vcr_pages_info(p, INFO_MAPPED_LEN) > SECRET_LEN as u64);
        assert_eq!(
            vcr_pages_write(p, SECRET_LEN as u64, ones.as_ptr(), 1),
            LENGTH
        );
        vcr_pages_free(p);
    }
}

#[test]
fn failures_are_reported_in_the_record() {
    let _g = SERIAL.lock().unwrap();
    let before = live_handles()[PAGES_COUNTER];
    let (p, fail) = new_pages(0, 0);
    assert!(p.is_null());
    assert_eq!(fail_kind(&fail), FAIL_KIND_ZERO_SIZE);
    // An address-space-sized request cannot be mapped.
    let (p, fail) = new_pages(u64::MAX / 2, 0);
    assert!(p.is_null());
    assert_eq!(fail_kind(&fail), FAIL_KIND_MAP);
    // A record buffer that is too short is left alone.
    let mut short = [0x55u8; PAGES_FAIL_LEN - 1];
    let p = unsafe { vcr_pages_new(0, 0, short.as_mut_ptr(), short.len()) };
    assert!(p.is_null());
    assert_eq!(short, [0x55u8; PAGES_FAIL_LEN - 1]);
    assert_eq!(live_handles()[PAGES_COUNTER], before);
}

#[test]
fn rust_api_matches_the_abi_view() {
    let mut pages = Pages::new(SECRET_LEN).unwrap();
    assert_eq!(pages.len(), SECRET_LEN);
    assert!(pages.is_page_aligned());
    assert!(pages.mapped_len() >= SECRET_LEN);
    pages.bytes_mut().fill(0x5a);
    assert!(pages.bytes().iter().all(|b| *b == 0x5a));
    assert!(!pages.all_zero());
    pages.wipe();
    assert!(pages.all_zero());
    assert_eq!(Pages::new(0).err(), Some(PagesError::ZeroSize));
    // Lock status is a fact about the environment (RLIMIT_MEMLOCK); the two
    // views must agree on it either way.
    let mlock = pages.mlock();
    assert!(matches!(
        mlock,
        Protection::Applied | Protection::Failed { .. } | Protection::Unavailable
    ));
    let p: *const Pages = &pages;
    let code = unsafe { vcr_pages_info(p, INFO_MLOCK) };
    assert_eq!(
        code,
        match mlock {
            Protection::Applied => PROTECTION_APPLIED,
            Protection::Failed { .. } => PROTECTION_FAILED,
            Protection::Unavailable => PROTECTION_UNAVAILABLE,
        }
    );
}

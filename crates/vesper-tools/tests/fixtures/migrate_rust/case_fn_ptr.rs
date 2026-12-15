/// vesper-migrate: p in len n
#[no_mangle] pub extern "C" fn a(p: *const u8, n: usize) {}
/// vesper-migrate: p out len n nullable
#[no_mangle] pub extern "C" fn b(p: *mut u8, n: usize) {}
/// vesper-migrate: p inout
#[no_mangle] pub extern "C" fn c(p: *mut u32) {}
#[no_mangle] pub extern "C" fn d(p: *const u8) {}
/// vesper-migrate: q in
#[no_mangle] pub extern "C" fn e(p: *const u8) {}
/// vesper-migrate: p in len m
#[no_mangle] pub extern "C" fn f(p: *const u8, n: usize, m: usize) {}
/// vesper-migrate: p in
/// vesper-migrate: p out
#[no_mangle] pub extern "C" fn g(p: *const u8) {}
/// vesper-migrate: bogus
#[no_mangle] pub extern "C" fn h(p: *const u8) {}
/// vesper-migrate: p in len n nullable
#[no_mangle] pub extern "C" fn i(p: *const u8, n: usize) {}
#[no_mangle] pub extern "C" fn j(p: *const u8, q: *const u8) -> *const u8 {p}
/// vesper-migrate: p in nullable
/// vesper-migrate: q inout
#[no_mangle] pub extern "C" fn k(p: *const u8, q: *mut u8) {}

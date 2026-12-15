#[repr(C)] pub struct S { pub a: u32 }
/// vesper-migrate: p in
#[no_mangle] pub extern "C" fn a(p: *const S) {}
/// vesper-migrate: p out len n
#[no_mangle] pub extern "C" fn b(p: *mut S, n: usize) {}
#[no_mangle] pub extern "C" fn c(s: S) -> S { s }
#[no_mangle] pub extern "C" fn d(s: &S, t: &mut S) {}
pub struct Plain { pub a: u32 }
#[no_mangle] pub extern "C" fn e(s: &Plain) {}

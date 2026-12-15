#[no_mangle] pub extern "C" fn a(x: &u32) -> u32 { *x }
#[no_mangle] pub extern "C" fn b(x: &mut u32) {}
#[no_mangle] pub extern "C" fn c(x: &str) {}
#[no_mangle] pub extern "C" fn d(x: &[u8]) {}
#[no_mangle] pub extern "C" fn e(x: bool, y: f32, z: isize) {}
#[no_mangle] pub extern "C" fn f(x: Option<&u8>) {}
#[no_mangle] pub extern "C" fn g(cb: extern "C" fn(u32)) {}
#[no_mangle] pub extern "C" fn h(cb: fn(u32)) {}
#[no_mangle] pub unsafe extern "C" fn i(x: ...) {}

#[no_mangle] pub extern "C" fn a() -> u32 { 0 }
#[no_mangle] pub extern "C" fn b() -> bool { true }
#[no_mangle] pub extern "C" fn c() -> &'static str { "" }
#[no_mangle] pub extern "C" fn d() -> *const u8 { 0 as _ }
#[no_mangle] pub extern "C" fn e() -> Unknown { }
#[no_mangle] pub extern "C" fn f() -> () {}
#[no_mangle] pub extern "C" fn g() -> f64 { 0.0 }
#[no_mangle] pub extern "C" fn h<T>(x: T) {}
pub fn i() {}
pub extern "C" fn j() {}
#[no_mangle] extern "C" fn k() {}
#[no_mangle] pub extern "system" fn l() {}
#[no_mangle] pub async fn m() {}
#[no_mangle] pub const fn n() {}

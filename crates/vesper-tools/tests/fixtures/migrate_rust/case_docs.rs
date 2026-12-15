/// vesper-migrate: p in
/// not an annotation
//! inner doc
#[no_mangle] pub extern "C" fn a(p: *const u8) {}
/** vesper-migrate: p in */
#[no_mangle] pub extern "C" fn b(p: *const u8) {}
#[doc = "vesper-migrate: p in"]
#[no_mangle] pub extern "C" fn c(p: *const u8) {}

#[unsafe(no_mangle)] pub extern "C" fn f(value: u16) -> i64 { value as i64 }
/// vesper-migrate: data in len n
#[no_mangle] pub unsafe extern "C" fn g(data: *const u16, n: usize) {}
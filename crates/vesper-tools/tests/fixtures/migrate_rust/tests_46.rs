#[unsafe(no_mangle)] pub extern "C" fn f(value: u16) -> u64 { value as u64 }
/// vesper-migrate: data in len n
#[no_mangle] pub unsafe extern "C" fn g(data: *const u16, n: usize) {}
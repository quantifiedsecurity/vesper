#[unsafe(no_mangle)] pub extern "C" fn f(value: u8) -> u8 { value as u8 }
/// vesper-migrate: data in len n
#[no_mangle] pub unsafe extern "C" fn g(data: *const u8, n: usize) {}
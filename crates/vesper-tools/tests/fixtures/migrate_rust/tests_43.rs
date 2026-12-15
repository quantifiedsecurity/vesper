#[unsafe(no_mangle)] pub extern "C" fn f(value: usize) -> usize { value as usize }
/// vesper-migrate: data in len n
#[no_mangle] pub unsafe extern "C" fn g(data: *const usize, n: usize) {}
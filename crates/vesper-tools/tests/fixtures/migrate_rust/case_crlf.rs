#[repr(C)]
pub struct A { pub x: u32 }
#[no_mangle]
pub extern "C" fn f(a: &A) {}

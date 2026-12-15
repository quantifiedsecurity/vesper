#[repr(C)] pub struct B { pub a: bool, pub b: u8 }
#[no_mangle] pub extern "C" fn f(b: B) -> bool { true }

#[repr(u8)]
pub enum Mode { A = 1, B = 2, C = 255 }
#[repr(C)] pub struct S { pub m: Mode, pub n: u8 }
#[no_mangle] pub extern "C" fn f(m: Mode) -> Mode { m }

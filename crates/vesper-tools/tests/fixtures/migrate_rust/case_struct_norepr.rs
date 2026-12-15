pub struct N { pub x: u32 }
#[repr(Rust)] pub struct M { pub x: u32 }
#[repr(packed)] pub struct P { pub x: u32 }
#[repr(C, packed)] pub struct Q { pub x: u32, pub y: u8 }
#[repr(align(8))] pub struct R { pub x: u32 }
pub struct T(pub u32, pub u8);
pub struct U;

#[repr(C)] pub struct A { pub x: u8, pub y: u32, pub z: u16 }
#[repr(C)] pub struct B { pub x: u32, pub y: u32 }
#[repr(C)] pub struct C { pub a: [u8; 16], pub b: B, pub c: bool }
#[repr(C)] pub struct D { pub p: *const u8, pub n: usize }
#[repr(C)] pub struct E { pub f: f32, pub g: f64 }
#[repr(C)] pub struct F { pub i: i64, pub u: u64, pub h: isize }

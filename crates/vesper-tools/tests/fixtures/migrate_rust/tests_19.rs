pub fn inspect(#[allow(unused)] x: &[[u8; 4]; 2]) {}
         pub struct S { #[allow(dead_code)] pub x: u32, pub m: [[u8; 4]; 2] }
         #[repr(C)] pub enum Simple { #[allow(dead_code)] A, B }
         pub enum E { A { x: u32 } }
         pub fn visible() {}
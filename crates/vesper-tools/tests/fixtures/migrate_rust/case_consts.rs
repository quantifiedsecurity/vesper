pub const A: u32 = 1;
pub static B: u32 = 2;
pub trait T {}
pub union U { pub a: u32, pub b: f32 }
pub mod inner { pub fn f() {} }
mod hidden { pub fn g() {} }
pub mod out_of_line;
#[cfg(test)] mod tests { pub fn t() {} }
#[cfg(feature = "x")] pub fn gated() {}
#[derive(Debug)] pub struct D { pub x: u32 }
use std::fmt;
extern "C" { pub fn imported(x: u32) -> u32; }
macro_rules! m { () => {} }

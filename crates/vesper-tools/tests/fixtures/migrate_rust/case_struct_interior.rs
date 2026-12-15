use std::cell::Cell;
use std::sync::atomic::AtomicU32;
#[repr(C)] pub struct A { pub c: Cell<u32> }
#[repr(C)] pub struct B { pub a: AtomicU32 }
#[repr(C)] pub struct C { pub s: String, pub v: Vec<u8>, pub b: Box<u32> }
#[repr(C)] pub struct D { pub o: Option<u32>, pub r: Result<u8, u8> }

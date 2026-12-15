pub struct S { pub a: u32 }
impl S {
 pub fn get(&self) -> u32 { self.a }
 pub fn set(&mut self, v: u32) { self.a = v; }
 pub fn new(v: u32) -> S { S { a: v } }
 pub fn take(self) -> u32 { self.a }
 fn hidden(&self) {}
}
pub trait T { fn f(&self); }
impl T for S { fn f(&self) {} }

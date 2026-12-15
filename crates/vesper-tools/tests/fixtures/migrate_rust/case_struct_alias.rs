pub type Id = u32;
pub type Pair = (u32, u32);
type Private = u8;
pub type Again = Id;
#[repr(C)] pub struct A { pub i: Id, pub a: Again, pub p: Private }
#[repr(C)] pub struct B { pub p: Pair }
pub type Id = u64;

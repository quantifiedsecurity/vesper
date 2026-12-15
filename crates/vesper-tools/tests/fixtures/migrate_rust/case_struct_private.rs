#[repr(C)] pub struct A { x: u32, pub y: u32 }
#[repr(C)] struct Hidden { pub x: u32 }
#[repr(C)] pub struct B { pub h: Hidden }
#[repr(C)] pub struct G<T> { pub x: T }
#[repr(C)] pub struct L<'a> { pub x: &'a u8 }

pub enum Plain { A, B }
#[repr(C)] pub enum CC { A = 1 }
#[repr(C, u8)] pub enum Data { A(u32), B }
#[repr(u8)] pub enum Fields { A(u8) }
#[repr(transparent)] pub struct T(u32);

#[repr(i8)]
pub enum Mode { A = -128, B, C = 127 }
#[repr(i32)] pub enum W { X = -1, Y = 2147483647 }
#[repr(u64)] pub enum Big { Z = 18446744073709551615 }
#[repr(i64)] pub enum Lo { Z = -9223372036854775808 }

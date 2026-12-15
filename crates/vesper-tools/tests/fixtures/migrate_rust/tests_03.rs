pub struct S { pub items: Vec<u8> }
pub struct Unit;
impl Default for Unit { fn default() -> Self { Unit } }
struct Hidden;
impl Hidden { pub fn answer() -> u32 { 0 } }
#[repr(C)] pub struct Buffer { pub bytes: [u8; 1_024] }
#[repr(C)] pub struct Pair { pub data: crate::Buffer }
#[repr(u32)] pub enum E { A = 0b10_10u32, B = 0o17, C = 0x1_au32 }
impl Buffer { pub fn consume(other: Self) -> Self { other } }
const fn helper() -> u32 { 0 }
#[inline] pub const fn visible() -> u32 { 1 }
#[allow(dead_code)] #[doc = "look"] pub fn inspect(s: &crate::Buffer) {}
#[no_mangle] pub extern "C" fn string(text: &str) {}
#[no_mangle] pub extern "C" fn borrow(b: &bool) {}
#[no_mangle] pub extern "C" fn fl(f: &mut f64) {}
#[no_mangle] pub extern "C" fn en(e: &E) {}

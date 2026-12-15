pub struct In { pub a: u32, pub b: u32, pub c: u32 }
pub fn read(x: &In) -> u32 { x.a + x.b }
pub fn write(x: &mut In) { x.a = 1; }
pub fn both(x: &mut In) -> u32 { x.b = x.a; x.c }
pub fn whole(x: &In) -> &In { x }
pub fn nested(x: &mut In, y: &In) { x.a = y.b; }
pub fn sink(x: In) -> u32 { x.a }
pub fn none(x: &mut In) {}

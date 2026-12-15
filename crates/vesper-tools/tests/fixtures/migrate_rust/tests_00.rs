
        pub struct Holder { pub cell: std::cell::RefCell<u32> }
        pub struct Counter { pub n: std::sync::atomic::AtomicU64 }
        pub struct Inner { pub h: Holder }
        pub struct View<'a> { pub b: &'a [u8] }
        pub struct Pair<T> { pub a: T }
        pub struct Tup(pub u32);
        pub enum Data { A(u32), B }
        pub enum Plain { A, B }
        #[repr(i32)] pub enum Signed { A = -1 }
        #[repr(u8)] pub enum Wide { A = 300 }
        pub fn f1(h: &Holder) {}
        pub fn f2(c: &Counter) {}
        pub fn f3(i: &mut Inner) {}
        pub fn f4<'a>(v: &'a mut View<'a>) {}
        pub fn f5(v: &View<'_>) {}
        pub fn f6(x: &u32) -> &u32 { x }
        pub fn f7(x: &[u8]) -> Option<&u8> { x.first() }
        pub fn f8(p: *mut u32) {}
        pub fn f9(x: impl Fn()) {}
        pub fn f10(x: &dyn std::fmt::Debug) {}
        pub fn f11(x: Box<dyn Fn(u32)>) {}
        pub async fn f12() {}
        pub fn f13((a, b): (u32, u32)) {}
        pub fn f14(x: Pair<u32>) {}
        pub fn f15(x: Data) {}
        pub fn f16(x: Unknown) {}
        pub fn f17(x: &&u32) {}
        pub fn f18(x: Vec<&u32>) {}
        pub fn f19() -> *const u8 { std::ptr::null() }
        /// vesper-migrate: p sideways
        pub fn f20(p: *const u8) {}
        /// vesper-migrate: p inout
        pub fn f21(p: *const u8) {}
        /// vesper-migrate: p in len n
        pub fn f22(p: *const u8, m: usize) {}
        /// vesper-migrate: q in
        pub fn f23(p: u32) {}
        pub fn f24(x: Tup) {}
        pub fn f25(x: Plain) -> u32 { 0 }
        pub trait T {}
        pub static S: u32 = 0;
        

        pub struct R { pub p: &'static mut u32 }
        pub struct P { pub p: *mut u32 }
        pub struct V { pub v: Vec<&'static u8> }
        pub fn bump(s: &mut R) { *s.p += 1; }
        pub fn raw(s: &P) {}
    
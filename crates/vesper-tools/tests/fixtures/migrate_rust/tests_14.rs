
        pub type StaticRef = &'static u32;
        pub type Nested = StaticRef;
        pub type Parenthesized = (Nested);
        #[repr(C)] pub struct Holder { pub value: u32 }
        impl Holder {
            pub extern "C" fn receiver<'a: 'static>(&'a self) {}
        }
        #[no_mangle] pub extern "C" fn direct(p: &'static u32) {}
        #[no_mangle] pub extern "C" fn alias(p: Nested) {}
        #[no_mangle] pub extern "C" fn paren(p: Parenthesized) {}
        #[no_mangle] pub extern "C" fn bounded<'a: 'static>(p: &'a u32) {}
        #[no_mangle] pub extern "C" fn chain<'a: 'b, 'b: 'static>(p: &'a u32) {}
        #[no_mangle] pub extern "C" fn conservative<'a: 'b, 'b>(p: &'a u32) {}
        #[no_mangle] pub extern "C" fn free<'a>(p: &'a u32) {}
        #[no_mangle] pub extern "C" fn elided<'a: 'static>(p: &u32) {}
    
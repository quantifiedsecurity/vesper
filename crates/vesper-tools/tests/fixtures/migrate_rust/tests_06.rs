
        pub enum E { A, B }
        #[repr(u8)] pub enum TooLarge { A = 256 }
        #[no_mangle] pub extern "C" fn take(x: E) {}
        #[no_mangle] pub extern "C" fn give() -> E { E::A }
        #[no_mangle] pub extern "C" fn overflow() -> TooLarge { TooLarge::A }
    
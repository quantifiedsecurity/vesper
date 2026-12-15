
        pub mod a { pub type Word = u32; #[no_mangle] pub extern "C" fn fa(x: Word) -> Word { x } }
        pub mod b { pub type Word = u64; #[no_mangle] pub extern "C" fn fb(x: Word) -> Word { x } }
        pub type Single = u16;
        #[no_mangle] pub extern "C" fn fs(x: Single) -> Single { x }
    
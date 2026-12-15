
        pub extern "C" fn mangled(x: u32) -> u32 { x }
        #[no_mangle] pub extern "system" fn sys_abi(x: u32) -> u32 { x }
        #[no_mangle] pub extern "C" fn borrowed(x: &u32) -> u32 { *x }
        #[no_mangle] pub extern "C" fn sliced(x: &[u8]) -> u32 { 0 }
        #[no_mangle] pub extern "C" fn wide(x: isize) -> u32 { 0 }
        #[no_mangle] pub extern "C" fn float(x: f64) -> u32 { 0 }
        #[no_mangle] pub extern "C" fn ok(x: u32, y: bool) -> i64 { 0 }
        
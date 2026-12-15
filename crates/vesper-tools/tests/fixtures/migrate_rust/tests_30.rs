
        type Bytes = [u8; 4];
        #[no_mangle] pub extern "C" fn array(a: &Bytes) {}
        #[no_mangle] pub extern "C" fn generic(a: Option<[u8; 4]>) {}
        #[no_mangle] pub extern "C" fn by_value(a: Bytes) {}
        #[no_mangle] pub extern "C" fn supported(a: u32) -> u32 { a }
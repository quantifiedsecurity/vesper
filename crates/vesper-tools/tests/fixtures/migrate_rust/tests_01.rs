
        #[repr(C)] pub struct Pair { pub lo: u32, pub hi: u32 }
        pub struct Loose { pub lo: u32 }
        /// vesper-migrate: out out
        #[no_mangle] pub unsafe extern "C" fn raw_out(out: *mut Pair) {}
        /// vesper-migrate: key in
        #[no_mangle] pub unsafe extern "C" fn raw_in(key: *const u64) -> u64 { 0 }
        #[no_mangle] pub extern "C" fn by_ref(p: &mut Pair, n: &u32) {}
        #[no_mangle] pub extern "C" fn loose(p: &mut Loose) {}
        #[no_mangle] pub extern "C" fn keep(p: &'static u32) {}
        /// vesper-migrate: a inout
        /// vesper-migrate: b in
        #[no_mangle] pub unsafe extern "C" fn alias(a: *mut u32, b: *const u32) {}
        /// vesper-migrate: a out len n
        #[no_mangle] pub unsafe extern "C" fn out_slice(a: *mut u32, n: usize) {}
        /// vesper-migrate: a out
        #[no_mangle] pub unsafe extern "C" fn const_out(a: *const u32) {}
        /// vesper-migrate: a inout
        #[no_mangle] pub unsafe extern "C" fn opaque(a: *mut core::ffi::c_void) {}
        
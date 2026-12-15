
        #[repr(C)] pub struct Pair { pub lo: u32, pub hi: u32 }
        /// vesper-migrate: out out nullable
        #[no_mangle] pub unsafe extern "C" fn maybe_out(out: *mut u32) -> i32 { 0 }
        /// vesper-migrate: pairs in len n
        #[no_mangle] pub unsafe extern "C" fn pairs(pairs: *const Pair, n: usize) -> u64 { 0 }
        /// vesper-migrate: data in len n nullable
        #[no_mangle] pub unsafe extern "C" fn maybe_bytes(data: *const u8, n: usize) -> u32 { 0 }
        /// vesper-migrate: data in nullable len n
        #[no_mangle] pub unsafe extern "C" fn misordered(data: *const u8, n: usize) -> u32 { 0 }
        
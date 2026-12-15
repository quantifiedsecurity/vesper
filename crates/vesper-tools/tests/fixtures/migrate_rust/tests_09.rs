
        #[cfg(unix)] pub fn os_name() -> u32 { 1 }
        #[cfg(windows)] pub fn os_name() -> u32 { 2 }
        #[cfg(feature = "x")] #[no_mangle] pub extern "C" fn gated(x: u32) -> u32 { x }
        #[cfg_attr(unix, no_mangle)] pub extern "C" fn maybe(x: u32) -> u32 { x }
        #[cfg(unix)] pub mod unix_only { pub fn f() {} }
        pub struct S { pub a: u32 }
        impl S { #[cfg(test)] pub fn probe(&self) -> u32 { self.a } }
    
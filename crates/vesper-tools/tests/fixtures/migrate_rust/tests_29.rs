#[cfg(test)] mod tests { #[test] fn smoke() {} }
        mod private { #[allow(dead_code)] pub fn hidden() {} }
        #[cfg(feature = "optional")] pub mod optional { #[inline] pub fn conditional() {} }
        pub fn visible() {}
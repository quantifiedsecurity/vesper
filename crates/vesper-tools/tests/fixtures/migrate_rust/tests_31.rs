#![allow(dead_code)]
         #![cfg_attr(test, allow(unused))]
         fn helper<T>(x: T) where T: Copy {}
         pub fn bounded<T>(x: T) where T: Copy + Fn(u32) {}
         pub fn inspect(values: &[(u32, u32); 2]) {}
         pub fn grouped(values: &[(u8); 4]) {}
         pub fn visible() {}
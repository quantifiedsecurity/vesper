pub(crate) fn helper() {}
            pub(in crate) mod internal { pub fn hidden() {} }
            #[doc = "vesper-migrate: p in"]
            #[no_mangle]
            pub unsafe extern "C" fn forward(p: *const u32) {}
            #[no_mangle]
            #[doc = r#"vesper-migrate: p in"#]
            pub unsafe extern "C" fn raw(p: *const u32) {}
            pub struct S { pub(crate) items: [u8; 4] }
            pub fn fill(s: &mut S) { s.items.fill_with::<_>(|| 0); }
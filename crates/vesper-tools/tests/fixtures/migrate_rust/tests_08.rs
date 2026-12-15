
        #[repr(C, align(16))] pub struct A { pub x: u32 }
        #[repr(C, packed)] pub struct B { pub a: u8, pub x: u32 }
        #[repr(C)] #[repr(packed(2))] pub struct D { pub x: u32 }
        #[repr(transparent)] pub struct T { pub x: u32 }
        #[repr(C)] pub struct Ok1 { pub x: u32 }
    
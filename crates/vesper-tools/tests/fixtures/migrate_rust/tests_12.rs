pub struct Outer { pub items: Vec<Inner> }
         pub struct Inner { pub x: u32 }
         pub struct Missing { pub h: Hidden }
         struct Hidden;
         pub type Count = u32;
         pub type Index = Count;
         pub fn make() -> Option<Index> { None }
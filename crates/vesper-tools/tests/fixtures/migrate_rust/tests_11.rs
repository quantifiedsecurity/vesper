pub struct Inner { pub b: Option<Bad> }
         pub struct Bad { pub h: Missing }
         struct Private;
         pub type Alias = u32;
         pub type Values = [Alias; 2];
         pub fn foo() -> Vec<Values> { unimplemented!() }
         pub fn opaque(x: Option<Private>) {}
         pub fn opaque_result() -> Option<Private> { None }
         pub fn good() {}
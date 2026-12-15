pub mod outer { pub mod inner; pub fn o() {} }
mod private { pub mod hidden; }
#[cfg(test)] mod tests;

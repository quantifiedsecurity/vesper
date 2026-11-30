use cranelift_codegen::settings::{self, Configurable};
use vesper_native_link::module::Jit;

pub fn new() -> Jit {
    let mut flags = settings::builder();
    flags.set("use_colocated_libcalls", "false").unwrap();
    flags.set("is_pic", "false").unwrap();
    let isa = cranelift_native::builder()
        .unwrap()
        .finish(settings::Flags::new(flags))
        .unwrap();
    Jit::new(isa, Default::default())
}

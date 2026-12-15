// The private dispatch task retains naga for intentionally unsupported
// and unchecked modules. Require Vesper for every checked module.
pub fn spirv(source: &str, entry: &str) -> Vec<u8> {
    match (source, entry) {
        (include_str!("add.wgsl"), "add") => {
            include_bytes!("../../src/shaders/spirv/add.spv").to_vec()
        }
        (include_str!("clamp.wgsl"), "m") => {
            include_bytes!("../../src/shaders/spirv/clamp.spv").to_vec()
        }
        (include_str!("nested.wgsl"), "nested") => {
            include_bytes!("../../src/shaders/spirv/nested.spv").to_vec()
        }
        _ => panic!("missing checked shader {entry}"),
    }
}

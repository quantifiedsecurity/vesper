//! Installed by the WGSL acceptance task in a private GPU test package.
use vesper_gpu_compute::test_context;

#[test]
fn short_circuit_skips_storage_writes() {
    let ctx = test_context().expect("the dispatch test requires Vulkan");
    let shader = include_bytes!("../src/shaders/spirv/short_circuit.spv");
    // SAFETY: the task validates this compute-only shader with spirv-val.
    // It has one storage binding and no immediate block.
    let kernel = unsafe { ctx.kernel_from_spirv(shader, "short_circuit", 1, 0) }.unwrap();
    let counts = ctx.buffer_from(&[0u32; 8]).unwrap();
    let mut rec = ctx.record().unwrap();
    rec.dispatch(&kernel, &[&counts], &[], [1, 1, 1]).unwrap();
    rec.submit().unwrap().wait().unwrap();
    assert_eq!(counts.to_u32().unwrap(), [0, 0, 1, 1, 2, 2, 4, 1234]);
}

//! The Vulkan runtime: timeline-ordered submissions, the submission
//! obligation, bounds clamping and typed argument errors. The kernels here
//! are compiled from WGSL by the test support compiler (`tests/spirv.rs`
//! covers the interface reader without a device).
#[path = "support/wgsl.rs"]
mod wgsl;

use vesper_gpu_compute::shader::ShaderError;
use vesper_gpu_compute::{Context, GpuError, leaked_submissions, test_context};

/// A pipeline for test modules validated before dispatch.
fn kernel(
    ctx: &Context,
    spirv: &[u8],
    entry: &str,
    bindings: u32,
    immediate_bytes: u32,
) -> Result<vesper_gpu_compute::Kernel, GpuError> {
    // SAFETY: naga validated the WGSL or the Vesper acceptance task checked
    // these compute-only, storage-buffer modules with spirv-val for Vulkan 1.2.
    unsafe { ctx.kernel_from_spirv(spirv, entry, bindings, immediate_bytes) }
}

const ADD: &str = include_str!("support/add.wgsl");

#[test]
fn tensor_transfers_preserve_float_bits_and_reject_out_of_range_batches() {
    let Some(ctx) = test_context() else { return };
    let patterns = [
        0,
        0x8000_0000,
        1,
        0x7f80_0000,
        0xff80_0000,
        0x7fc1_2345,
        0x7f81_2345,
    ];
    let bits: Vec<u32> = patterns.into_iter().cycle().take(2051).collect();
    let values: Vec<f32> = bits.iter().copied().map(f32::from_bits).collect();
    let mut buffer = ctx.buffer_from_floats(&values).unwrap();
    assert_eq!(buffer.to_u32().unwrap(), bits);
    assert!(matches!(
        buffer.write_floats(1, &values),
        Err(GpuError::Shape(_))
    ));
    assert_eq!(buffer.to_u32().unwrap(), bits);
    let mut actual = vec![1.0; values.len()];
    assert!(matches!(
        buffer.read_floats(u64::MAX, &mut actual),
        Err(GpuError::Shape(_))
    ));
    assert!(actual.iter().all(|&f| f == 1.0));
    let n = values.len() - 1;
    buffer.write_floats(1, &values[..n]).unwrap();
    buffer.read_floats(1, &mut actual[..n]).unwrap();
    assert_eq!(
        actual[..n]
            .iter()
            .copied()
            .map(f32::to_bits)
            .collect::<Vec<_>>(),
        bits[..n]
    );
}

#[test]
fn word_readback_matches_bytes_and_refuses_partial_results() {
    let Some(ctx) = test_context() else { return };
    let bytes: Vec<u8> = (0..16388).map(|i| (i * 73 + 17) as u8).collect();
    let buffer = ctx.buffer_from(&bytes).unwrap();
    for offset in 0..=3 {
        for len in [0, 1, 1023, 1024, 1025, 4096] {
            let mut words = vec![0; len];
            buffer.read_words(offset as u64, &mut words).unwrap();
            for (word, chunk) in words.iter().zip(bytes[offset..].as_chunks::<4>().0) {
                assert_eq!(*word, u32::from_le_bytes(*chunk));
            }
        }
    }
    buffer.read_words(buffer.len(), &mut []).unwrap();
    for offset in [5, buffer.len(), u64::MAX] {
        let mut words = vec![u32::MAX; 4096];
        assert!(matches!(
            buffer.read_words(offset, &mut words),
            Err(GpuError::Shape(_))
        ));
        assert!(words.iter().all(|&word| word == u32::MAX));
    }
}

#[test]
fn rejected_push_constants_leave_the_recorder_usable() {
    let Some(ctx) = test_context() else { return };
    let kernel = kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 2, 8).unwrap();
    let a = ctx.buffer_from(&[0u32, 1]).unwrap();
    let b = ctx.buffer(8).unwrap();
    let mut rec = ctx.record().unwrap();
    for words in [&[][..], &[2], &[2, 1, 0], &[0; 33]] {
        assert!(matches!(
            rec.dispatch(&kernel, &[&a, &b], words, [1, 1, 1]),
            Err(GpuError::Shape(_))
        ));
    }
    rec.dispatch(&kernel, &[&a, &b], &[2, 0xffff_fffe], [1, 1, 1])
        .unwrap();
    rec.submit().unwrap().wait().unwrap();
    assert_eq!(b.to_u32().unwrap(), [0xffff_fffe, u32::MAX]);
}

#[test]
fn chained_submissions_complete_in_timeline_order() {
    let Some(ctx) = test_context() else { return };
    let kernel = kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 2, 8).unwrap();
    let n = 1000u32;
    let a = ctx.buffer_from(&(0..n).collect::<Vec<u32>>()).unwrap();
    let b = ctx.buffer((n * 4) as u64).unwrap();
    let c = ctx.buffer((n * 4) as u64).unwrap();
    let start = ctx.issued_value();
    let mut r1 = ctx.record().unwrap();
    r1.dispatch(&kernel, &[&a, &b], &[n, 10], [16, 1, 1])
        .unwrap();
    let s1 = r1.submit().unwrap();
    // Recorded and submitted before s1 is waited for: the timeline wait
    // makes it observe s1's writes.
    let mut r2 = ctx.record().unwrap();
    r2.dispatch(&kernel, &[&b, &c], &[n, 100], [16, 1, 1])
        .unwrap();
    let s2 = r2.submit().unwrap();
    assert_eq!(s1.value(), start + 1);
    assert_eq!(s2.value(), start + 2);
    let done2 = s2.wait().unwrap();
    assert_eq!(done2.value, start + 2);
    assert!(s1.is_complete().unwrap());
    s1.wait().unwrap();
    assert!(ctx.completed_value().unwrap() >= start + 2);
    assert_eq!(
        c.to_u32().unwrap(),
        (0..n).map(|i| i + 110).collect::<Vec<u32>>()
    );
}

#[test]
fn a_dropped_submission_is_counted_and_still_completes() {
    let Some(ctx) = test_context() else { return };
    let kernel = kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 2, 8).unwrap();
    let a = ctx.buffer_from(&[1u32, 2, 3, 4]).unwrap();
    let b = ctx.buffer(16).unwrap();
    let before = leaked_submissions();
    {
        let mut rec = ctx.record().unwrap();
        rec.dispatch(&kernel, &[&a, &b], &[4, 1], [1, 1, 1])
            .unwrap();
        #[allow(unused_must_use)]
        {
            rec.submit().unwrap();
        }
    }
    assert_eq!(leaked_submissions(), before + 1);
    assert_eq!(b.to_u32().unwrap(), vec![2, 3, 4, 5]);
}

/// `mem::forget` on a submission ends its borrows without running its
/// destructor. The submission's command buffer still owns references to every
/// buffer and kernel it bound, so dropping the Rust handles frees nothing
/// the device may use, and host reads wait for the device.
#[test]
fn a_forgotten_submission_keeps_its_resources_alive() {
    let Some(ctx) = test_context() else { return };
    let kernel = kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 2, 8).unwrap();
    let n = 1 << 16;
    let a = ctx.buffer_from(&vec![5u32; n as usize]).unwrap();
    let b = ctx.buffer((n * 4) as u64).unwrap();
    let mut rec = ctx.record().unwrap();
    for _ in 0..64 {
        rec.dispatch(&kernel, &[&a, &b], &[n, 1], [n / 64, 1, 1])
            .unwrap();
    }
    std::mem::forget(rec.submit().unwrap());
    // Reading waits for the device instead of racing its writes.
    assert!(b.to_u32().unwrap().iter().all(|v| *v == 6));
    drop(a);
    drop(kernel);
    drop(b);
    // The context still works.
    let c = ctx.buffer_from(&[1u32]).unwrap();
    assert_eq!(c.to_u32().unwrap(), vec![1]);
}

#[test]
fn out_of_bounds_kernel_accesses_are_clamped() {
    let Some(ctx) = test_context() else { return };
    let wild = include_str!("support/clamp.wgsl");
    let kernel = kernel(&ctx, &wgsl::spirv(wild, "m"), "m", 1, 0).unwrap();
    let b = ctx.buffer(16).unwrap();
    let mut rec = ctx.record().unwrap();
    rec.dispatch(&kernel, &[&b], &[], [1, 1, 1]).unwrap();
    rec.submit().unwrap().wait().unwrap();
    // The Restrict policy clamps the index to the last element.
    assert_eq!(b.to_u32().unwrap(), vec![0, 0, 0, 7]);
}

#[test]
fn nested_indices_clamp_before_read_modify_write() {
    let Some(ctx) = test_context() else { return };
    let shader = wgsl::spirv(include_str!("support/nested.wgsl"), "nested");
    let kernel = kernel(&ctx, &shader, "nested", 1, 0).unwrap();
    let data = ctx.buffer_from(&[u32::MAX, 0, 11, 7]).unwrap();
    let mut rec = ctx.record().unwrap();
    rec.dispatch(&kernel, &[&data], &[], [1, 1, 1]).unwrap();
    rec.submit().unwrap().wait().unwrap();
    // The same index clamps to 2 in scratch, 1 in pairs and 1 in both
    // dimensions of the storage array. The first record is still distinct.
    assert_eq!(data.to_u32().unwrap(), vec![u32::MAX, 26, 11, 11]);
}

/// A module with no bounds checks of its own, as a caller may supply: the
/// device's `robustBufferAccess` discards the out-of-bounds write, so a
/// buffer next to the target keeps its contents.
#[test]
fn unchecked_out_of_bounds_writes_are_discarded() {
    let Some(ctx) = test_context() else { return };
    let wild = "@group(0) @binding(0) var<storage, read_write> b: array<u32>;
        @compute @workgroup_size(1) fn m() { b[1000000u] = 7u; b[4u] = 9u; }";
    let kernel = kernel(&ctx, &wgsl::spirv_unbounded(wild, "m"), "m", 1, 0).unwrap();
    let b = ctx.buffer(16).unwrap();
    let next = ctx.buffer_from(&[1u32, 2, 3, 4]).unwrap();
    let mut rec = ctx.record().unwrap();
    rec.dispatch(&kernel, &[&b], &[], [1, 1, 1]).unwrap();
    rec.submit().unwrap().wait().unwrap();
    assert_eq!(b.to_u32().unwrap(), vec![0, 0, 0, 0]);
    assert_eq!(next.to_u32().unwrap(), vec![1, 2, 3, 4]);
}

#[test]
fn runtime_arguments_are_validated() {
    let Some(ctx) = test_context() else { return };
    let info = ctx.info().clone();
    eprintln!("device: {info:?}");
    assert!(info.api_version >= (1, 2, 0));
    assert_eq!(
        ctx.buffer(0).unwrap_err(),
        GpuError::Shape("zero-sized buffer")
    );
    assert_eq!(
        ctx.buffer(1 << 40).unwrap_err(),
        GpuError::Limit("buffer size")
    );
    let mut b = ctx.buffer(6).unwrap();
    assert_eq!(b.len(), 8);
    assert!(b.write(4, &[1u32, 2]).is_err());
    let mut two = [0u32; 3];
    assert!(b.read(0, &mut two).is_err());
    assert!(matches!(
        kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 3, 8),
        Err(GpuError::Shader(ShaderError::Interface(_)))
    ));
    assert!(matches!(
        kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 2, 4),
        Err(GpuError::Shader(ShaderError::Interface(_)))
    ));
    assert!(matches!(
        kernel(&ctx, &wgsl::spirv(ADD, "add"), "missing", 2, 8),
        Err(GpuError::Shader(ShaderError::EntryPoint(_)))
    ));
    let kernel = kernel(&ctx, &wgsl::spirv(ADD, "add"), "add", 2, 8).unwrap();
    let other = Context::new().unwrap();
    let foreign = other.buffer(16).unwrap();
    let a = ctx.buffer(16).unwrap();
    let mut rec = ctx.record().unwrap();
    assert_eq!(
        rec.dispatch(&kernel, &[&a, &foreign], &[4, 1], [1, 1, 1]),
        Err(GpuError::ForeignObject)
    );
    assert!(rec.dispatch(&kernel, &[&a], &[4, 1], [1, 1, 1]).is_err());
    assert!(rec.dispatch(&kernel, &[&a, &b], &[4], [1, 1, 1]).is_err());
    assert!(
        rec.dispatch(&kernel, &[&a, &b], &[4, 1], [0, 1, 1])
            .is_err()
    );
    assert!(
        rec.dispatch(&kernel, &[&a, &b], &[4, 1], [70_000, 1, 1])
            .is_err()
    );
    assert_eq!(rec.dispatches(), 0);
    // An unsubmitted recording is simply dropped.
    drop(rec);
    b.write(0, &[1u32, 2]).unwrap();
}

//! Count host allocations in an isolated test binary. Driver-internal
//! allocations do not go through Rust's global allocator.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use vesper_ignis_vulkan::scene::{Instance, Renderer, Scene, SceneConfig, Triangle};

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
struct Counting;

// SAFETY: forward the allocator contract, only counting successful paths
// through the allocation entry point (including default realloc).
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller supplied a valid layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: the same allocator produced this block for this layout.
        unsafe { System.dealloc(p, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const TIMEOUT_NS: u64 = 30_000_000_000;
const STEPS: usize = 64;

#[test]
fn steady_state_submission_retirement_and_readback_do_not_allocate() {
    let Some(device) = common::device() else {
        return;
    };
    let leaks = vesper_ignis_vulkan::leaked_owners();
    let scene = Scene::new(
        &[Instance {
            position: [0., 0., 0.5],
            velocity: [0.01, 0., 0.],
            first: 0,
            count: 1,
            occluder: true,
        }],
        &[Triangle {
            vertices: [[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0., 0.5, 0.]],
            albedo: [0., 1., 0.],
        }],
    )
    .unwrap();
    let config = SceneConfig::new(17, 9, 1, 1);
    let mut renderer = Renderer::new(&device, config).unwrap();
    let mut tick = |time| {
        let frame = renderer.submit(&scene, time).unwrap();
        renderer.wait(frame, TIMEOUT_NS).unwrap();
        std::hint::black_box(renderer.pixels(frame).unwrap());
        assert!(renderer.visible(frame, 0).unwrap());
    };
    for _ in 0..config.slots {
        tick(0.);
    }
    let before = ALLOCATIONS.load(Ordering::SeqCst);
    for i in 0..STEPS {
        tick(i as f32);
    }
    let after = ALLOCATIONS.load(Ordering::SeqCst);
    assert_eq!(after - before, 0);
    // Shutdown must drain an outstanding final use of each slot.
    let first = renderer.submit(&scene, 0.).unwrap();
    let second = renderer.submit(&scene, 1.).unwrap();
    let mut other = Renderer::new(&device, config).unwrap();
    let own = other.submit(&scene, 0.).unwrap();
    assert_eq!(
        other.wait(first, 0),
        Err(vesper_ignis_vulkan::VulkanError::StaleFrame)
    );
    assert_eq!(
        renderer.wait(own, 0),
        Err(vesper_ignis_vulkan::VulkanError::StaleFrame)
    );
    assert_eq!(
        renderer.pixels(second),
        Err(vesper_ignis_vulkan::VulkanError::Pending)
    );
    drop(other);
    drop(renderer);
    let caps = device.info().native;
    if caps.mesh_shader
        && caps.ray_query
        && (caps.descriptor_heap || caps.descriptor_buffer)
        && std::env::var_os("VESPER_IGNIS_SLANG_WASM").is_some()
    {
        let compiler = vesper_ignis_vulkan::scene::Compiler::from_env().unwrap();
        let mut native = Renderer::native(&device, config, &compiler, true).unwrap();
        let mut frame = |t| {
            let receipt = native.submit(&scene, t).unwrap();
            native.wait(receipt, TIMEOUT_NS).unwrap();
            std::hint::black_box(native.pixels(receipt).unwrap());
        };
        for _ in 0..config.slots {
            frame(0.);
        }
        let before = ALLOCATIONS.load(Ordering::SeqCst);
        for i in 0..STEPS {
            frame(i as f32);
        }
        assert_eq!(ALLOCATIONS.load(Ordering::SeqCst) - before, 0);
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("VESPER_IGNIS_VULKAN_REQUIRE_PRESENT").is_some()
        && std::env::var_os("DISPLAY").is_some()
    {
        check_presentation(&device, &scene, config);
    }
    common::assert_clean(&device);
    assert_eq!(vesper_ignis_vulkan::leaked_owners(), leaks);
}

// Keep this in the same test so the harness cannot run anything else on the
// counting allocator while the window is presenting.
#[cfg(target_os = "linux")]
fn check_presentation(device: &vesper_ignis_vulkan::Device, scene: &Scene, config: SceneConfig) {
    use vesper_ignis_vulkan::{Swapchain, SwapchainDesc, VulkanError, XcbWindow};
    let window = XcbWindow::open(None, config.width, config.height).unwrap();
    let mut chain = Swapchain::new(device, &window, SwapchainDesc::default()).unwrap();
    let mut renderer = Renderer::for_presentation(device, config).unwrap();
    let mut tick = |time| {
        let frame = renderer.submit(scene, time).unwrap();
        renderer.wait(frame, TIMEOUT_NS).unwrap();
        assert!(matches!(
            renderer.pixels(frame),
            Err(VulkanError::Unsupported(_))
        ));
        renderer.present(frame, &mut chain).unwrap();
    };
    for _ in 0..config.slots {
        tick(0.);
    }
    let before = ALLOCATIONS.load(Ordering::SeqCst);
    for i in 0..STEPS {
        tick(i as f32);
    }
    let after = ALLOCATIONS.load(Ordering::SeqCst);
    assert_eq!(after - before, 0);
    assert_eq!(chain.presents(), (STEPS + config.slots) as u64);
    drop(renderer);
    chain.destroy();
    window.destroy();
}

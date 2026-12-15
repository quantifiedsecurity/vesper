//! Opt in under a Wayland compositor. GTK owns the connection, while WSI
//! gets a dedicated surface so GDK never attaches a competing buffer.
#![cfg(target_os = "linux")]

mod common;

use libloading::Library;
use std::ffi::{c_int, c_void};
use vesper_ignis_vulkan::scene::{Renderer, Scene, SceneConfig};
use vesper_ignis_vulkan::{Device, DeviceConfig, Swapchain, SwapchainDesc};

type Object = *mut c_void;
type GetHandle = unsafe extern "C" fn(Object) -> Object;
type Constructor = unsafe extern "C" fn(Object, u32, *const c_void, ...) -> Object;

const CREATE_SURFACE: u32 = 0;
const DESTROY_SURFACE: u32 = 0;
const EXTENT: (u32, u32) = (64, 48);
const FRAME_TIMEOUT_NS: u64 = 30_000_000_000;

#[test]
fn gtk_wayland_viewport() {
    if std::env::var_os("VESPER_IGNIS_VULKAN_REQUIRE_WAYLAND").is_none() {
        return;
    }
    assert_eq!(std::env::var("GDK_BACKEND").as_deref(), Ok("wayland"));
    let device = Device::new(&DeviceConfig::from_env()).unwrap();
    assert!(device.info().wayland_presentation);
    // SAFETY: these are the GTK 4 and libwayland-client public C signatures.
    // GTK registers process-lifetime GTypes, so keep it loaded through exit.
    // Marshal the two core Wayland requests exactly as the protocol stubs do.
    unsafe {
        let gtk = Box::leak(Box::new(Library::new("libgtk-4.so.1").unwrap()));
        let wl = Library::new("libwayland-client.so.0").unwrap();
        let init = gtk
            .get::<unsafe extern "C" fn() -> c_int>(b"gtk_init_check")
            .unwrap();
        assert_ne!(init(), 0);
        let gdk = gtk
            .get::<unsafe extern "C" fn() -> Object>(b"gdk_display_get_default")
            .unwrap()();
        assert!(!gdk.is_null());
        let display = gtk
            .get::<GetHandle>(b"gdk_wayland_display_get_wl_display")
            .unwrap()(gdk);
        let compositor = gtk
            .get::<GetHandle>(b"gdk_wayland_display_get_wl_compositor")
            .unwrap()(gdk);
        assert!(!display.is_null() && !compositor.is_null());
        let interface = *wl.get::<*const c_void>(b"wl_surface_interface").unwrap();
        let create = wl
            .get::<Constructor>(b"wl_proxy_marshal_constructor")
            .unwrap();
        let surface = create(
            compositor,
            CREATE_SURFACE,
            interface,
            std::ptr::null_mut::<c_void>(),
        );
        assert!(!surface.is_null());
        let mut chain = Swapchain::from_wayland(
            &device,
            display.cast(),
            surface.cast(),
            EXTENT,
            SwapchainDesc::default(),
        )
        .unwrap();
        let scene = Scene::new(&[], &[]).unwrap();
        let mut renderer =
            Renderer::for_presentation(&device, SceneConfig::new(EXTENT.0, EXTENT.1, 1, 1))
                .unwrap();
        let frame = renderer.submit(&scene, 0.0).unwrap();
        renderer.wait(frame, FRAME_TIMEOUT_NS).unwrap();
        renderer.present(frame, &mut chain).unwrap();
        assert_eq!(chain.presents(), 1);
        if let Some(dir) = std::env::var_os("VESPER_IGNIS_SCENE") {
            compare_wayland_frame(&device, &scene, std::path::Path::new(&dir));
        }
        if std::env::var_os("VESPER_IGNIS_VULKAN_REQUIRE_DMA_BUF").is_some() {
            let picture = gtk
                .get::<unsafe extern "C" fn() -> Object>(b"gtk_picture_new")
                .unwrap()();
            let sink = gtk.get::<GetHandle>(b"g_object_ref_sink").unwrap();
            let release = gtk
                .get::<unsafe extern "C" fn(Object)>(b"g_object_unref")
                .unwrap();
            let current = gtk.get::<GetHandle>(b"gtk_picture_get_paintable").unwrap();
            sink(picture);
            let frame = Renderer::dma_buf(
                &device,
                SceneConfig::new(EXTENT.0, EXTENT.1, 1, 1),
                &scene,
                0.,
                None,
                FRAME_TIMEOUT_NS,
            )
            .unwrap();
            frame.set_picture(picture).unwrap();
            assert!(!current(picture).is_null());
            release(picture);
        }
        drop(renderer);
        chain.destroy();
        wl.get::<unsafe extern "C" fn(Object, u32, ...)>(b"wl_proxy_marshal")
            .unwrap()(surface, DESTROY_SURFACE);
        wl.get::<unsafe extern "C" fn(Object)>(b"wl_proxy_destroy")
            .unwrap()(surface);
        let roundtrip = wl
            .get::<unsafe extern "C" fn(Object) -> c_int>(b"wl_display_roundtrip")
            .unwrap();
        assert!(roundtrip(display) >= 0);
    }
    common::assert_clean(&device);
}

// The compositor owns the presented buffer. Compare the candidate's
// lighting output before the blit with ash's CPU-readable render of the
// same scene, independently of successful WSI presentation and roundtrip.
fn compare_wayland_frame(device: &Device, scene: &Scene, dir: &std::path::Path) {
    use std::fs;

    let mut renderer = Renderer::new(device, SceneConfig::new(EXTENT.0, EXTENT.1, 1, 1)).unwrap();
    let frame = renderer.submit(scene, 0.).unwrap();
    renderer.wait(frame, FRAME_TIMEOUT_NS).unwrap();
    let mut expected = renderer.pixels(frame).unwrap().to_vec();
    expected.extend_from_slice(&renderer.farthest_depth(frame).unwrap().to_le_bytes());

    // Empty scene with no instances or triangles at time zero.
    let input = dir.join("wayland.bin");
    let output = dir.join("wayland-out.bin");
    let record = [EXTENT.0, EXTENT.1, 0, 0.0f32.to_bits(), 0].map(u32::to_le_bytes);
    fs::write(&input, record.concat()).unwrap();
    let invoke = |missing: bool| {
        let mut child = common::scene_command(dir, "--scene-wayland", &input, &output);
        if missing {
            child
                .env_remove("WAYLAND_SOCKET")
                .env("WAYLAND_DISPLAY", dir.join("missing"));
        }
        child.status().unwrap()
    };
    assert_eq!(invoke(true).code(), Some(1));
    assert!(!output.exists());
    assert!(invoke(false).success());
    let actual = fs::read(&output).unwrap();
    assert_eq!(actual.len(), expected.len());
    assert!(
        actual == expected,
        "Wayland presentation changed the lighting output"
    );
    println!("PASS GTK Wayland viewport, {} exact bytes", actual.len());
}

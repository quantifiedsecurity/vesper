//! Real compute dispatches, replay, slot retirement and GPU readback.

mod common;
use common::{assert_clean, device};

use vesper_ignis_vulkan::scene::*;

const WIDTH: u32 = 33;
const HEIGHT: u32 = 17;
const TIMEOUT_NS: u64 = 30_000_000_000;
const RGBA_BYTES: usize = 4;
const BACK: Triangle = Triangle {
    vertices: [[-1., -1., 0.], [3., -1., 0.], [-1., 3., 0.]],
    albedo: [0., 0., 1.],
};
const FRONT: Triangle = Triangle {
    vertices: [[-0.2, -0.2, 0.], [0.2, -0.2, 0.], [0., 0.2, 0.]],
    albedo: [1., 0., 0.],
};
const WALL: Instance = Instance {
    position: [0., 0., 0.5],
    velocity: [0.; 3],
    first: 0,
    count: 1,
    occluder: true,
};
const OBJECT: Instance = Instance {
    position: [0., 0., 0.75],
    velocity: [0., 0., -0.25],
    first: 1,
    count: 1,
    occluder: false,
};

fn render(renderer: &mut Renderer, scene: &Scene, time: f32) -> Vec<u8> {
    let frame = renderer.submit(scene, time).unwrap();
    renderer.wait(frame, TIMEOUT_NS).unwrap();
    renderer.pixels(frame).unwrap().to_vec()
}

#[test]
fn mesh_rays_and_replay() {
    let required = std::env::var_os("VESPER_IGNIS_VULKAN_REQUIRE_NATIVE").is_some();
    if !required && std::env::var_os("VESPER_IGNIS_SLANG_WASM").is_none() {
        return;
    }
    let Some(device) = device() else {
        assert!(!required);
        return;
    };
    let features = device.info().native;
    if !(features.mesh_shader
        && features.ray_query
        && (features.descriptor_buffer || features.descriptor_heap))
    {
        assert!(!required, "missing native support: {features:?}");
        return;
    }
    let config = SceneConfig::new(WIDTH, HEIGHT, 3, 4);
    let mut native =
        Renderer::native(&device, config, &Compiler::from_env().unwrap(), true).unwrap();
    assert_clean(&device);
    let mut portable = Renderer::new(&device, config).unwrap();
    let both = Scene::new(&[WALL, OBJECT], &[BACK, FRONT]).unwrap();
    let wall = Scene::new(&[WALL], &[BACK]).unwrap();
    for (scene, time) in [
        (&both, 0.),
        (&both, 2.),
        (&both, 2.),
        (&wall, 0.),
        (&wall, 0.),
    ] {
        let pixels = render(&mut native, scene, time);
        assert_clean(&device);
        let expected = render(&mut portable, scene, time);
        let mismatch = pixels
            .as_chunks::<RGBA_BYTES>()
            .0
            .iter()
            .zip(expected.as_chunks::<RGBA_BYTES>().0)
            .enumerate()
            .filter(|(_, (a, b))| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
            .take(8)
            .collect::<Vec<_>>();
        assert!(mismatch.is_empty(), "time {time} mismatches: {mismatch:?}");
    }
    drop((native, portable));
    assert_clean(&device);
}

#[test]
fn host_image_transfer_round_trip() {
    let Some(device) = device() else { return };
    assert!(device.upload_rgba8(u32::MAX, u32::MAX, &[]).is_err());
    assert!(device.upload_rgba8(1, 1, &[0; 3]).is_err());
    if !device.info().native.host_image_copy {
        return;
    }
    let source: Vec<_> = (0..(WIDTH * HEIGHT) as usize * RGBA_BYTES)
        .map(|i| i as u8)
        .collect();
    let mut copied = vec![0; source.len()];
    let image = device.upload_rgba8(WIDTH, HEIGHT, &source).unwrap();
    assert!(image.download_rgba8(&mut copied[1..]).is_err());
    image.download_rgba8(&mut copied).unwrap();
    image.destroy();
    assert_eq!(source, copied);
    assert_clean(&device);
}

#[test]
fn material_projection() {
    let Some(device) = device() else { return };
    let tile = device.material_tile().unwrap();
    let Some(tile) = tile else { return };
    if std::env::var_os("VESPER_IGNIS_SLANG_WASM").is_none() {
        return;
    }
    let compiler = Compiler::from_env().unwrap();
    let mut samples = vec![0.; (tile.samples * tile.inputs) as usize];
    let mut weights = vec![0.; (tile.inputs * tile.outputs) as usize];
    for (i, row) in samples.chunks_mut(tile.inputs as usize).enumerate() {
        row[0] = i as f32;
    }
    let bias = vec![-0.25; tile.outputs as usize];
    weights[0] = 0.5;
    assert!(
        device
            .decode_material(&compiler, &samples, &weights, &[])
            .is_err()
    );
    let values = device
        .decode_material(&compiler, &samples, &weights, &bias)
        .unwrap();
    for (i, row) in values.chunks(tile.outputs as usize).enumerate() {
        assert_eq!(row[0], (i as f32 * 0.5 - 0.25).clamp(0., 1.));
        assert!(row[1..].iter().all(|v| *v == 0.));
    }
    assert_clean(&device);
}

#[test]
fn gdeflate_stored_fixed_dynamic_and_corruption() {
    use vesper_ignis_vulkan::CompressedPage;
    if std::env::var_os("VESPER_IGNIS_SLANG_WASM").is_none() {
        return;
    }
    let Some(device) = device() else { return };
    if device.info().scene_spirv != (1, 6) {
        return;
    }
    let compiler = Compiler::from_env().unwrap();
    // Lanes 0..2 store a final three-byte uncompressed block.
    let mut raw = [0u32; 64];
    raw[0] = 1 | (3 << 3) | (u32::from(b'x') << 19);
    raw[1] = u32::from(b'y');
    raw[2] = u32::from(b'z');
    // Fixed literal A, length 4, distance 1, end-of-block.
    let mut fixed = [0u32; 64];
    fixed[0] = 3 | (0x8e << 3);
    fixed[1] = 0x20;
    // A dynamic codebook with one-bit codes for A and end-of-block.
    // The length alphabet uses symbols 1 and 18. Zero runs of 65, 138
    // and 52 skip all unused symbols. Distance zero has length one.
    let mut dynamic = [0u32; 64];
    dynamic[0] = 5 | (14 << 13) | (1 << 20) | (54 << 21);
    dynamic[1] = 1 << 4;
    dynamic[2] = 1 | (1 << 3) | (127 << 4);
    dynamic[3] = (1 << 3) | (41 << 4);
    dynamic[17] = 1;
    let raw = raw.map(u32::to_le_bytes);
    let fixed = fixed.map(u32::to_le_bytes);
    let dynamic = dynamic.map(u32::to_le_bytes);
    let pages = [
        CompressedPage {
            bytes: raw.as_flattened(),
            decoded_bytes: 3,
        },
        CompressedPage {
            bytes: fixed.as_flattened(),
            decoded_bytes: 5,
        },
        CompressedPage {
            bytes: dynamic.as_flattened(),
            decoded_bytes: 1,
        },
    ];
    let decoded = device.decompress_pages(&compiler, &pages).unwrap();
    assert_eq!(decoded, b"xyzAAAAAA");
    // Two independent compressed pages write adjacent texels of one image.
    let stored = |[r, g, b, a]: [u32; 4]| {
        let mut words = [0u32; 64];
        words[0] = 1 | (4 << 3) | (r << 19);
        words[1] = g;
        words[2] = b;
        words[3] = a;
        words.map(u32::to_le_bytes)
    };
    let left = stored([1, 2, 3, 255]);
    let right = stored([251, 3, 6, 127]);
    let rgba = [
        CompressedPage {
            bytes: left.as_flattened(),
            decoded_bytes: 4,
        },
        CompressedPage {
            bytes: right.as_flattened(),
            decoded_bytes: 4,
        },
    ];
    assert!(device.decompress_rgba8(&compiler, &rgba, 3, 1).is_err());
    let image = device.decompress_rgba8(&compiler, &rgba, 2, 1).unwrap();
    if device.info().native.host_image_copy {
        let mut pixels = [0; 8];
        image.download_rgba8(&mut pixels).unwrap();
        assert_eq!(pixels, [1, 2, 3, 255, 251, 3, 6, 127]);
    }
    image.destroy();
    for page in [
        CompressedPage {
            bytes: &[0; 8],
            decoded_bytes: 1,
        },
        CompressedPage {
            bytes: &[255; 256],
            decoded_bytes: 1,
        },
        CompressedPage {
            decoded_bytes: 4,
            ..pages[1]
        },
    ] {
        assert!(device.decompress_pages(&compiler, &[page]).is_err());
    }
    assert_clean(&device);
}

#[cfg(target_os = "linux")]
#[test]
fn single_use_dma_buf() {
    use vesper_ignis_vulkan::VulkanError;
    let Some(device) = device() else { return };
    let scene = Scene::new(&[WALL], &[BACK]).unwrap();
    let result = Renderer::dma_buf(
        &device,
        SceneConfig::new(WIDTH, HEIGHT, 1, 1),
        &scene,
        0.,
        None,
        TIMEOUT_NS,
    );
    assert_clean(&device);
    if let Err(VulkanError::Unsupported(reason)) = &result
        && std::env::var_os("VESPER_IGNIS_VULKAN_REQUIRE_DMA_BUF").is_none()
    {
        eprintln!("skipped DMA-BUF: {reason}");
        return;
    }
    let frame = result.unwrap();
    assert_eq!((frame.width, frame.height), (WIDTH, HEIGHT));
    assert!(frame.stride >= WIDTH * RGBA_BYTES as u32);
}

#[cfg(target_os = "linux")]
#[test]
fn pulse_compressed_page_to_rendered_scene() {
    use std::fs::OpenOptions;
    use std::io::Write;
    use stream::AssetStream;
    use vesper_pulse::select::Preference;
    if std::env::var_os("VESPER_IGNIS_SLANG_WASM").is_none() {
        return;
    }
    let Some(device) = device() else { return };
    if device.info().scene_spirv != (1, 6) {
        return;
    }
    let path = std::env::temp_dir().join(format!("ignis-pages-{}.bin", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .read(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let data: Vec<u8> = BACK
        .vertices
        .iter()
        .flatten()
        .chain(&BACK.albedo)
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut words = [0u32; 64];
    words[0] = 1 | ((data.len() as u32) << 3);
    for (i, value) in data.iter().enumerate() {
        let lane = i % 32;
        let shift = (if lane == 0 { 19 } else { 0 }) + (i / 32) * 8;
        let bits = u64::from(*value) << shift;
        words[lane] |= bits as u32;
        words[lane + 32] |= (bits >> 32) as u32;
    }
    let bytes = words.map(u32::to_le_bytes);
    file.write_all(bytes.as_flattened()).unwrap();
    let mut stream = AssetStream::new(1, Preference::Auto).unwrap();
    let input = bytes.as_flattened().len() as u32;
    let output = data.len() as u32;
    assert!(stream.request_page(&file, 0, 1, output).is_err());
    stream.request_page(&file, 1, input, output).unwrap();
    assert!(stream.poll(true).pages.pop().unwrap().result.is_err());
    let id = stream.request_page(&file, 0, input, output).unwrap();
    drop(file);
    let ready = stream.poll(true).pages.pop().unwrap();
    assert_eq!(id, ready.id);
    let page = ready.result.unwrap();
    let compiler = Compiler::from_env().unwrap();
    let scene = Scene::from_pages(&device, &compiler, &[WALL], &[page.compressed()]).unwrap();
    let mut renderer = Renderer::new(&device, SceneConfig::new(1, 1, 1, 1)).unwrap();
    let color = render(&mut renderer, &scene, 0.);
    assert!(color[2] > 128);
    drop(renderer);
    assert_clean(&device);
}

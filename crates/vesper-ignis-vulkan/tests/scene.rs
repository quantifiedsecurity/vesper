//! Real compute dispatches, replay, slot retirement and GPU readback.

mod common;
use common::{assert_clean, device};
use vesper_ignis_vulkan::VulkanError;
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

#[cfg(target_os = "linux")]
#[test]
fn pulse_load_failure_retry_and_gpu_notification() {
    use std::fs::OpenOptions;
    use std::io::Write;
    use stream::AssetStream;
    use vesper_ignis_vulkan::pulse::SyncFdWaiter;
    use vesper_pulse::select::Preference;

    let Some(device) = device() else { return };
    let path = std::env::temp_dir().join(format!("ignis-scene-{}.bin", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let prefix = b"scene";
    file.write_all(prefix).unwrap();
    for word in BACK.vertices.into_iter().flatten().chain(BACK.albedo) {
        file.write_all(&word.to_le_bytes()).unwrap();
    }
    let mut stream = AssetStream::new(2, Preference::Auto).unwrap();
    eprintln!("{}", stream.report());
    let start = prefix.len() as u64;
    assert!(stream.request(&file, u64::MAX, 1, &[WALL]).is_err());
    let short = stream.request(&file, start, 2, &[WALL]).unwrap();
    let valid = stream.request(&file, start, 1, &[WALL]).unwrap();
    assert_eq!(
        stream.request(&file, start, 1, &[WALL]),
        Err(VulkanError::Pending)
    );
    let mut scene = None;
    let mut rejected = false;
    while stream.pending() != 0 {
        let batch = stream.poll(true);
        assert_eq!(batch.error, None);
        for item in batch.completed {
            if item.id == short {
                assert!(matches!(item.result, Err(VulkanError::OutOfBounds(_))));
                rejected = true;
            } else {
                assert_eq!(item.id, valid);
                scene = Some(item.result.unwrap());
            }
        }
    }
    assert!(rejected);
    let retry = stream.request(&file, start, 1, &[WALL]).unwrap();
    drop(file);
    let item = stream.poll(true).completed.pop().unwrap();
    assert_eq!(item.id, retry);
    item.result.unwrap();

    let mut renderer = Renderer::new(&device, SceneConfig::new(1, 1, 1, 1)).unwrap();
    let mut waiter = SyncFdWaiter::new(1).unwrap();
    let scene = scene.unwrap();
    let frame = renderer.submit(&scene, 0.).unwrap();
    let next = renderer.submit(&scene, 1.).unwrap();
    let token = valid.get();
    renderer.watch(frame, &mut waiter, token).unwrap();
    assert!(renderer.watch(frame, &mut waiter, token).is_err());
    assert!(renderer.watch(next, &mut waiter, retry.get()).is_err());
    let start = std::time::Instant::now();
    loop {
        let received = waiter.poll(false).unwrap();
        if !received.is_empty() {
            assert_eq!(received, [token]);
            break;
        }
        assert!(start.elapsed() < std::time::Duration::from_nanos(TIMEOUT_NS));
        std::thread::yield_now();
    }
    assert_eq!(renderer.pixels(frame), Err(VulkanError::Pending));
    renderer.watch(next, &mut waiter, retry.get()).unwrap();
    assert_eq!(waiter.poll(true).unwrap(), [retry.get()]);
    renderer.wait(next, TIMEOUT_NS).unwrap();
    renderer.wait(frame, TIMEOUT_NS).unwrap();
    assert_eq!(renderer.farthest_depth(frame).unwrap(), 0.5);
    assert!(renderer.pixels(frame).unwrap()[2] > 128);
    drop(renderer);
    assert_clean(&device);
}

fn center(pixels: &[u8]) -> &[u8] {
    let offset = (WIDTH * HEIGHT / 2) as usize * RGBA_BYTES;
    &pixels[offset..offset + RGBA_BYTES]
}

#[test]
fn stream_validation_is_atomic_and_bounded() {
    let mut bytes = Vec::new();
    for word in BACK.vertices.into_iter().flatten().chain(BACK.albedo) {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let mut short = &bytes[..bytes.len() - 1];
    assert!(matches!(
        Scene::read(&[WALL], 1, &mut short),
        Err(VulkanError::Io(_))
    ));
    bytes.push(7);
    let mut input = &bytes[..];
    Scene::read(&[WALL], 1, &mut input).unwrap();
    assert_eq!(input, &[7]);
    assert!(
        Scene::new(
            &[Instance {
                first: u32::MAX,
                ..WALL
            }],
            &[BACK]
        )
        .is_err()
    );
    assert!(Scene::new(&[Instance { count: 0, ..WALL }], &[BACK]).is_err());
    assert!(
        Scene::new(
            &[Instance {
                velocity: [f32::INFINITY; 3],
                ..WALL
            }],
            &[BACK]
        )
        .is_err()
    );
    assert!(
        Scene::new(
            &[WALL],
            &[Triangle {
                albedo: [f32::NAN; 3],
                ..BACK
            }]
        )
        .is_err()
    );
    for config in [
        SceneConfig::new(0, HEIGHT, 1, 1),
        SceneConfig::new(u32::MAX, HEIGHT, 1, 1),
        SceneConfig::new(WIDTH, HEIGHT, u32::MAX, 1),
        SceneConfig {
            slots: 0,
            ..SceneConfig::new(WIDTH, HEIGHT, 1, 1)
        },
    ] {
        assert!(ScenePlan::new(config).is_err());
    }
}

#[test]
fn two_slots_motion_occlusion_and_replacement() {
    let Some(device) = device() else { return };
    // Last lane of a partial second tile moves from behind to equal to in
    // front of the wall. Every intermediate instance is outside the view.
    let mut instances = [Instance {
        position: [2., 0., 0.],
        ..OBJECT
    }; 17];
    instances[0] = WALL;
    instances[16] = OBJECT;
    let mut bytes = Vec::new();
    for tri in [BACK, FRONT] {
        for word in tri.vertices.into_iter().flatten().chain(tri.albedo) {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    let scene = Scene::read(&instances, 2, &mut &bytes[..]).unwrap();
    let mut renderer = Renderer::new(&device, SceneConfig::new(WIDTH, HEIGHT, 17, 2)).unwrap();
    let hidden = renderer.submit(&scene, 0.).unwrap();
    let equal = renderer.submit(&scene, 1.).unwrap();
    assert_eq!(renderer.pixels(hidden), Err(VulkanError::Pending));
    assert_eq!(renderer.submit(&scene, 2.), Err(VulkanError::Pending));
    renderer.wait(equal, TIMEOUT_NS).unwrap();
    assert!(renderer.visible(equal, 16).unwrap());
    assert_eq!(renderer.submit(&scene, 2.), Err(VulkanError::Pending));
    renderer.wait(hidden, TIMEOUT_NS).unwrap();
    assert!(renderer.visible(hidden, 0).unwrap());
    assert!(!renderer.visible(hidden, 1).unwrap());
    assert!(!renderer.visible(hidden, 16).unwrap());
    assert_eq!(renderer.farthest_depth(hidden).unwrap(), 0.5);
    assert!(center(renderer.pixels(hidden).unwrap())[2] > 128);
    assert!(renderer.visible(equal, 17).is_err());
    assert_eq!(
        renderer.submit(&scene, f32::NAN),
        Err(VulkanError::InvalidDesc("non-finite scene time"))
    );
    assert!(renderer.pixels(hidden).is_ok());

    let front = renderer.submit(&scene, 2.).unwrap();
    assert_eq!(renderer.wait(hidden, 0), Err(VulkanError::StaleFrame));
    assert_eq!(renderer.pixels(hidden), Err(VulkanError::StaleFrame));
    let empty = Scene::new(&[], &[]).unwrap();
    let clear = renderer.submit(&empty, 0.).unwrap();
    renderer.wait(front, TIMEOUT_NS).unwrap();
    renderer.wait(clear, TIMEOUT_NS).unwrap();
    assert!(renderer.visible(front, 16).unwrap());
    assert!(center(renderer.pixels(front).unwrap())[0] > 128);
    assert_eq!(renderer.farthest_depth(clear).unwrap(), 1.);
    assert_eq!(center(renderer.pixels(clear).unwrap()), &[5, 10, 20, 255]);
    assert!(renderer.visible(clear, 0).is_err());

    let outside = renderer.submit(&scene, 4.).unwrap();
    renderer.wait(outside, TIMEOUT_NS).unwrap();
    assert!(!renderer.visible(outside, 16).unwrap());
    drop(renderer);
    assert_clean(&device);
}

#[test]
fn max_depth_keeps_the_unpaired_last_column_and_row() {
    let Some(device) = device() else { return };
    let mut renderer = Renderer::new(&device, SceneConfig::new(WIDTH, HEIGHT, 1, 2)).unwrap();
    for (right, bottom, expected) in [(0.95, -1., 1.), (1., -0.9, 1.), (1., -1., 0.5)] {
        let a = [-1., bottom, 0.];
        let b = [right, bottom, 0.];
        let c = [right, 1., 0.];
        let d = [-1., 1., 0.];
        let scene = Scene::new(
            &[Instance { count: 2, ..WALL }],
            &[
                Triangle {
                    vertices: [a, b, c],
                    ..BACK
                },
                Triangle {
                    vertices: [a, c, d],
                    ..BACK
                },
            ],
        )
        .unwrap();
        let frame = renderer.submit(&scene, 0.).unwrap();
        renderer.wait(frame, TIMEOUT_NS).unwrap();
        assert_eq!(renderer.farthest_depth(frame).unwrap(), expected);
    }
    drop(renderer);
    assert_clean(&device);
}

#[test]
fn a_secondary_ray_darkens_the_receiver() {
    let Some(device) = device() else { return };
    let mut renderer = Renderer::new(&device, SceneConfig::new(WIDTH, HEIGHT, 2, 2)).unwrap();
    // At z=.1 the shadow ray from the center of the wall hits (-.2, .3).
    let blocker = Instance {
        position: [-0.2, 0.3, 0.1],
        ..OBJECT
    };
    let scene = Scene::new(&[WALL, blocker], &[BACK, FRONT]).unwrap();
    let shadow = renderer.submit(&scene, 0.).unwrap();
    renderer.wait(shadow, TIMEOUT_NS).unwrap();
    let blue = center(renderer.pixels(shadow).unwrap())[2];
    assert!(
        (37..=39).contains(&blue),
        "ambient shadow intensity: {blue}"
    );
    drop(renderer);
    assert_clean(&device);
}

#[test]
fn offscreen_occluders_still_cast_shadows() {
    let Some(device) = device() else { return };
    let mut renderer = Renderer::new(&device, SceneConfig::new(WIDTH, HEIGHT, 2, 2)).unwrap();
    // At the leftmost pixel the shadow ray crosses x=-1.17 at z=0.1.
    // Keep the entire blocker beyond x=-1, then move it away from the ray.
    let blocker = Instance {
        position: [-1.17, 0.30, 0.1],
        velocity: [-1., 0., 0.],
        ..OBJECT
    };
    let small = Triangle {
        vertices: FRONT.vertices.map(|v| v.map(|x| x * 0.5)),
        ..FRONT
    };
    let scene = Scene::new(&[WALL, blocker], &[BACK, small]).unwrap();
    let blue = ((HEIGHT / 2) * WIDTH) as usize * RGBA_BYTES + 2;
    for (time, lit) in [(0., false), (1., true), (0., false)] {
        let frame = renderer.submit(&scene, time).unwrap();
        renderer.wait(frame, TIMEOUT_NS).unwrap();
        assert!(!renderer.visible(frame, 1).unwrap());
        assert_eq!(renderer.pixels(frame).unwrap()[blue] > 128, lit);
    }
    drop(renderer);
    assert_clean(&device);
}

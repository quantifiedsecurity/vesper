//! Render a small faceted scene to a PAM file without a window system.

use std::f32::consts::TAU;
use std::fs;
use vesper_ignis_vulkan::golden::Image;
use vesper_ignis_vulkan::scene::{Instance, Renderer, Scene, SceneConfig, Triangle};
use vesper_ignis_vulkan::{Device, DeviceConfig};

type Point = [f32; 3];
const EDGE: u32 = 512;
const TIMEOUT_NS: u64 = 30_000_000_000;
const SAMPLE_TIME: f32 = 1.0;
const SIDES: usize = 7;
const SPIN: f32 = 0.35;
const TILT: f32 = 0.45;
const CROWN_HEIGHT: f32 = 1.85;
const PAVILION_HEIGHT: f32 = 1.15;
const SLATE: Point = [0.16, 0.23, 0.35];
const EMBER: Point = [1.0, 0.29, 0.045];
const ICE: Point = [0.11, 0.87, 0.94];
const SUN: Point = [1.0, 0.79, 0.16];
const STILL: Point = [0.0; 3];

#[derive(Default)]
struct World {
    triangles: Vec<Triangle>,
    instances: Vec<Instance>,
}

impl World {
    fn add(&mut self, position: Point, velocity: Point, mesh: &[Triangle]) {
        self.instances.push(Instance {
            position,
            velocity,
            first: self.triangles.len() as u32,
            count: mesh.len() as u32,
            occluder: true,
        });
        self.triangles.extend_from_slice(mesh);
    }

    fn crystal(&mut self, position: Point, velocity: Point, radius: f32, albedo: Point) {
        let (sin, cos) = TILT.sin_cos();
        let rotate =
            |[x, y, z]: Point| [x, y * cos + z * sin, z * cos - y * sin].map(|v| v * radius);
        let ring: [Point; SIDES] = std::array::from_fn(|i| {
            let (z, x) = (SPIN + TAU * i as f32 / SIDES as f32).sin_cos();
            rotate([x, 0.0, z])
        });
        let mut mesh = Vec::new();
        for i in 0..SIDES {
            let a = ring[i];
            let b = ring[(i + 1) % SIDES];
            for height in [CROWN_HEIGHT, -PAVILION_HEIGHT] {
                mesh.push(Triangle {
                    vertices: [a, b, rotate([0.0, height, 0.0])],
                    albedo,
                });
            }
        }
        self.add(position, velocity, &mesh);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let destination = std::env::args_os()
        .nth(1)
        .ok_or("expected an output .pam path")?;
    let mut world = World::default();
    // One oversized triangle avoids a seam in the shadow receiver.
    world.add(
        [0.0, 0.0, 0.98],
        STILL,
        &[Triangle {
            vertices: [[-1., -1., 0.], [3., -1., 0.], [-1., 3., 0.]],
            albedo: SLATE,
        }],
    );
    world.crystal([0., 0.04, 0.48], [0., 0.08, 0.], 0.39, EMBER);
    world.crystal([-0.54, -0.26, 0.49], STILL, 0.21, ICE);
    world.crystal([0.48, -0.31, 0.37], STILL, 0.16, SUN);
    let device = Device::new(&DeviceConfig::from_env())?;
    let scene = Scene::new(&world.instances, &world.triangles)?;
    let config = SceneConfig::new(
        EDGE,
        EDGE,
        world.instances.len() as u32,
        world.triangles.len() as u32,
    );
    let mut renderer =
        if std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--native")) {
            let compiler = vesper_ignis_vulkan::scene::Compiler::from_env()?;
            Renderer::native(&device, config, &compiler, true)?
        } else {
            Renderer::new(&device, config)?
        };
    let frame = renderer.submit(&scene, SAMPLE_TIME)?;
    renderer.wait(frame, TIMEOUT_NS)?;
    let image = Image::new(EDGE, EDGE, renderer.pixels(frame)?.to_vec())?;
    drop(renderer);
    let errors = device.validation_errors();
    if !errors.is_empty() {
        return Err(format!("Vulkan validation failed: {errors:?}").into());
    }
    fs::write(destination, image.to_pam())?;
    Ok(())
}

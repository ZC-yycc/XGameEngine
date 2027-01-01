//! 多模型、多材质与实时方向光的离屏负载。计时含逐体更新、提交和 GPU 等待，
//! 图像回读另做，不能把本项当成实窗吞吐量。
use std::path::PathBuf;
use std::time::Instant;
use xgc_base::EntityKey;
use xgc_render::{GpuContext, GpuResource, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, World,
};

const W: u32 = 1280;
const H: u32 = 720;
const SAMPLES: usize = 100;
const MODELS: [&str; 3] = ["builtin://cube", "builtin://cylinder", "builtin://sphere"];
const COLORS: [[f32; 4]; 4] = [
    [0.8, 0.06, 0.02, 1.0],
    [0.04, 0.65, 0.2, 1.0],
    [0.02, 0.18, 0.9, 1.0],
    [0.9, 0.55, 0.08, 1.0],
];

fn lighting(size: u32) -> SceneEnvironment {
    SceneEnvironment {
        ambient: [0.12; 3],
        lights: vec![SceneLight {
            casts_shadow: size != 0,
            shadow_resolution: size,
            ..SceneLight::directional("sun", [0.38, -0.26, -1.0], [1.0; 3], 2.0)
        }],
    }
}

struct Scene {
    world: World,
    eye: EntityKey,
    bodies: Vec<EntityKey>,
}

impl Scene {
    fn new() -> Self {
        let mut world = World::new();
        world.set_environment(lighting(512));
        let eye = world.spawn((
            GlobalTransform::default(),
            Camera {
                active: true,
                fov_y_deg: 60.0,
                near: 0.25,
                far: 36.0,
            },
        ));
        // 浅灰接影墙，投影和可见表面都进入逐像素误差。
        world.spawn((
            GlobalTransform {
                position: [0., 0., -25.0],
                scale: [54., 31., 0.2],
                ..Default::default()
            },
            MeshRenderer {
                model: MODELS[0].into(),
            },
            Material::default(),
        ));
        let mut bodies = Vec::new();
        for i in 0..40 * 22 {
            let m = i % COLORS.len();
            bodies.push(world.spawn((
                GlobalTransform {
                    scale: [0.62; 3],
                    ..Default::default()
                },
                MeshRenderer {
                    model: MODELS[i % MODELS.len()].into(),
                },
                Material {
                    base_color: COLORS[m],
                    metallic: 0.15 * m as f32,
                    metallic_override: true,
                    roughness: 0.25 + 0.2 * m as f32,
                    roughness_override: true,
                    ..Default::default()
                },
            )));
        }
        Self { world, eye, bodies }
    }

    fn update(&mut self, f: usize) {
        let t = f as f32 * 0.041;
        self.world
            .get_mut::<GlobalTransform>(self.eye)
            .unwrap()
            .position[0] = 0.3 * t.sin();
        for (i, &key) in self.bodies.iter().enumerate() {
            let angle = t + (i % 47) as f32 * 0.23;
            let (s, c) = angle.sin_cos();
            let tr = self.world.get_mut::<GlobalTransform>(key).unwrap();
            tr.position = [
                (i % 40) as f32 - 19.5 + 0.09 * c,
                (i / 40) as f32 - 10.5 + 0.13 * s,
                -21.0 + 0.6 * c,
            ];
            tr.rotation = [0., s, 0., c];
        }
    }

    fn render(&self, gpu: &GpuContext, renderer: &mut Renderer, target: &wgpu::Texture) -> usize {
        let stats = renderer.render(gpu, target, &self.world).unwrap();
        assert_eq!(stats.draws, self.bodies.len() + 1);
        assert_eq!(stats.draw_calls, MODELS.len());
        assert_eq!(stats.culled_instances + stats.culled_shadow_instances, 0);
        let layers = if self.world.environment().lights[0].casts_shadow {
            4
        } else {
            0
        };
        assert_eq!(stats.directional_shadow_passes, layers);
        assert!(stats.directional_shadow_draw_calls >= layers * MODELS.len());
        gpu.device().poll(wgpu::Maintain::Wait);
        stats.directional_shadow_draw_calls
    }
}

fn target(gpu: &GpuContext) -> wgpu::Texture {
    let desc = ResourceDesc::texture2d(
        "mixed",
        "rgba8unorm",
        W,
        H,
        vec![ResourceUsage::ColorAttachment],
    );
    let GpuResource::Texture(t) = gpu.create_resource(&desc).unwrap() else {
        panic!()
    };
    t
}

#[test]
#[ignore = "需要独占 GPU、Release 和 XGC_MIXED_OUT 新目录"]
fn measure_mixed_motion() {
    measure(false);
}

#[test]
#[ignore = "独占 GPU，测四级阴影、移动材质与 TAA 的独立通道"]
fn measure_mixed_taa() {
    measure(true);
}

fn measure(temporal: bool) {
    if cfg!(debug_assertions) {
        panic!("请使用 --release");
    }
    let out = PathBuf::from(std::env::var_os("XGC_MIXED_OUT").unwrap());
    std::fs::create_dir(&out).unwrap();
    let mut gpu = GpuContext::headless_with_timestamps().unwrap();
    let info = gpu.adapter_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let device = format!("{info:?}");
    let target = target(&gpu);
    let mut scene = Scene::new();
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_sample_count(1);
    if temporal {
        renderer.set_taa(xgc_render::TaaSettings {
            enabled: true,
            ..Default::default()
        });
    }
    for f in 0..24 {
        scene.update(f);
        scene.render(&gpu, &mut renderer, &target);
    }
    let mut wall = Vec::new();
    let mut calls = Vec::new();
    gpu.begin_pass_timings((SAMPLES * 8) as u32).unwrap();
    for f in 24..24 + SAMPLES {
        let start = Instant::now();
        scene.update(f);
        calls.push(scene.render(&gpu, &mut renderer, &target));
        wall.push(start.elapsed().as_micros());
    }
    let times = gpu.finish_pass_timings().unwrap();
    let mut main = Vec::new();
    let mut shadows = Vec::new();
    let mut taa = Vec::new();
    let mut motion = Vec::new();
    for t in times {
        let ns = (t.end - t.start).as_nanos();
        match t.label {
            "xgc-instanced-pass" => main.push(ns),
            "xgc-shadow-pass" => shadows.push(ns),
            "xgc-taa-pass" => taa.push(ns),
            "xgc-rigid-motion-pass" => motion.push(ns),
            _ => {}
        }
    }
    assert_eq!((main.len(), shadows.len()), (SAMPLES, SAMPLES * 4));
    assert_eq!(taa.len(), if temporal { SAMPLES } else { 0 });
    let mut report = serde_json::json!({"shadow_draws":calls,"device":device, "wall_us":wall, "main_ns":main, "shadow_ns":shadows});
    if temporal {
        report["taa_ns"] = serde_json::json!(taa);
        report["motion_ns"] = serde_json::json!(motion);
        // 计时段后再回读末帧。保留同帧未合成的线性颜色，防止输入变化冒充解析开销变化。
        let bytes = gpu.read_texture_rgba8(&target, W, H).unwrap();
        std::fs::write(out.join("resolved.rgba"), bytes).unwrap();
        let hdr = renderer.read_scene_hdr(&gpu).unwrap();
        std::fs::write(out.join("input.hdr"), hdr).unwrap();
    }
    std::fs::write(out.join("timings.json"), report.to_string()).unwrap();
    if temporal {
        return;
    }
    // 固定三个不同相位，另取无影和高分辨率参照。所有版本统一用基线的高分辨率图评分。
    for size in [0, 512, 1024, 4096] {
        scene.world.set_environment(lighting(size));
        for f in [0, 17, 53] {
            scene.update(f);
            scene.render(&gpu, &mut renderer, &target);
            let bytes = gpu.read_texture_rgba8(&target, W, H).unwrap();
            std::fs::write(out.join(format!("{size}-{f}.rgba")), bytes).unwrap();
        }
    }
}

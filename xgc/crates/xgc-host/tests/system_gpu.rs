//! S2 / S4 原夹具没有网格。独立绘制场景逐实体读取真实固定步结果，保留
//! 原 CPU 场景的实体、修订号和哈希。这里只判离屏 GPU，不能替代宿主计时。

#[path = "../../xgc-sim/tests/physics_yard/fixture.rs"]
mod physics;
#[path = "script_city/fixture.rs"]
mod script;
#[path = "../../../tests/support/working_set.rs"]
mod working_set;

use physics::{yard, MID_BOXES, MID_COLUMNS, WARMUP_STEPS};
use script::{ScriptCity, BATCH_SOURCE, ENTITIES};
use std::time::Duration;
use xgc_host::ScriptedRunner;
use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_sim::Simulation;
use xgc_world::{
    Camera, GlobalTransform, MeshRenderer, PhysicsBody, SceneEnvironment, Transform, World,
};

#[derive(Clone, Copy, Debug)]
enum Scene {
    Yard,
    City,
}

impl Scene {
    fn count(self) -> usize {
        match self {
            Self::Yard => MID_BOXES * 5,
            Self::City => ENTITIES,
        }
    }
}

struct Projection {
    scene: Scene,
    world: World,
    transforms: Vec<Transform>,
    camera: xgc_base::EntityKey,
}

impl Projection {
    fn new(scene: Scene) -> Self {
        let mut world = World::new();
        world.set_environment(SceneEnvironment {
            lights: Vec::new(),
            ambient: [0.36, 0.43, 0.50],
        });
        // 留出地面与最外圈的边距，俯角避开 forward 与 Y 平行的奇点。
        let eye = match scene {
            Scene::Yard => [148.5, 182.0, 105.6],
            Scene::City => [62.0, 136.0, 86.0],
        };
        let angle = (-40.0f32).to_radians();
        let camera = Transform {
            position: eye,
            rotation: [angle.sin(), 0.0, 0.0, angle.cos()],
            ..Transform::default()
        };
        let camera = world.spawn((
            camera,
            GlobalTransform::from_local(&camera),
            Camera {
                active: true,
                fov_y_deg: 60.0,
                near: 0.25,
                far: 400.0,
            },
        ));
        for _ in 0..scene.count() {
            world.spawn((
                Transform::default(),
                GlobalTransform::default(),
                MeshRenderer {
                    model: "builtin://cube".into(),
                },
            ));
        }
        Self {
            scene,
            world,
            transforms: Vec::with_capacity(scene.count()),
            camera,
        }
    }

    fn sync(&mut self, source: &World) {
        self.transforms.clear();
        match self.scene {
            Scene::Yard => source.for_each2::<PhysicsBody, Transform>(|_, body, pose| {
                self.transforms.push(Transform {
                    scale: body.half_extents.map(|half| half * 2.0),
                    ..*pose
                });
            }),
            Scene::City => source.for_each::<Transform>(|_, pose| {
                // 脚本 x 是连续实体号，直接画成一条长线会小于一个像素。
                // 将它折为百列，y 和 z 两个写入值共同控制方柱高度。
                let [x, y, z] = pose.position;
                let height = 0.5 + (y + z) / 128.0;
                self.transforms.push(Transform {
                    position: [x % 100.0 * 1.25, height * 0.5, (x / 100.0).floor() * 1.25],
                    scale: [1.0, height, 1.0],
                    ..Transform::default()
                });
            }),
        }
        assert_eq!(self.transforms.len(), self.scene.count());
        let mut input = self.transforms.iter();
        self.world
            .for_each2_mut::<Transform, GlobalTransform>(|key, local, global| {
                if key != self.camera {
                    *local = *input.next().unwrap();
                    *global = GlobalTransform::from_local(local);
                }
            });
        assert!(input.next().is_none());
    }
}

fn measure(
    scene: Scene,
    warmup: usize,
    samples: usize,
    mut advance: impl FnMut(usize, &mut Projection),
) {
    if cfg!(debug_assertions) {
        panic!("带几何的 GPU 验收须使用 Release");
    }
    let mut gpu = GpuContext::headless_with_timestamps().expect("需要支持时间戳的硬件 GPU");
    assert!(matches!(
        format!("{:?}", gpu.adapter_info().device_type).as_str(),
        "DiscreteGpu" | "IntegratedGpu"
    ));
    let texture = gpu
        .create_resource(&ResourceDesc::texture2d(
            "system-frame",
            "rgba8unorm-srgb",
            1920,
            1080,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_sample_count(1);
    let mut view = Projection::new(scene);
    for frame in 0..warmup + samples {
        if frame == warmup {
            gpu.begin_pass_timings((samples * 2).try_into().unwrap())
                .unwrap();
        }
        advance(frame, &mut view);
        let stats = renderer
            .render_game(&gpu, &texture, &view.world, &Default::default())
            .unwrap();
        assert_eq!(stats.draws, scene.count());
        assert_eq!(stats.draw_calls, 1);
        assert_eq!(stats.culled_instances, 0);
        assert_eq!(stats.passes, 2);
        gpu.read_texture_rgba8(&texture, 1, 1).unwrap();
    }
    let timings = gpu.finish_pass_timings().unwrap();
    assert_eq!(timings.len(), samples * 2);
    let mut totals = Vec::with_capacity(samples);
    let mut geometry = Vec::with_capacity(samples);
    let mut span = Vec::with_capacity(samples);
    // 实例绘制通道自身清屏，无需额外的空场景清屏通道。
    for frame in timings.chunks_exact(2) {
        assert_eq!(frame[0].label, "xgc-instanced-pass");
        assert_eq!(frame[1].label, "xgc-tone-map-pass");
        let draw = frame[0].end - frame[0].start;
        assert!(frame.iter().all(|pass| pass.end > pass.start));
        geometry.push(draw);
        totals.push(
            frame
                .iter()
                .map(|pass| pass.end - pass.start)
                .sum::<Duration>(),
        );
        span.push(frame[1].end - frame[0].start);
    }
    let pixels = gpu.read_texture_rgba8(&texture, 1920, 1080).unwrap();
    let changed = pixels
        .chunks_exact(4)
        .filter(|p| *p != &pixels[..4])
        .count();
    assert!(changed > scene.count(), "不能把清屏当作绘制收据");
    let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &v| {
        (h ^ u64::from(v)).wrapping_mul(0x100_0000_01b3)
    });
    println!("GPU {scene:?} instances={} draw_calls=1 warmup={warmup} samples={samples} size=1920x1080 msaa=1 pixels={changed} rgba8={hash:016x} period_ns={} adapter={:?}",scene.count(),gpu.queue().get_timestamp_period(),gpu.adapter_info());
    for (label, values) in [
        ("geometry", &mut geometry),
        ("pass_sum", &mut totals),
        ("span", &mut span),
    ] {
        values.sort_unstable();
        let rank = |p: usize| values[(samples * p).div_ceil(100) - 1].as_secs_f64() * 1000.0;
        println!(
            "GPU {label} p50_ms={:.6} p95_ms={:.6} p99_ms={:.6}",
            rank(50),
            rank(95),
            rank(99)
        );
    }
    println!(
        "GPU peak_working_set_bytes={:?}",
        working_set::peak_working_set()
    );
}

#[test]
#[ignore = "独立硬件 GPU 时间戳，S2 物理中档"]
fn physics_yard_gpu() {
    let (world, first) = yard(MID_BOXES, MID_COLUMNS);
    assert_eq!(world.state_hash(), 0x7918e27c891574d5);
    let mut sim = Simulation::new(world);
    measure(Scene::Yard, WARMUP_STEPS as usize, 24, |frame, view| {
        assert_eq!(sim.advance_with(Vec::new(), |_| {}).unwrap(), frame as u64);
        view.sync(sim.world());
    });
    let world = sim.world();
    let y = world.get::<Transform>(first).unwrap().position[1];
    assert!((0.45..=0.55).contains(&y));
    assert_eq!(world.state_hash(), 0xd7fe20bac91574d5);
    println!(
        "S2 verified dynamic={MID_BOXES} static={} y={y:.6} hash={:016x}",
        MID_BOXES * 4,
        world.state_hash()
    );
}

#[test]
#[ignore = "独立硬件 GPU 时间戳，S4 批写中档"]
fn script_city_gpu() {
    let city = ScriptCity::new(BATCH_SOURCE);
    let (mut runner, _) = ScriptedRunner::with_assets(city.restore_world(), city.assets());
    assert_eq!(runner.world().state_hash(), city.initial_hash);
    measure(
        Scene::City,
        script::WARMUP,
        script::SAMPLES,
        |frame, view| {
            assert_eq!(runner.step().unwrap(), frame as u64);
            view.sync(runner.world());
        },
    );
    assert_eq!(runner.script_count(), ENTITIES);
    city.assert_batch(runner.world(), script::WARMUP + script::SAMPLES);
    let hash = runner.world().state_hash();
    assert_eq!(hash, 0xddb35c3a8cba6fe5);
    println!("S4 verified scripts={ENTITIES} hash={hash:016x}");
}

#[cfg(windows)]
#[test]
fn benchmark_can_read_its_own_peak_working_set() {
    assert!(working_set::peak_working_set().unwrap() > 0);
}

#[test]
fn every_script_result_has_a_visible_instance_in_the_gpu_probe() {
    let city = ScriptCity::new(BATCH_SOURCE);
    let (mut runner, _) = ScriptedRunner::with_assets(city.restore_world(), city.assets());
    runner.step().unwrap();
    city.assert_batch(runner.world(), 1);
    let before = runner.world().state_hash();
    let mut view = Projection::new(Scene::City);
    view.sync(runner.world());
    assert_eq!(xgc_render::build_draw_list(&view.world).len(), ENTITIES);
    assert_eq!(runner.world().state_hash(), before);
}

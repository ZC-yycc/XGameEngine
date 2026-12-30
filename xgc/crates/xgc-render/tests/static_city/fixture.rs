//! S1 离屏、交换链和磁盘加载使用同一个场景、材质和画质。
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use xgc_render::{
    camera_view_projection, transform_point, DrawList, GpuContext, GpuResource, MeshCache,
    QualityPreset, RenderQuality, RenderSettings, RenderStats, Renderer, ResolvedQuality,
    ResourceDesc, ResourceUsage, SHADOW_RESOLUTION,
};
use xgc_world::{
    Camera, GlobalTransform, LightKind, Material, MeshRenderer, SceneEnvironment, SceneLight,
    Transform, World,
};

pub(super) const POINT_LIGHTS: usize = 8;
pub(super) const PACKED_LIGHT_LIMIT: usize = xgc_render::MAX_LIGHTS;
pub(super) const CSM_CASCADES: usize = 4;
pub(super) const WIDTH: u32 = 1920;
pub(super) const HEIGHT: u32 = 1080;
const MODEL: &str = "builtin://cube";
const MATERIAL_COLORS: [[f32; 4]; 8] = [
    [0.75, 0.25, 0.125, 1.0],
    [0.75, 0.5, 0.125, 1.0],
    [0.75, 0.75, 0.25, 1.0],
    [0.25, 0.625, 0.125, 1.0],
    [0.125, 0.625, 0.625, 1.0],
    [0.25, 0.375, 0.75, 1.0],
    [0.625, 0.25, 0.75, 1.0],
    [0.625, 0.625, 0.625, 1.0],
];

pub(super) struct Workload {
    columns: Range<usize>,
    rows: Range<usize>,
    pub(super) instances: usize,
    pub(super) assets_subdir: &'static str,
}

impl Workload {
    pub(super) fn from_env() -> Self {
        match std::env::var("XGC_S1_INSTANCES").as_deref() {
            Ok("50000") => Self {
                // 取原网格中心，坐标、间距、房高和材质分配沿用同一生成式。
                columns: 125..375,
                rows: 100..300,
                instances: 50_000,
                assets_subdir: "xgc-s1-m2",
            },
            Ok("200000") | Err(std::env::VarError::NotPresent) => Self {
                columns: 0..500,
                rows: 0..400,
                instances: 200_000,
                assets_subdir: "xgc-s1",
            },
            Ok(value) => panic!("XGC_S1_INSTANCES 只接受 50000 或 200000，实际为 {value:?}"),
            Err(error) => panic!("读取 XGC_S1_INSTANCES 失败：{error}"),
        }
    }
}

pub(super) struct City {
    pub(super) root: PathBuf,
    materials: [Material; MATERIAL_COLORS.len()],
}

impl City {
    pub(super) fn renderer(&self, context: &GpuContext) -> (Renderer, ResolvedQuality) {
        let quality = RenderQuality {
            preset: Some(QualityPreset::Medium),
            ..RenderQuality::default()
        };
        let device_msaa = context.scene_sample_count();
        let resolved = quality.resolve(device_msaa);
        assert_eq!(resolved.shadow_resolution, SHADOW_RESOLUTION);
        let mut renderer = Renderer::new(MeshCache::new(&self.root));
        renderer.apply_project_settings(context, RenderSettings::default(), quality);

        (renderer, resolved)
    }

    pub(super) fn write_assets(assets_subdir: &str) -> Self {
        // 同批会反复拉起进程，PID 可能复用。独占新目录，不能读到上一轮的项目清单。
        let parent = std::env::var_os("XGC_S1_ASSET_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tmp"))
            .join(assets_subdir);
        fs::create_dir_all(&parent).unwrap();
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let name = format!("assets-{}-{nonce}", std::process::id());
        let root = parent.join(&name);
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("Materials")).unwrap();
        println!("S1_FIXTURE {name}");
        let materials = std::array::from_fn(|index| {
            let asset = format!("Materials/building-{index}.mat");
            let [r, g, b, a] = MATERIAL_COLORS[index];
            let roughness = 0.25 + index as f32 / 16.0;
            let metallic = index as f32 / 16.0;
            fs::write(
                root.join(&asset),
                format!(
                    "(base_color: ({r:?}, {g:?}, {b:?}, {a:?}), metallic: {metallic:?}, roughness: {roughness:?})"
                ),
            )
            .unwrap();
            Material {
                asset,
                roughness,
                ..Material::default()
            }
        });
        Self { root, materials }
    }

    pub(super) fn world(&self, workload: &Workload) -> World {
        let mut world = World::new();
        let half_pitch = -0.14_f32;
        let camera = Transform {
            position: [0.0, 10.0, 68.0],
            rotation: [half_pitch.sin(), 0.0, 0.0, half_pitch.cos()],
            ..Transform::default()
        };
        world.spawn((
            camera,
            GlobalTransform::from_local(&camera),
            Camera {
                fov_y_deg: 65.0,
                near: 0.25,
                far: 220.0,
                active: true,
            },
        ));
        for z in workload.rows.clone() {
            for x in workload.columns.clone() {
                let material = (x + 3 * z) % self.materials.len();
                let height = 0.45 + ((x * 13 + z * 17) % 19) as f32 * 0.125;
                let local = Transform {
                    position: [
                        (x as f32 - 250.0) * 0.32,
                        height * 0.5,
                        z as f32 * 0.32 - 65.0,
                    ],
                    scale: [0.23, height, 0.23],
                    ..Transform::default()
                };
                world.spawn((
                    local,
                    GlobalTransform::from_local(&local),
                    MeshRenderer {
                        model: MODEL.into(),
                    },
                    self.materials[material].clone(),
                ));
            }
        }
        let mut lights = vec![SceneLight {
            casts_shadow: true,
            ..SceneLight::directional("S1 Sun", [0.6, -1.0, 0.45], [1.0, 0.94, 0.86], 0.9)
        }];
        lights.extend((0..POINT_LIGHTS).map(|index| SceneLight {
            name: format!("S1 Point {}", index + 1),
            kind: LightKind::Point,
            position: [
                (index % 4) as f32 * 18.0 - 27.0,
                3.0,
                44.0 - (index / 4) as f32 * 42.0,
            ],
            color: [0.65, 0.78, 1.0],
            intensity: 1.25,
            range: 40.0,
            casts_shadow: false,
            ..SceneLight::default()
        }));
        world.set_environment(SceneEnvironment {
            lights,
            ambient: [0.08, 0.09, 0.12],
        });
        world
    }

    pub(super) fn assert_extraction(
        &self,
        draw_list: &DrawList,
        instances: usize,
    ) -> [usize; MATERIAL_COLORS.len()] {
        assert_eq!(draw_list.len(), instances);
        let mut material_counts = [0; MATERIAL_COLORS.len()];
        for item in &draw_list.items {
            assert_eq!(item.model.as_ref(), MODEL);
            assert!(item.has_material);
            assert!(item.pose.is_none() && item.animation.is_none());
            let index = self
                .materials
                .iter()
                .position(|mat| mat.asset == item.material_asset.as_ref())
                .expect("DrawList 引用必须指向 S1 的八份材质之一");
            assert_eq!(item.roughness, self.materials[index].roughness);
            material_counts[index] += 1;
        }
        assert_eq!(
            material_counts,
            [instances / MATERIAL_COLORS.len(); MATERIAL_COLORS.len()]
        );
        material_counts
    }

    pub(super) fn assert_assets(&self) -> Duration {
        // 渲染后用空 MeshCache 单独读一遍；文件由同一进程生成，操作系统页缓存已热。
        let mut cache = MeshCache::new(&self.root);
        let start = Instant::now();
        let mesh = cache.get(MODEL).unwrap().expect("立方体必须进入 MeshCache");
        let mut load = start.elapsed();
        assert_eq!(mesh.indices.len(), 36);
        for (index, material) in self.materials.iter().enumerate() {
            let start = Instant::now();
            let loaded = cache
                .material(&material.asset)
                .unwrap()
                .expect("S1 材质资产必须可加载");
            load += start.elapsed();
            assert_eq!(loaded.base_color, MATERIAL_COLORS[index]);
            assert_eq!(loaded.roughness, material.roughness);
            assert_eq!(loaded.metallic, index as f32 / 16.0);
        }
        load
    }
}

pub(super) fn assert_world(world: &World, instances: usize) {
    assert_eq!(world.len(), instances + 1);
    let lights = &world.environment().lights;
    assert_eq!(lights.len(), 1 + POINT_LIGHTS);
    assert_eq!(
        xgc_render::view_lights(world.environment()).count(),
        lights.len()
    );
    assert_eq!(lights[0].kind, LightKind::Directional);
    assert!(lights[0].is_active() && lights[0].casts_shadow);
    assert!(lights[1..].iter().all(|light| {
        light.kind == LightKind::Point
            && light.is_active()
            && light.range > 0.0
            && !light.casts_shadow
    }));
    let view_proj = camera_view_projection(world, WIDTH, HEIGHT).expect("必须使用场景相机");
    let [x, y, z, w] = transform_point(view_proj, [0.0, 1.0, 30.0, 1.0]);
    assert!(w > 0.0 && x.abs() < w && y.abs() < w && 0.0 < z && z < w);
}

pub(super) fn assert_frame(stats: RenderStats, instances: usize) {
    assert_eq!(stats.draws, instances);
    // 静态实例按模型合批，八份材质通过实例流传入。方向阴影与全屏 pass 另计。
    assert_eq!(stats.draw_calls, 1);
    assert_eq!(stats.passes, 2);
    assert!(stats.culled_instances < instances, "主通道必须提交可见实例");
    assert_eq!(stats.point_shadow_draw_calls, 0);
    assert_eq!(stats.ui_draws, 0);
}

pub(super) fn target(context: &GpuContext) -> GpuResource {
    // 同一张纹理经 Renderer 写入、交换链合成采样和验收回读，避免两条路径生成不同的场景。
    context
        .create_resource(&ResourceDesc::texture2d(
            "xgc-s1-display",
            "rgba8unorm-srgb",
            WIDTH,
            HEIGHT,
            vec![ResourceUsage::ColorAttachment, ResourceUsage::Sampled],
        ))
        .unwrap()
}

pub(super) fn image_hash(pixels: &[u8]) -> String {
    let hash = pixels.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

pub(super) fn assert_cascades(stats: RenderStats, instances: usize) {
    assert_eq!(stats.directional_shadow_passes, CSM_CASCADES);
    assert_eq!(stats.directional_shadow_draw_calls, CSM_CASCADES);
    if instances == 200_000 {
        assert!(stats.culled_instances > 0);
    }
    assert!((1..instances * CSM_CASCADES).contains(&stats.culled_shadow_instances));
}

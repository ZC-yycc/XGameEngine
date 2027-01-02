//! 实窗同场景基准。只在这里解除限帧，沿用播放器的设备选择、层级传播和游戏相机。
use std::fmt::Write;
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::pump_events::EventLoopExtPumpEvents;
use winit::window::{Window, WindowId};
use xgc_asset::localization::GameText;
use xgc_render::{GpuContext, MeshCache, RenderQuality, RenderSettings, Renderer, ToneMapMode};
use xgc_sim::{HierarchySystem, System, FIXED_DT};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, Transform, World,
};

#[cfg(windows)]
#[path = "../../../tests/support/thread_time.rs"]
mod thread_time;

#[path = "grid_bench/checkpoints.rs"]
mod checkpoints;
#[path = "grid_bench/patrol.rs"]
mod patrol;
#[path = "grid_bench/visibility.rs"]
mod visibility;

const MODELS: [&str; 3] = ["builtin://cube", "builtin://cylinder", "builtin://sphere"];
const SHADOW_STAGES: [&str; 9] = [
    "begin", "bounds", "fit", "targets", "casters", "pack", "upload", "encode", "submit",
];
const COLORS: [[f32; 3]; 8] = [
    [0.8, 0.06, 0.02],
    [0.04, 0.65, 0.2],
    [0.02, 0.18, 0.9],
    [0.9, 0.55, 0.08],
    [0.7, 0.16, 0.34],
    [0.16, 0.66, 0.7],
    [0.4, 0.15, 0.85],
    [0.5, 0.85, 0.1],
];

fn mixed_light(resolution: u32) -> SceneEnvironment {
    SceneEnvironment {
        ambient: [0.12; 3],
        lights: vec![SceneLight {
            casts_shadow: resolution != 0,
            shadow_resolution: resolution,
            ..SceneLight::directional("sun", [0.38, -0.26, -1.0], [1.0; 3], 2.0)
        }],
    }
}

// 将前 284 个物体分置于三个近景平台，其余仍在接影墙前。每层都有三种模型和八种材质。
fn terrace(i: usize, eye_z: f32) -> [f32; 3] {
    let (slot, width, x, y, distance) = match i {
        0..12 => (i, 4, -2.5, -1., 5.),
        12..84 => (i - 12, 12, -2., 1., 14.),
        _ => (i - 84, 20, -10., -10., 30.),
    };
    [
        x + (slot % width) as f32,
        y + (slot / width) as f32,
        eye_z - distance,
    ]
}

// 所有正式回读结束后才重放指定姿态。保留同一模型列表和作者管线，单独存线性颜色。
fn replay_layers(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    world: &mut World,
    format: wgpu::TextureFormat,
    path: &std::path::Path,
    size: u32,
    [width, height]: [u32; 2],
) {
    use xgc_render::{camera_view_projection_with_eye, SceneShading, SceneView};
    let camera = camera_view_projection_with_eye(world, width, height).unwrap();
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("grid-layer-replay"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let original = mixed_light(size);
    let mut ambient = original.clone();
    ambient.lights.clear();
    let mut direct = original.clone();
    direct.ambient = [0.; 3];
    let mut open = direct.clone();
    open.lights[0].casts_shadow = false;
    for (name, shading, env) in [
        ("lit", SceneShading::Lit, &original),
        ("base", SceneShading::BaseColor, &original),
        ("normals", SceneShading::Normals, &original),
        ("metallic", SceneShading::Metallic, &original),
        ("roughness", SceneShading::Roughness, &original),
        ("ambient", SceneShading::Lit, &ambient),
        ("direct", SceneShading::Lit, &direct),
        ("open", SceneShading::Lit, &open),
        ("restored", SceneShading::Lit, &original),
    ] {
        world.set_environment(env.clone());
        let mut view = SceneView::new(&texture, camera);
        view.shading = shading;
        let stats = renderer.render_view(gpu, world, view).unwrap();
        assert_eq!(stats.draw_calls, MODELS.len());
        let layers = if env.lights.iter().any(|light| light.casts_shadow) {
            4
        } else {
            0
        };
        assert_eq!(stats.directional_shadow_passes, layers);
        assert_eq!(renderer.surface_installations(), 1);
        let bytes = renderer.read_scene_hdr(gpu).unwrap();
        fs::write(path.with_extension(name), bytes).unwrap();
    }
}

struct Screen {
    window: Option<Arc<Window>>,
    extent: PhysicalSize<u32>,
}

impl ApplicationHandler for Screen {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.window.get_or_insert_with(|| {
            let attrs = Window::default_attributes()
                .with_title("XGC Grid")
                .with_inner_size(self.extent)
                .with_decorations(self.extent.height < 1080)
                .with_resizable(false);
            Arc::new(events.create_window(attrs).unwrap())
        });
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            panic!("测试中断");
        }
    }
}

fn main() {
    assert!(!std::hint::black_box(cfg!(debug_assertions)));
    let dir = PathBuf::from(std::env::var_os("GRID_DIR").unwrap());
    let threads = xgc_player::parallel_threads().unwrap();
    let mut events = EventLoop::new().unwrap();
    // 只接受已定义的原生客户区。1080p 在同尺寸桌面去掉边框，不更改系统显示模式。
    let (width, height) = match std::env::var("XGC_GRID_EXTENT").as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("1280x720") => (1280, 720),
        Ok("1600x900") => (1600, 900),
        Ok("1920x1080") => (1920, 1080),
        _ => panic!("未知的实窗物理尺寸"),
    };
    let extent = PhysicalSize::new(width, height);
    let mut screen = Screen {
        window: None,
        extent,
    };
    events.pump_app_events(Some(Duration::ZERO), &mut screen);
    let window = screen.window.as_ref().unwrap().clone();
    // Windows 创建窗口时可能先给出临时客户区，在启动采样前重新核实物理尺寸。
    let _ = window.request_inner_size(extent);
    events.pump_app_events(Some(Duration::ZERO), &mut screen);
    assert_eq!(window.inner_size(), extent);
    let (adapter, surface) =
        GpuContext::request_adapter(|instance| instance.create_surface(window.clone()).map(Some))
            .unwrap();
    let surface = surface.unwrap();
    let info = adapter.get_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    let mut config = surface.get_default_config(&adapter, width, height).unwrap();
    let caps = surface.get_capabilities(&adapter);
    assert!(caps.present_modes.contains(&wgpu::PresentMode::Immediate));
    config.present_mode = wgpu::PresentMode::Immediate;
    config.format = caps
        .formats
        .into_iter()
        .find(wgpu::TextureFormat::is_srgb)
        .unwrap();
    config.usage |= wgpu::TextureUsages::COPY_SRC;
    let device_trace = std::env::var_os("XGC_GRID_DEVICE").is_some();
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            required_features: if device_trace {
                wgpu::Features::TIMESTAMP_QUERY
            } else {
                wgpu::Features::empty()
            },
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        },
        None,
    ))
    .unwrap();
    surface.configure(&device, &config);
    fs::write(
        dir.join("device.txt"),
        format!(
            "{} {:?} {width}x{height} vsync=0 threads={threads}",
            info.name, info.backend
        ),
    )
    .unwrap();
    let mut gpu = GpuContext::from_arc(Arc::new(device), Arc::new(queue), info, 1);
    let text = GameText::default();
    // 只由基准作者显式传入可信源码。文件读取、编译与稳态帧时分开记录。
    let author = std::env::args_os().nth(1).map(PathBuf::from);
    if author.as_deref() == Some(std::path::Path::new("--patrol")) {
        patrol::run(&gpu, &surface, &mut events, &mut screen, &dir, threads);
        return;
    }
    let project = author.as_ref().filter(|path| path.is_dir());
    let surface_shader = author.as_ref().filter(|file| !file.is_dir()).map(|file| {
        let source = fs::read_to_string(file).expect("读取表面着色器");
        (file, source)
    });

    for line in fs::read_to_string(dir.join("plan.txt")).unwrap().lines() {
        let meshes = if let Some(root) = project {
            let assets = xgc_host::asset_paths(Some(root), &[]).with_shader_root(Some("Shaders"));
            MeshCache::with_assets(assets)
        } else {
            MeshCache::new(".")
        };
        let mut renderer = Renderer::new(meshes);
        renderer.set_parallel_threads(threads).unwrap();
        assert_eq!(renderer.parallel_threads(), threads);
        renderer.apply_project_settings(
            &gpu,
            RenderSettings {
                tone_map: ToneMapMode::Off,
                ..Default::default()
            },
            RenderQuality::default(),
        );
        let [n, moving, cols, rows, warm, samples]: [usize; 6] = line
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let mixed = moving == 3;
        // 中灰接影墙限独立运动序列，不向正式帧时测量输出样本。
        let grey = std::env::var("XGC_GRID_GREY_WALL").ok().map(|arg| {
            let value = arg.parse::<u32>().unwrap();
            assert!(mixed && matches!(value, 1024 | 2048 | 4096));
            value
        });
        let shadow_test = std::env::var("XGC_GRID_SHADOW_SIZE").ok().map(|arg| {
            let value = arg.parse::<u32>().unwrap();
            assert!(mixed && matches!(value, 1024 | 2048 | 4096));
            value
        });
        assert!(moving <= 3);
        let layout = std::env::var("XGC_GRID_LAYOUT").unwrap_or_default();
        let turning = layout == "turn";
        let interleaved = turning || layout == "interleaved";
        let terraces = interleaved || layout == "terraces";
        assert!(layout.is_empty() || (mixed && (terraces || layout == "coast")));
        assert!(!terraces || n > 284);
        let path = dir.join(format!("{n}-{moving}"));
        if project.is_some() {
            assert!(mixed);
            let begin = Instant::now();
            let refs = ["Wet.mat", "Rock.mat"];
            assert!(renderer.preload_project_materials(&gpu, &refs).unwrap());
            let elapsed = begin.elapsed().as_micros();
            let bytes = renderer.project_texture_bytes();
            if bytes != 0 {
                gpu.queue().submit([]);
                let _ = gpu.device().poll(wgpu::Maintain::Wait);
                let ready = begin.elapsed().as_micros();
                fs::write(path.with_extension("maps"), format!("{bytes} {ready}")).unwrap();
            }
            fs::write(path.with_extension("compile"), elapsed.to_string()).unwrap();
            assert!(!renderer.preload_project_materials(&gpu, &refs).unwrap());
            assert_eq!(renderer.surface_installations(), 1);
        }
        if let Some((file, source)) = &surface_shader {
            let begin = Instant::now();
            assert!(renderer
                .set_surface_shader(&gpu, &file.to_string_lossy(), source)
                .unwrap());
            fs::write(
                path.with_extension("compile"),
                begin.elapsed().as_micros().to_string(),
            )
            .unwrap();
            assert!(!renderer
                .set_surface_shader(&gpu, &file.to_string_lossy(), source)
                .unwrap());
        }
        let start = Instant::now();
        let mut world = World::new();
        let mut hierarchy = HierarchySystem::default();
        let mut env = SceneEnvironment::default();
        let sun = &mut env.lights[0];
        sun.direction = [0.5, -1.0, -1.0];
        sun.color = [1.0; 3];
        sun.intensity = 1.0;
        sun.casts_shadow = false;
        if mixed {
            env = mixed_light(grey.or(shadow_test).unwrap_or(1024));
            // 接影墙与动态物体都走普通实体、层级传播和游戏机位。
            world.spawn((
                Transform {
                    position: [0., 0., -4.0],
                    scale: [cols as f32 * 1.4, rows as f32 * 1.4, 0.2],
                    ..Default::default()
                },
                GlobalTransform::default(),
                MeshRenderer {
                    model: MODELS[0].into(),
                },
                Material {
                    base_color: if grey.is_some() {
                        [0.18, 0.18, 0.18, 1.]
                    } else {
                        Material::default().base_color
                    },
                    ..Material::default()
                },
            ));
        }
        world.set_environment(env);
        let eye = world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            Camera {
                fov_y_deg: 60.0,
                near: 0.25,
                far: 4000.0,
                active: true,
            },
        ));
        let mut objects = Vec::with_capacity(n);
        for slot in 0..n {
            // 仅改创建顺序。列优先让每一列的近景与远景相邻，逻辑格号仍决定模型、材质和运动。
            let i = if interleaved {
                (slot % rows) * cols + slot / rows
            } else {
                slot
            };
            let x = (i % cols) as f32 - (cols - 1) as f32 * 0.5;
            let y = (i / cols) as f32 - (rows - 1) as f32 * 0.5;
            let (model, material) = if mixed {
                let m = i % COLORS.len();
                let [r, g, b] = COLORS[m];
                (
                    MODELS[i % MODELS.len()],
                    Material {
                        base_color: [r, g, b, 1.0],
                        asset: if project.is_some() {
                            ["", "Wet.mat", "Rock.mat"][m % 3].into()
                        } else {
                            String::new()
                        },
                        metallic: 0.1 * m as f32,
                        metallic_override: true,
                        roughness: 0.2 + 0.1 * m as f32,
                        roughness_override: true,
                    },
                )
            } else {
                (MODELS[0], Material::default())
            };
            let key = world.spawn((
                Transform {
                    position: [x, y, 0.0],
                    scale: [0.72; 3],
                    ..Default::default()
                },
                GlobalTransform::default(),
                MeshRenderer {
                    model: model.into(),
                },
                material,
            ));
            objects.push((key, y, i));
        }
        let setup = start.elapsed().as_micros();
        let mut stamps = Vec::with_capacity(samples + 1);
        let mut updates = Vec::with_capacity(samples);
        let mut workers = Vec::with_capacity(samples);
        // 混合档在计时结束后按四种阴影配置各回读连续四帧。首张沿用计时配置。
        let end = warm + samples;
        // 诊断单独运行。含首帧和预热，采样期内不格式化也不写盘。
        let trace = std::env::var_os("XGC_GRID_TRACE").is_some();
        #[cfg(windows)]
        let mut cpu = (trace && std::env::var_os("XGC_GRID_THREAD").is_some())
            .then(|| Vec::with_capacity(end * 7));
        let pack = trace && mixed && std::env::var_os("XGC_GRID_PACK").is_some();
        #[cfg(windows)]
        if pack && cpu.is_some() && std::env::var_os("XGC_GRID_TASK_CLOCK").is_some() {
            renderer.set_rigid_pack_clock(Some(thread_time::sample));
        }
        let mut packing = Vec::with_capacity(if pack { end } else { 0 });
        let mut points = Vec::with_capacity(if trace { end * 16 } else { 0 });
        let mut uploaded = Vec::with_capacity(if trace { end } else { 0 });
        let mut shadow_steps = Vec::with_capacity(if trace && mixed { end } else { 0 });
        let shots = [1024, 0, 512, 4096];
        let probe = std::env::var("XGC_GRID_PROBE").ok();
        if let Some(key) = &probe {
            assert!(
                mixed
                    && shots
                        .iter()
                        .any(|size| *size != 0 && (0..4).any(|f| *key == format!("{size}-{f}")))
            );
        }
        let mut checkpoints = std::env::var("XGC_GRID_CHECKPOINTS").ok().map(|raw| {
            assert!(mixed && !trace && project.is_some() && !device_trace);
            checkpoints::Checkpoints::new(&path, probe.as_deref(), raw.parse().unwrap())
        });
        let extra = std::env::var_os("XGC_GRID_LAYERS").is_some();
        assert!(!extra || (probe.is_some() && project.is_some()));
        let mut submissions: Vec<(&'static str, Duration)> = Vec::new();
        let mut boundaries = Vec::new();
        if device_trace {
            assert!(trace && mixed && probe.is_none());
            // 四级阴影、主绘制、色调映射。由设备采集器跨查询集分配，整轮结束后再回读。
            let passes = u32::try_from(end).unwrap().checked_mul(6).unwrap();
            gpu.begin_pass_timings(passes).unwrap();
            submissions.reserve(end * 3);
            boundaries.reserve(end);
        }
        let finish = end + if mixed { shots.len() * 4 } else { 1 };
        let mut shadow_work = Vec::with_capacity(if mixed { finish } else { 0 });
        let mut camera_skips = Vec::with_capacity(if turning { finish } else { 0 });
        let sequence = std::env::var_os("XGC_GRID_TURN_FRAMES").is_some();
        assert!(shadow_test.is_none() || (!sequence && !trace && probe.is_none()));
        assert!(!sequence || (turning && !trace && samples == 240 && probe.is_none()));
        let mut visibility = std::env::var_os("XGC_GRID_TURN_REFERENCE").map(|previous| {
            assert!(sequence && [width, height] == [1920, 1080] && project.is_some());
            visibility::Visibility::new(&dir, PathBuf::from(previous))
        });
        let wall_depth = std::env::var_os("XGC_GRID_WALL_DEPTH").is_some();
        assert!(!wall_depth || visibility.is_some());
        let mut scan = std::env::var_os("XGC_GRID_WALL_SCAN").map(|source| {
            assert!(sequence && visibility.is_none() && [width, height] == [1920, 1080]);
            visibility::scan::Scan::open(&dir, PathBuf::from(source), n)
        });
        assert!(
            grey.is_none()
                || (sequence && scan.is_none() && visibility.is_none() && project.is_some())
        );
        let mut anchors = Vec::new();
        for frame in 0..finish + usize::from(extra) {
            let now = Instant::now();
            let capture = frame >= end;
            let measure = trace && !capture;
            #[cfg(windows)]
            let mut clock = || {
                if let Some(times) = cpu.as_mut().filter(|_| measure) {
                    times.push(thread_time::sample());
                }
            };
            #[cfg(windows)]
            clock();
            let offset = if frame == finish {
                (0..shots.len() * 4)
                    .find(|i| format!("{}-{}", shots[i / 4], i % 4) == *probe.as_ref().unwrap())
                    .unwrap()
            } else {
                frame.saturating_sub(end)
            };
            let size = shots[offset / 4];
            let pose = if capture {
                None
            } else {
                checkpoints.as_ref().and_then(|check| check.pose(frame))
            };
            let f = if capture {
                offset % 4
            } else {
                pose.unwrap_or(frame)
            };
            if frame >= warm && frame <= end {
                stamps.push(now);
                if device_trace && samples == 6000 && (frame - warm) % 240 == 0 {
                    // 用单调时钟夹住一次系统时间读取。只与外部传感器对齐，不换算 GPU 时间。
                    let start = stamps[0];
                    let before = start.elapsed().as_nanos() as u64;
                    let wall = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos() as u64;
                    anchors.push([before, wall, start.elapsed().as_nanos() as u64]);
                }
            }
            if device_trace && frame == end {
                // 最后一帧的终点已记录。此后才读取设备，正式截图不占时间戳槽位。
                let passes = gpu.finish_pass_timings().unwrap();
                if !anchors.is_empty() {
                    fs::write(
                        path.with_extension("anchors"),
                        serde_json::to_vec(&anchors).unwrap(),
                    )
                    .unwrap();
                }
                let ticks: Vec<_> = passes
                    .iter()
                    .map(|t| (t.label, t.start.as_nanos() as u64, t.end.as_nanos() as u64))
                    .collect();
                let calls: Vec<_> = submissions
                    .iter()
                    .map(|(name, time)| (*name, time.as_nanos() as u64))
                    .collect();
                fs::write(
                    path.with_extension("device"),
                    serde_json::to_vec(&serde_json::json!({
                        "period_ns": gpu.queue().get_timestamp_period(),
                        "boundaries": boundaries, "passes": ticks, "submissions": calls,
                    }))
                    .unwrap(),
                )
                .unwrap();
            }
            let dx = ((f % 60).abs_diff(30) as f32 - 15.0) * 0.002 * rows as f32;
            let position = [if mixed { dx * 0.5 } else { dx }, 0.0, rows as f32];
            if mixed && ((offset > 0 && offset % 4 == 0) || (frame == end && grey.is_some())) {
                world.set_environment(mixed_light(size));
            }
            if moving == 2 && frame != 0 {
                // 批量档只有独立相机在动，保持首帧已传播的实例不变。
                world.get_mut::<GlobalTransform>(eye).unwrap().position = position;
            } else {
                let camera = world.get_mut::<Transform>(eye).unwrap();
                camera.position = position;
                if turning {
                    // 横移不变，每 240 步向左右各转 40 度。正式采样和独立全帧回读共用同一路线。
                    let phase = std::f32::consts::TAU * (f % 240) as f32 / 240.;
                    let (s, c) = (20_f32.to_radians() * phase.cos()).sin_cos();
                    camera.rotation = [0., s, 0., c];
                }
            }
            if mixed {
                for &(key, y, i) in &objects {
                    let x = (i % cols) as f32 - (cols - 1) as f32 * 0.5;
                    let (s, c) = (f as f32 * 0.041 + (i % 47) as f32 * 0.23).sin_cos();
                    let tr = world.get_mut::<Transform>(key).unwrap();
                    let [x, y, z] = if terraces && i < 284 {
                        terrace(i, rows as f32)
                    } else {
                        [x, y, 0.]
                    };
                    tr.position = [x + 0.09 * c, y + 0.13 * s, z + 0.6 * c];
                    tr.rotation = [0., s, 0., c];
                }
            }
            if moving == 1 {
                for &(key, y, i) in &objects {
                    let offset = (((f + i) % 24).abs_diff(12) as f32 - 6.0) * 0.02;
                    world.get_mut::<Transform>(key).unwrap().position[1] = y + offset;
                }
            }
            if frame >= warm && !capture {
                updates.push(now.elapsed().as_micros());
            }
            if measure {
                points.push((frame, "update", now.elapsed().as_nanos()));
                #[cfg(windows)]
                clock();
            }
            if moving != 2 || frame == 0 {
                hierarchy.run(&mut world, FIXED_DT);
            }
            if frame == end {
                if let Some(requested) = shadow_test {
                    // 终点时间已记下。先核实计时所用图层和相位零画面，再回到统一的 16 张对照。
                    let target = surface.get_current_texture().unwrap();
                    let (_, planes) = renderer
                        .probe_rigid_game(&gpu, &target.texture, &world, &text)
                        .unwrap();
                    assert_eq!(planes.shadow_size, requested);
                    assert_eq!(planes.depth.len(), 16 * (requested as usize).pow(2));
                    let pixels = gpu
                        .read_texture_rgba8(&target.texture, width, height)
                        .unwrap();
                    fs::write(path.with_extension("sample"), pixels).unwrap();
                    fs::write(path.with_extension("size"), planes.shadow_size.to_string()).unwrap();
                    window.pre_present_notify();
                    target.present();
                    world.set_environment(mixed_light(shots[0]));
                }
            }
            if measure {
                points.push((frame, "hierarchy", now.elapsed().as_nanos()));
                #[cfg(windows)]
                clock();
            }
            if frame == finish {
                replay_layers(
                    &gpu,
                    &mut renderer,
                    &mut world,
                    config.format,
                    &dir.join(format!("{n}-{size}-{f}")),
                    size,
                    [width, height],
                );
                break;
            }
            if measure {
                if pack {
                    renderer.begin_rigid_pack_markers();
                } else {
                    renderer.begin_cpu_markers();
                }
            }
            let (stats, target, wait) = if pose.is_some()
                || (capture
                    && probe
                        .as_ref()
                        .is_some_and(|key| *key == format!("{size}-{f}")))
            {
                let target = surface.get_current_texture().unwrap();
                let (stats, planes) = renderer
                    .probe_rigid_game(&gpu, &target.texture, &world, &text)
                    .unwrap();
                assert_eq!(planes.shadow_size, size);
                if let Some(check) = &mut checkpoints {
                    let rgba = gpu
                        .read_texture_rgba8(&target.texture, width, height)
                        .unwrap();
                    check.record(&dir, frame, &planes, &rgba);
                }
                if capture {
                    for (name, bytes) in [
                        ("frame", planes.frame),
                        ("instances", planes.instances),
                        ("casters", planes.casters),
                        ("depth", planes.depth),
                        ("hdr", planes.hdr),
                    ] {
                        fs::write(dir.join(format!("{n}-{size}-{f}.{name}")), &bytes).unwrap();
                    }
                }
                (stats, target, None)
            } else {
                // 这个窗口由外部固定步驱动，世界已推进。场景和显示转换仍属同一帧。
                let scene = renderer
                    .prepare_game_frame(&gpu, [width, height], config.format, &world, &text)
                    .unwrap();
                let ready = measure.then(|| now.elapsed().as_nanos());
                #[cfg(windows)]
                clock();
                let target = surface.get_current_texture().unwrap();
                let acquired = measure.then(|| now.elapsed().as_nanos());
                #[cfg(windows)]
                clock();
                let stats = scene.render_to(&target.texture).unwrap();
                (stats, target, ready.zip(acquired))
            };
            if measure {
                for &(name, at) in renderer.end_cpu_markers() {
                    points.push((frame, name, at.duration_since(now).as_nanos()));
                }
                let (ready, acquired) = wait.expect("采样帧必须记录实际取帧等待");
                points.push((frame, "ready", ready));
                points.push((frame, "acquire", acquired));
                points.push((frame, "finish", now.elapsed().as_nanos()));
                #[cfg(windows)]
                clock();
                uploaded.push(renderer.last_instance_upload_bytes());
                if pack {
                    packing.push(renderer.take_rigid_pack_timings().expect("分组刚体打包"));
                }
                if mixed {
                    let marks = renderer.shadow_cpu_markers();
                    assert!(marks.iter().map(|m| m.0).eq(SHADOW_STAGES));
                    let ns: [u64; 8] =
                        std::array::from_fn(|i| (marks[i + 1].1 - marks[i].1).as_nanos() as u64);
                    shadow_steps.push((ns, renderer.last_batch_rebuilds().3));
                }
            }
            assert_eq!(stats.draws, n + usize::from(mixed));
            if turning {
                assert!(stats.culled_instances < stats.draws);
                camera_skips.push(stats.culled_instances);
            } else {
                assert_eq!(stats.culled_instances, 0);
            }
            let layers = if mixed && size != 0 { 4 } else { 0 };
            assert_eq!(stats.directional_shadow_passes, layers);
            assert_eq!(stats.ui_draws, 0);
            if turning {
                // 转向时近级投影可以出画。基准脚本在同相位逐帧比较投射量。
                assert!(stats.directional_shadow_draw_calls <= layers * MODELS.len());
                assert!(stats.culled_shadow_instances <= layers * stats.draws);
            } else if terraces {
                // 每级必须画齐三种模型。连续平台的远级也可能排除整组画外投射体。
                assert_eq!(stats.directional_shadow_draw_calls, layers * MODELS.len());
                let partial = if interleaved {
                    layers.saturating_sub(1)
                } else {
                    layers
                };
                assert!(stats.culled_shadow_instances <= partial * (stats.draws - MODELS.len()));
            } else {
                let skipped = stats.culled_shadow_instances / stats.draws;
                assert_eq!(stats.culled_shadow_instances, skipped * stats.draws);
                assert!(skipped == 0 || skipped < layers);
                assert_eq!(
                    stats.directional_shadow_draw_calls,
                    (layers - skipped) * MODELS.len()
                );
            }
            if mixed {
                shadow_work.push([
                    stats.directional_shadow_draw_calls,
                    stats.culled_shadow_instances,
                ]);
                assert_eq!(stats.draw_calls, MODELS.len());
                if project.is_some() {
                    assert_eq!(renderer.surface_installations(), 1);
                }
            }
            if frame >= warm && !capture {
                workers.push(renderer.last_view_workers());
            }
            if sequence && (warm..end).contains(&frame) {
                assert_eq!(window.inner_size(), extent);
                let pixels = gpu
                    .read_texture_rgba8(&target.texture, width, height)
                    .unwrap();
                if let Some(expected) = grey.filter(|_| frame == warm) {
                    let (_, planes) = renderer
                        .probe_rigid_game(&gpu, &target.texture, &world, &text)
                        .unwrap();
                    assert_eq!(planes.shadow_size, expected);
                    assert_eq!(planes.depth.len(), 16 * (expected as usize).pow(2));
                    assert!(
                        pixels
                            == gpu
                                .read_texture_rgba8(&target.texture, width, height)
                                .unwrap()
                    );
                    fs::write(path.with_extension("grey"), planes.shadow_size.to_string()).unwrap();
                }
                if let Some(scan) = &mut scan {
                    let step = frame - warm;
                    scan.inspect(step, &world, &pixels);
                    if scan.needs_depth(step) {
                        for resolution in [1024, 2048, 4096] {
                            if resolution != size {
                                world.set_environment(mixed_light(resolution));
                            }
                            let (_, planes) = renderer
                                .probe_rigid_game(&gpu, &target.texture, &world, &text)
                                .unwrap();
                            assert_eq!(planes.shadow_size, resolution);
                            let rgba = gpu
                                .read_texture_rgba8(&target.texture, width, height)
                                .unwrap();
                            if resolution == size {
                                assert!(pixels == rgba, "取深度时画面变化，帧 {step}");
                            }
                            scan.depth(step, &planes, &rgba);
                        }
                        world.set_environment(mixed_light(size));
                        renderer
                            .render_game(&gpu, &target.texture, &world, &text)
                            .unwrap();
                        assert!(
                            pixels
                                == gpu
                                    .read_texture_rgba8(&target.texture, width, height)
                                    .unwrap(),
                            "恢复 1024 阴影时画面变化，帧 {step}"
                        );
                    }
                }
                if let Some(proof) = &mut visibility {
                    let step = frame - warm;
                    if proof.record(step, &world, &pixels) && wall_depth {
                        // 用同一世界再次绘制，只读本步。实窗颜色完全一致才保存四层深度。
                        let (_, planes) = renderer
                            .probe_rigid_game(&gpu, &target.texture, &world, &text)
                            .unwrap();
                        assert_eq!(planes.shadow_size, size);
                        let replay = gpu
                            .read_texture_rgba8(&target.texture, width, height)
                            .unwrap();
                        assert!(replay == pixels, "取深度时画面变化，帧 {step}");
                        fs::write(dir.join(format!("wall-{step}.frame")), planes.frame).unwrap();
                        fs::write(dir.join(format!("wall-{step}.depth")), planes.depth).unwrap();
                    }
                }
                fs::write(dir.join(format!("turn-{}.rgba", frame - warm)), pixels).unwrap();
            }
            if capture {
                assert_eq!(window.inner_size(), extent);
                let pixels = gpu
                    .read_texture_rgba8(&target.texture, width, height)
                    .unwrap();
                if mixed {
                    fs::write(dir.join(format!("{n}-{size}-{f}.rgba")), &pixels).unwrap();
                }
                // 固定相位与连续转向序列不是同一姿态。只在独立几何复核中取原峰值的三档深度。
                if let Some(check) = scan.as_mut().filter(|_| n == 32768 && size == 1024) {
                    for resolution in [1024, 2048, 4096] {
                        world.set_environment(mixed_light(resolution));
                        let (_, planes) = renderer
                            .probe_rigid_game(&gpu, &target.texture, &world, &text)
                            .unwrap();
                        assert_eq!(planes.shadow_size, resolution);
                        let rgba = gpu
                            .read_texture_rgba8(&target.texture, width, height)
                            .unwrap();
                        if resolution == size {
                            assert!(pixels == rgba, "相位零组的探针改变画面");
                        }
                        check.peak(f, &world, &planes, &rgba);
                    }
                    world.set_environment(mixed_light(size));
                    renderer
                        .render_game(&gpu, &target.texture, &world, &text)
                        .unwrap();
                    assert!(
                        pixels
                            == gpu
                                .read_texture_rgba8(&target.texture, width, height)
                                .unwrap()
                    );
                }
                if frame == end {
                    let mut encoder = png::Encoder::new(
                        File::create(path.with_extension("png")).unwrap(),
                        width,
                        height,
                    );
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(&pixels)
                        .unwrap();
                    let mut csv = format!("{setup},{}\n", stats.draw_calls);
                    for (pair, us) in stamps.windows(2).zip(&updates) {
                        writeln!(csv, "{},{}", (pair[1] - pair[0]).as_micros(), us).unwrap();
                    }
                    // 插入固定姿态及同步读回的进程不产生可用于计时的文件。
                    if checkpoints.is_none() && !sequence {
                        fs::write(path.with_extension("csv"), csv).unwrap();
                    }
                    fs::write(
                        path.with_extension("workers"),
                        serde_json::to_vec(&workers).unwrap(),
                    )
                    .unwrap();
                }
            }
            window.pre_present_notify();
            target.present();
            if measure {
                points.push((frame, "present", now.elapsed().as_nanos()));
            }
            events.pump_app_events(Some(Duration::ZERO), &mut screen);
            if measure {
                points.push((frame, "events", now.elapsed().as_nanos()));
                #[cfg(windows)]
                clock();
                if device_trace {
                    let passes = gpu.drain_submission_timings(&mut submissions).unwrap();
                    boundaries.push((passes, submissions.len()));
                }
            }
        }
        if mixed {
            assert_eq!(shadow_work.len(), finish);
            if turning {
                assert_eq!(camera_skips.len(), finish);
                fs::write(
                    path.with_extension("camera"),
                    serde_json::to_vec(&camera_skips).unwrap(),
                )
                .unwrap();
            }
            // 16 张正式画面都已读取并呈现。此后才查开关，仅取最后一帧仍驻留的线性颜色。
            if std::env::var_os("XGC_GRID_FINAL_HDR").is_some() {
                assert!(probe.is_none() && !trace && !extra);
                let size = shots.last().unwrap();
                let bytes = renderer.read_scene_hdr(&gpu).unwrap();
                fs::write(dir.join(format!("{n}-{size}-3.hdr")), bytes).unwrap();
            }
            fs::write(
                path.with_extension("cascades"),
                serde_json::to_vec(&(layout, shadow_work)).unwrap(),
            )
            .unwrap();
        }
        if trace {
            #[cfg(windows)]
            if let Some(cpu) = cpu {
                assert_eq!(cpu.len(), end * 7);
                fs::write(
                    path.with_extension("thread"),
                    serde_json::to_vec(&cpu).unwrap(),
                )
                .unwrap();
            }
            if pack {
                fs::write(
                    path.with_extension("packing"),
                    serde_json::to_vec(&packing).unwrap(),
                )
                .unwrap();
            }
            if mixed {
                fs::write(
                    path.with_extension("shadows"),
                    serde_json::to_vec(&(&SHADOW_STAGES[1..], shadow_steps)).unwrap(),
                )
                .unwrap();
            }
            fs::write(
                path.with_extension("uploads"),
                serde_json::to_vec(&uploaded).unwrap(),
            )
            .unwrap();
            fs::write(
                path.with_extension("trace"),
                serde_json::to_vec(&points).unwrap(),
            )
            .unwrap();
        }
    }
}

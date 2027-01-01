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
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, Transform, World,
};

const W: u32 = 1280;
const H: u32 = 720;

#[derive(Default)]
struct Screen(Option<Arc<Window>>);

impl ApplicationHandler for Screen {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.0.get_or_insert_with(|| {
            let attrs = Window::default_attributes()
                .with_title("XGC Grid")
                .with_inner_size(PhysicalSize::new(W, H))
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
    let mut screen = Screen::default();
    events.pump_app_events(Some(Duration::ZERO), &mut screen);
    let window = screen.0.as_ref().unwrap().clone();
    // Windows 创建窗口时可能先给出临时客户区，在启动采样前重新核实物理尺寸。
    let _ = window.request_inner_size(PhysicalSize::new(W, H));
    events.pump_app_events(Some(Duration::ZERO), &mut screen);
    assert_eq!(window.inner_size(), PhysicalSize::new(W, H));
    let (_, adapter, surface) =
        GpuContext::request_adapter(|instance| instance.create_surface(window.clone()).map(Some))
            .unwrap();
    let surface = surface.unwrap();
    let info = adapter.get_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    let mut config = surface.get_default_config(&adapter, W, H).unwrap();
    let caps = surface.get_capabilities(&adapter);
    assert!(caps.present_modes.contains(&wgpu::PresentMode::Immediate));
    config.present_mode = wgpu::PresentMode::Immediate;
    config.format = caps
        .formats
        .into_iter()
        .find(wgpu::TextureFormat::is_srgb)
        .unwrap();
    config.usage |= wgpu::TextureUsages::COPY_SRC;
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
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
            "{} {:?} {W}x{H} vsync=0 threads={threads}",
            info.name, info.backend
        ),
    )
    .unwrap();
    let gpu = GpuContext::from_arc(Arc::new(device), Arc::new(queue), info, 1);
    let text = GameText::default();

    for line in fs::read_to_string(dir.join("plan.txt")).unwrap().lines() {
        let mut renderer = Renderer::new(MeshCache::new("."));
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
        let path = dir.join(format!("{n}-{moving}"));
        let start = Instant::now();
        let mut world = World::new();
        let mut hierarchy = HierarchySystem::default();
        let mut env = SceneEnvironment::default();
        let sun = &mut env.lights[0];
        sun.direction = [0.5, -1.0, -1.0];
        sun.color = [1.0; 3];
        sun.intensity = 1.0;
        sun.casts_shadow = false;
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
        for i in 0..n {
            let x = (i % cols) as f32 - (cols - 1) as f32 * 0.5;
            let y = (i / cols) as f32 - (rows - 1) as f32 * 0.5;
            let key = world.spawn((
                Transform {
                    position: [x, y, 0.0],
                    scale: [0.72; 3],
                    ..Default::default()
                },
                GlobalTransform::default(),
                MeshRenderer {
                    model: "builtin://cube".into(),
                },
                Material::default(),
            ));
            objects.push((key, y));
        }
        let setup = start.elapsed().as_micros();
        let mut stamps = Vec::with_capacity(samples + 1);
        let mut updates = Vec::with_capacity(samples);
        let mut workers = Vec::with_capacity(samples);
        for frame in 0..=warm + samples {
            let now = Instant::now();
            let capture = frame == warm + samples;
            let f = if capture { 0 } else { frame };
            if frame >= warm {
                stamps.push(now);
            }
            let dx = ((f % 60).abs_diff(30) as f32 - 15.0) * 0.002 * rows as f32;
            let position = [dx, 0.0, rows as f32];
            if moving == 2 && frame != 0 {
                // 批量档只有独立相机在动，保持首帧已传播的实例不变。
                world.get_mut::<GlobalTransform>(eye).unwrap().position = position;
            } else {
                world.get_mut::<Transform>(eye).unwrap().position = position;
            }
            if moving == 1 {
                for (i, &(key, y)) in objects.iter().enumerate() {
                    let offset = (((f + i) % 24).abs_diff(12) as f32 - 6.0) * 0.02;
                    world.get_mut::<Transform>(key).unwrap().position[1] = y + offset;
                }
            }
            if frame >= warm && !capture {
                updates.push(now.elapsed().as_micros());
            }
            if moving != 2 || frame == 0 {
                hierarchy.run(&mut world, FIXED_DT);
            }
            let target = surface.get_current_texture().unwrap();
            let stats = renderer
                .render_game(&gpu, &target.texture, &world, &text)
                .unwrap();
            assert_eq!((stats.draws, stats.culled_instances), (n, 0));
            assert_eq!(stats.directional_shadow_draw_calls + stats.ui_draws, 0);
            if frame >= warm && !capture {
                workers.push(renderer.last_view_workers());
            }
            if capture {
                assert_eq!(window.inner_size(), PhysicalSize::new(W, H));
                let pixels = gpu.read_texture_rgba8(&target.texture, W, H).unwrap();
                let mut encoder =
                    png::Encoder::new(File::create(path.with_extension("png")).unwrap(), W, H);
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
                fs::write(path.with_extension("csv"), csv).unwrap();
                fs::write(
                    path.with_extension("workers"),
                    serde_json::to_vec(&workers).unwrap(),
                )
                .unwrap();
            }
            window.pre_present_notify();
            target.present();
            events.pump_app_events(Some(Duration::ZERO), &mut screen);
        }
    }
}

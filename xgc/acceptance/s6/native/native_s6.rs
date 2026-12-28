//! S6 隔离入口。编辑器、视口和原生 Painter 仍走生产路径。

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui_wgpu::WgpuSetup;
use eframe::xgc_s6_surface::{self as surface, Receipt, WindowFrame};
use xgc_reflect::Value;
use xgc_render::RenderStats;
use xgc_world::{MeshRenderer, Name, Parent};

use super::{egui, wgpu, EditorApp, EditorState, EntityId, NativePluginTrust};

mod actions;

const WARMUP: usize = 12;
const HASH: u64 = 0xac57_d14b_6fbf_aecc;
const BUILDING: EntityId = EntityId::from_raw(2);
const VIEWPORT_PASSES: [&str; 7] = [
    "xgc-shadow-pass",
    "xgc-shadow-pass",
    "xgc-shadow-pass",
    "xgc-shadow-pass",
    "xgc-instanced-pass",
    "xgc-msaa-resolve-pass",
    "xgc-tone-map-pass",
];

type PassTicks = (&'static str, [u64; 2]);
type Output = Rc<RefCell<Option<Report>>>;
type DeviceLoss = Arc<Mutex<Option<(wgpu::DeviceLostReason, String)>>>;

struct Report {
    period: f64,
    adapter: wgpu::AdapterInfo,
    features: wgpu::Features,
    msaa: u32,
    stats: RenderStats,
    frames: Vec<WindowFrame>,
    gpu: Option<(Vec<PassTicks>, Vec<u64>)>,
}

struct NativeCity<'a> {
    app: EditorApp<'a>,
    timed: bool,
    samples: usize,
    queries: Option<Arc<wgpu::QuerySet>>,
    output: Output,
    device_loss: DeviceLoss,
    pending: Option<Receipt>,
    frames: Vec<WindowFrame>,
    frame_index: usize,
    ui_calls: usize,
    finished: bool,
    actions: Option<actions::Session>,
}

impl eframe::App for NativeCity<'_> {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        assert_eq!(input.viewport_id, egui::ViewportId::ROOT);
        if let Some(actions) = &mut self.actions {
            actions.input(input);
        }
        self.frame_index += 1;
        self.ui_calls = 0;
        if let Some(receipt) = self.pending.take() {
            let report = receipt
                .lock()
                .unwrap()
                .take()
                .expect("上一帧未完成原生提交");
            if let Some(first) = self.frames.first() {
                assert_eq!(first.hwnd, report.hwnd);
                assert_eq!(first.viewport_rect, report.viewport_rect);
                assert_eq!(first.surface.format, report.surface.format);
                assert_eq!(
                    first.surface.present_mode_wgpu,
                    report.surface.present_mode_wgpu
                );
            }
            self.frames.push(report);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.ui_calls += 1;
        if self.finished {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let Some(actions) = &mut self.actions {
            if self.output.borrow().is_some() {
                assert_eq!(self.ui_calls, 1);
                if actions.update(&mut self.app, ctx, frame) {
                    let device = &frame.wgpu_render_state().unwrap().device;
                    let _ = device.poll(wgpu::Maintain::Wait);
                    let loss = self.device_loss.lock().unwrap();
                    assert!(loss.is_none(), "操作期间设备丢失 {loss:?}");
                    self.finished = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    ctx.request_repaint();
                }
                return;
            }
        }
        if self.frame_index <= WARMUP {
            self.app.update(ctx, frame);
            ctx.request_repaint();
            return;
        }
        assert_eq!(
            self.ui_calls, 1,
            "一帧多次 egui update 会增加额外生产视口提交"
        );
        let render_state = frame
            .wgpu_render_state()
            .expect("生产 wgpu backend")
            .clone();
        if self.frames.len() == self.samples {
            // 最后一帧的原生 submit 和 present 已返回，后续 GPU 等待在样本之外。
            check_city(&self.app.state);
            let viewport = self.app.viewport.as_mut().expect("原生生产视口");
            let period = f64::from(render_state.queue.get_timestamp_period());
            let gpu = self.queries.take().map(|queries| {
                assert!(period.is_finite() && period > 0.0);
                let scene = viewport.context.finish_pass_ticks().unwrap();
                let window = viewport
                    .context
                    .read_timestamps(&queries, (self.samples * 2) as u32)
                    .unwrap();
                validate_ticks(&scene, &window, self.samples);
                (scene, window)
            });
            assert_eq!(gpu.is_some(), self.timed);
            let _ = render_state.device.poll(wgpu::Maintain::Wait);
            assert!(
                self.device_loss.lock().unwrap().is_none(),
                "S6 GPU 设备丢失"
            );
            assert!(self
                .frames
                .iter()
                .all(|row| row.surface.format == render_state.target_format));
            self.output.borrow_mut().replace(Report {
                period,
                adapter: render_state.adapter.get_info(),
                features: render_state.device.features(),
                msaa: viewport.context.scene_sample_count(),
                stats: self.app.native_s6_stats.expect("生产视口统计"),
                frames: std::mem::take(&mut self.frames),
                gpu,
            });
            if self.actions.is_some() {
                ctx.request_repaint();
            } else {
                self.finished = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if self.timed && self.frames.is_empty() {
            let viewport = self.app.viewport.as_mut().expect("预热未生成视口");
            viewport
                .context
                .begin_pass_timings((self.samples * VIEWPORT_PASSES.len()) as u32)
                .unwrap();
            self.queries = Some(Arc::new(render_state.device.create_query_set(
                &wgpu::QuerySetDescriptor {
                    label: Some("xgc-s6-egui-surface-pass-ticks"),
                    ty: wgpu::QueryType::Timestamp,
                    count: (self.samples * 2) as u32,
                },
            )));
        }
        self.app.update(ctx, frame);
        assert!(self.app.state.is_dirty());
        assert_eq!(self.app.state.selected(), Some(BUILDING));
        assert!(!self.app.state.is_playing());
        let viewport = self.app.viewport.as_ref().expect("原生生产视口");
        assert_eq!(viewport.size, [800, 450]);
        assert_eq!(
            [viewport.texture.width(), viewport.texture.height()],
            [800, 450]
        );
        assert_eq!(viewport.context.scene_sample_count(), 4);
        assert!(std::ptr::eq(
            viewport.context.device(),
            render_state.device.as_ref()
        ));
        assert!(std::ptr::eq(
            viewport.context.queue(),
            render_state.queue.as_ref()
        ));
        assert!(matches!(viewport.id, egui::TextureId::User(_)));
        assert!(render_state.renderer.read().texture(&viewport.id).is_some());
        let stats = self.app.native_s6_stats.expect("生产视口渲染失败");
        assert_eq!(stats.draws, 2_000);
        assert!(stats.draw_calls > 0 && stats.passes >= 2, "{stats:?}");
        assert_eq!(stats.directional_shadow_passes, 4);
        assert_eq!(stats.directional_shadow_draw_calls, 4);
        assert!(self.pending.is_none());
        self.pending = Some(surface::request(
            ctx,
            self.frames.len() as u32,
            self.queries.clone(),
            viewport.id,
        ));
        ctx.request_repaint();
    }
}

fn check_city(state: &EditorState) {
    assert_eq!(state.project_name(), Some("S6 Editor City"));
    let world = state.world();
    assert_eq!(world.len(), 50_000);
    assert_eq!(world.count::<Parent>(), 49_949);
    assert_eq!(world.count::<MeshRenderer>(), 2_000);
    assert_eq!(world.state_hash(), HASH);
}

fn select_city_building(state: &mut EditorState) {
    let key = state.world().key(BUILDING).unwrap();
    assert_eq!(
        state.world().get::<Name>(key).unwrap().value,
        "building-000-002"
    );
    state.select(Some(BUILDING));
    let name = state
        .inspector()
        .into_iter()
        .find(|row| row.name == "core.name")
        .unwrap();
    state
        .edit_field(
            BUILDING,
            name.id,
            "value",
            Value::String("building-000-002X".into()),
        )
        .unwrap();
    assert_ne!(state.world().state_hash(), HASH);
    assert!(state.undo().unwrap());
    assert!(state.redo().unwrap());
    assert!(state.undo().unwrap());
    assert!(!state.can_undo() && state.can_redo());
    assert!(state.is_dirty());
    check_city(state);
}

pub(super) fn run(
    path: Option<PathBuf>,
    trust: NativePluginTrust<'_>,
    mode: OsString,
) -> eframe::Result {
    assert!(!cfg!(debug_assertions), "S6 需要 Release");
    let samples = 30;
    let timed = match mode.to_str() {
        Some("timestamps") => true,
        Some("control" | "actions") => false,
        _ => panic!("XGC_S6_WINDOW_MODE 应为 control、actions 或 timestamps"),
    };
    let mut state = EditorState::open(&path.expect("需要封存的 S6 Editor City 项目目录")).unwrap();
    check_city(&state);
    select_city_building(&mut state);
    let mut options = super::native_options();
    options.viewport = options.viewport.with_inner_size([1280., 720.]);
    if mode == "actions" {
        surface::install_input(&mut options);
    }
    assert!(options.multisampling <= 1, "egui 需直接绘到原生交换链");
    let WgpuSetup::CreateNew {
        supported_backends,
        device_descriptor,
        ..
    } = &mut options.wgpu_options.wgpu_setup
    else {
        panic!("需要 eframe 默认适配器选择");
    };
    *supported_backends = wgpu::Backends::VULKAN;
    let default_descriptor = device_descriptor.clone();
    *device_descriptor = Arc::new(move |adapter| {
        let info = adapter.get_info();
        assert_eq!(info.backend, wgpu::Backend::Vulkan);
        assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
        let mut descriptor = default_descriptor(adapter);
        if timed {
            let feature = wgpu::Features::TIMESTAMP_QUERY;
            assert!(
                adapter.features().contains(feature),
                "适配器缺少 descriptor 时间戳能力：{info:?}"
            );
            descriptor.required_features |= feature;
        }
        descriptor
    });
    options.wgpu_options.on_surface_error = Arc::new(|err| panic!("原生 surface 丢帧：{err}"));
    println!(
        "s6 window_mode={} requested_present_mode={:?} max_latency={:?}",
        mode.to_string_lossy(),
        options.wgpu_options.present_mode,
        options.wgpu_options.desired_maximum_frame_latency
    );
    let output = Output::default();
    let result = output.clone();
    let device_loss = DeviceLoss::default();
    let lost = device_loss.clone();
    let after = lost.clone();
    let mut app = EditorApp::new(state, trust);
    app.status = Some("已撤销".into());
    eframe::run_native(
        "XGC Editor",
        options,
        Box::new(move |creation| {
            let device = &creation
                .wgpu_render_state
                .as_ref()
                .expect("生产 wgpu backend")
                .device;
            assert_eq!(
                device.features().contains(wgpu::Features::TIMESTAMP_QUERY),
                timed
            );
            device.set_device_lost_callback(move |reason, message| {
                lost.lock().unwrap().replace((reason, message));
            });
            Ok(Box::new(NativeCity {
                app,
                timed,
                samples,
                queries: None,
                output: result,
                device_loss,
                pending: None,
                frames: Vec::with_capacity(samples),
                frame_index: 0,
                ui_calls: 0,
                finished: false,
                actions: (mode == "actions").then(actions::Session::default),
            }))
        }),
    )?;
    let report = output.borrow_mut().take().expect("窗口在采样完成前退出");
    assert_eq!(report.frames.len(), samples);
    // wgpu 23 在最后一个句柄释放时也执行回调。采样和操作完成前已分别等待并拒绝任何回调。
    let loss = after.lock().unwrap().take();
    let reason = match loss {
        Some((wgpu::DeviceLostReason::Dropped, _)) => "Dropped",
        Some((wgpu::DeviceLostReason::Destroyed, _)) => "Destroyed",
        None => "None",
        other => panic!("关闭时设备异常 {other:?}"),
    };
    println!("s6 device_callback_after_close={reason}");
    print_report(&report);
    Ok(())
}

fn validate_ticks(scene: &[PassTicks], window: &[u64], samples: usize) {
    assert_eq!(scene.len(), VIEWPORT_PASSES.len() * samples);
    assert_eq!(window.len(), samples * 2);
    let mut previous_surface_end = 0;
    for (passes, surface) in scene
        .chunks_exact(VIEWPORT_PASSES.len())
        .zip(window.chunks_exact(2))
    {
        for ((label, [start, end]), expected) in passes.iter().zip(VIEWPORT_PASSES) {
            assert_eq!(*label, expected);
            assert!(*start > 0 && start <= end, "{label} GPU 时间戳无效");
        }
        let viewport_start = passes.iter().map(|(_, [start, _])| *start).min().unwrap();
        let viewport_end = passes.iter().map(|(_, [_, end])| *end).max().unwrap();
        assert_eq!(viewport_end, passes.last().unwrap().1[1]);
        assert!(previous_surface_end <= viewport_start && viewport_start < viewport_end);
        assert!(
            viewport_end <= surface[0] && surface[0] < surface[1],
            "视口与交换链 pass 的 GPU 时间戳顺序错误"
        );
        previous_surface_end = surface[1];
    }
}

fn print_report(report: &Report) {
    let first = &report.frames[0];
    println!("s6 adapter={:?} surface_format={:?} enabled_features={:?} timestamp_period_ns={} pid={} hwnd=0x{:x} client_px={:?} native_scale={} pixels_per_point={} viewport_texels=[800, 450] viewport_rect={:?} viewport_indices={} entity_count=50000 parents=49949 hash={HASH:016x} msaa={} stats={:?}",
        report.adapter, first.surface.format, report.features, report.period, std::process::id(), first.hwnd, first.client, first.scale, first.pixels_per_point, first.viewport_rect, first.viewport_indices, report.msaa, report.stats);
    let millis = |duration: Duration| duration.as_secs_f64() * 1_000.0;
    for (index, frame) in report.frames.iter().enumerate() {
        let surface = frame.surface;
        let returned = frame.returned.duration_since(first.returned).as_nanos();
        println!("s6 native_frame={index} returned_ns={returned} surface_extent_px={:?} surface_format={:?} surface_samples={} surface_present_mode_requested={:?} surface_present_mode_wgpu={:?} meshes={} update_wall_ms={:.6} tessellation_wall_ms={:.6} painter_wall_ms={:.6} acquire_wall_ms={:.6} submit_wall_ms={:.6} present_wall_ms={:.6}",
            surface.extent, surface.format, surface.sample_count, surface.present_mode_requested, surface.present_mode_wgpu,
            frame.meshes, millis(frame.update_wall), millis(frame.tessellate_wall), millis(frame.painter_wall), millis(surface.acquire_wall), millis(surface.submit_wall), millis(surface.present_wall));
    }
    let cpu = |select: fn(&WindowFrame) -> Duration| {
        report
            .frames
            .iter()
            .map(|row| millis(select(row)))
            .collect()
    };
    summarize(
        "native_editor_update_wall_includes_viewport_submit",
        cpu(|row| row.update_wall),
    );
    summarize(
        "native_editor_tessellation_wall",
        cpu(|row| row.tessellate_wall),
    );
    summarize(
        "native_egui_painter_wall_includes_surface_sync",
        cpu(|row| row.painter_wall),
    );
    summarize(
        "native_surface_acquire_wall",
        cpu(|row| row.surface.acquire_wall),
    );
    summarize(
        "native_queue_submit_wall",
        cpu(|row| row.surface.submit_wall),
    );
    summarize(
        "native_surface_present_wall",
        cpu(|row| row.surface.present_wall),
    );
    if let Some((scene, window)) = &report.gpu {
        print_gpu(scene, window, report.period);
    } else {
        println!("s6 native_gpu_timestamps=control_disabled");
    }
    println!("s6 native_completed_frames={}", report.frames.len());
}

fn print_gpu(scene: &[PassTicks], window: &[u64], period: f64) {
    let ms = |ticks: u64| ticks as f64 * period * 1e-6;
    let samples = window.len() / 2;
    let mut viewport_span = Vec::with_capacity(samples);
    let mut surface_pass = Vec::with_capacity(samples);
    let mut measured_sum = Vec::with_capacity(samples);
    let mut through_surface = Vec::with_capacity(samples);
    let mut queue_gap = Vec::with_capacity(samples);
    let mut per_pass = [(); VIEWPORT_PASSES.len()].map(|()| Vec::with_capacity(samples));
    for (index, (passes, surface)) in scene
        .chunks_exact(VIEWPORT_PASSES.len())
        .zip(window.chunks_exact(2))
        .enumerate()
    {
        let start = passes.iter().map(|(_, [start, _])| *start).min().unwrap();
        let end = passes.last().unwrap().1[1];
        let viewport = ms(end - start);
        let composition = ms(surface[1] - surface[0]);
        viewport_span.push(viewport);
        surface_pass.push(composition);
        measured_sum.push(viewport + composition);
        through_surface.push(ms(surface[1] - start));
        queue_gap.push(ms(surface[0] - end));
        for (bucket, (_, [start, end])) in per_pass.iter_mut().zip(passes) {
            bucket.push(ms(end - start));
        }
        println!("s6 native_gpu_frame={index} viewport_pass_ticks={passes:?} surface_pass_ticks={surface:?}");
    }
    for (index, series) in per_pass.into_iter().enumerate() {
        summarize(
            &format!(
                "native_viewport_pass_{index}_{}_gpu",
                VIEWPORT_PASSES[index]
            ),
            series,
        );
    }
    summarize("native_viewport_gpu_span", viewport_span);
    summarize("native_egui_surface_pass_gpu", surface_pass);
    summarize("native_viewport_span_plus_surface_pass_gpu", measured_sum);
    summarize(
        "native_gpu_tick_gap_viewport_end_to_surface_start",
        queue_gap,
    );
    summarize("native_gpu_tick_span_through_surface_pass", through_surface);
}

fn summarize(label: &str, mut ms: Vec<f64>) {
    ms.sort_by(f64::total_cmp);
    let percentile = |p: usize| ms[(ms.len() * p).div_ceil(100) - 1];
    println!(
        "s6 {label} n={} p50_ms={:.6} p95_ms={:.6} p99_ms={:.6}",
        ms.len(),
        percentile(50),
        percentile(95),
        percentile(99)
    );
}

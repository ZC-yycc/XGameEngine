//! 通过真实工作区选取共享提交。没有设备时间戳的上下文不得显示假的 GPU 时间。
use super::{
    gpu::{frames_with_gpu, press},
    text, EditorApp, EditorState, GpuContext,
};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "需 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn profile_device_single_frame_and_unavailable() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let now = Instant::now();
        let gpu = GpuContext::headless_with_timestamps().unwrap();
        eprintln!("{width} device {:?}", gpu.adapter_info());
        let mut frame = frames_with_gpu(width, height, || now, gpu);
        for label in ["Window", "Game", "Window", "Profiler"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], None);
        let p = text(&screen, "Capture GPU");
        frame(&mut app, vec![super::egui::Event::PointerMoved(p)], None);
        frame(&mut app, vec![super::gpu::pointer(p, true)], None);
        // 清掉两相机共用的派生缓存。必须能在这次提交上查到冷加载与首次上传。
        let fresh = app.project_renderer(&app.viewport.as_ref().unwrap().context);
        app.viewport.as_mut().unwrap().renderer = fresh;
        frame(&mut app, vec![super::gpu::pointer(p, false)], None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("gpu")));
        text(&screen, "GPU span");
        text(&screen, "First pixel");
        text(&screen, "Frozen");
        let (id, game, scene) = app.stats.snapshot().unwrap();
        eprintln!("scene={} game={}", scene.is_some(), game.is_some());
        let (passes, span, assets) = app.stats.device_data().unwrap();
        eprintln!("{width} frame={id} span={span:?} passes={passes:?} assets={assets:?}");
        assert!(passes.len() >= 2);
        assert_eq!(passes.iter().map(|p| p.end).max(), Some(span));
        assert!(passes.iter().all(|p| p.end >= p.start));
        assert!(
            assets.read.count > 0
                && assets.read.count == assets.decode.count
                && assets.upload.count > 0
        );
        assert!(!assets.read.model.is_empty());
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("gpu-right")));
        text(&screen, "Source read");
        text(&screen, "Mesh upload");
        if width > 1280 {
            assert!(
                super::visible_text(&screen, "Fox.gltf").is_some()
                    || super::visible_text(&screen, "Box.glb").is_some()
            );
        }
        press(width, &mut frame, &mut app, "Maximize", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("gpu-max")));
        assert_eq!(app.stats.snapshot().unwrap().0, id);
        press(width, &mut frame, &mut app, "Restore", None);
        press(width, &mut frame, &mut app, "Previous", None);
        assert!(app.stats.device_data().is_none());
        press(width, &mut frame, &mut app, "Next", None);
        assert_eq!(app.stats.snapshot().unwrap().0, id);
        if width == 1280 {
            // 外部采集占用时间戳时，新请求要失败，不能读走或关闭原查询。
            app.viewport
                .as_mut()
                .unwrap()
                .context
                .begin_pass_timings(512)
                .unwrap();
            press(width, &mut frame, &mut app, "Capture GPU", None);
            let (failed, _) = frame(&mut app, vec![], Some(&shot("query-busy")));
            text(
                &failed,
                "Timestamp queries unavailable. Check the device or retry.",
            );
            assert!(app.stats.device_data().is_none());
            assert!(!app
                .viewport
                .as_mut()
                .unwrap()
                .context
                .finish_pass_timings()
                .unwrap()
                .is_empty());
        }
        press(width, &mut frame, &mut app, "Record", None);
        press(width, &mut frame, &mut app, "Capture GPU", None);
        let (_, _, assets) = app.stats.device_data().unwrap();
        assert_eq!(assets.read.count, 0);
        assert!(app.stats.snapshot().unwrap().0 > id);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("gpu-warm")));
        // 右侧停靠后，中栏只有 494 点。关闭按钮仍应紧跟在 Tabs 之后。
        if width == 1280 {
            let close = text(&screen, "Tabs") + super::egui::vec2(36., 0.);
            frame(
                &mut app,
                vec![super::egui::Event::PointerMoved(close)],
                None,
            );
            for down in [true, false] {
                frame(&mut app, vec![super::gpu::pointer(close, down)], None);
            }
            frame(&mut app, vec![], None);
            assert!(app.game.image.is_none(), "Tabs 后的关闭按钮脱离标题栏");
        }
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
    let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
    let now = Instant::now();
    let mut frame = frames_with_gpu(1280, 720, || now, GpuContext::headless().unwrap());
    for label in ["Window", "Profiler", "Dock Right", "Capture GPU"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let (screen, _) = frame(&mut app, vec![], Some(&out.join("unavailable.png")));
    text(&screen, "Device timestamps unavailable.");
    assert!(app.stats.device_data().is_none());
    text(&screen, "Pause Capture");
}
#[test]
#[ignore = "需 GPU 和 XGC_SAVE_PROJECT。预热后对照固定机位"]
fn profile_device_fixed_camera_cost() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
    let now = Instant::now();
    let mut frame = frames_with_gpu(
        1280,
        720,
        || now,
        GpuContext::headless_with_timestamps().unwrap(),
    );
    for label in ["Window", "Profiler"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    for _ in 0..12 {
        frame(&mut app, vec![], None);
    }
    let before = app.state.world().state_hash();
    for enabled in [false, true, true, false] {
        let mut times = Vec::new();
        for _ in 0..24 {
            app.stats.profile_next(enabled);
            let start = Instant::now();
            frame(&mut app, vec![], None);
            times.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!(app.stats.device_data().is_some(), enabled);
        }
        times.sort_by(f64::total_cmp);
        eprintln!(
            "gpu={enabled} camera={before:016x} median={:.3} p95={:.3}",
            times[12], times[22]
        );
        assert_eq!(app.state.world().state_hash(), before);
    }
}

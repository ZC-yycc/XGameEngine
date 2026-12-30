//! 显示记录来自独立窗口进程。导入、选帧和失败恢复均不能覆盖现场样本。
use super::{
    egui,
    gpu::{frames_at, pointer, press},
    text, EditorApp, EditorState,
};
use std::{path::PathBuf, time::Instant};
#[test]
#[ignore = "需要设备、只读 XGame 与从 S6 校验导出的 probe.json"]
fn profile_display_compare_with_missing_outputs() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let input = out.join(format!("copy-{width}.json"));
        std::fs::copy(out.join("probe.json"), &input).unwrap();
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        for label in ["Window", "Profiler", "Pause Capture"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let id = app.stats.snapshot().unwrap().0;
        press(width, &mut frame, &mut app, "Display Trace", None);
        press(width, &mut frame, &mut app, "Path to S6 report", None);
        frame(
            &mut app,
            vec![egui::Event::Paste(input.display().to_string())],
            None,
        );
        press(width, &mut frame, &mut app, "Read Report", None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("first-{width}.png"))),
        );
        text(&screen, "Present 1");
        text(&screen, "9 of 60 reported");
        press(width, &mut frame, &mut app, "Next", None);
        let (missing, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("missing-{width}.png"))),
        );
        text(&missing, "Present 2");
        text(&missing, "First pixel not reported");
        press(width, &mut frame, &mut app, "Max Upper Bound", None);
        let (peak, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("peak-{width}.png"))),
        );
        text(&peak, "Present 60");
        text(&peak, "Over two refresh periods");
        text(&peak, "33.440 – 33.453 ms");
        let plot = peak
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.rect.height() == 43. && r.rect.width() > 220. => {
                    Some(r.rect)
                }
                _ => None,
            })
            .unwrap();
        let first = plot.lerp_inside(egui::vec2(0.5 / 60., 0.5));
        let last = plot.lerp_inside(egui::vec2(59.5 / 60., 0.5));
        for events in [
            vec![egui::Event::PointerMoved(last), pointer(last, true)],
            vec![egui::Event::PointerMoved(plot.center())],
            vec![pointer(first, false), egui::Event::PointerMoved(last)],
        ] {
            frame(&mut app, events, None);
        }
        text(&frame(&mut app, vec![], None).0, "Present 1");
        press(width, &mut frame, &mut app, "Max Upper Bound", None);
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("display-right-{width}.png"))),
        );
        press(width, &mut frame, &mut app, "Maximize", None);
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("display-max-{width}.png"))),
        );
        press(width, &mut frame, &mut app, "Restore", None);
        press(width, &mut frame, &mut app, "Close", None);
        for label in ["Window", "Profiler"] {
            press(width, &mut frame, &mut app, label, None);
        }
        std::fs::write(&input, b"{").unwrap();
        press(width, &mut frame, &mut app, "Read Report", None);
        let (failed, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("recovery-{width}.png"))),
        );
        text(&failed, "Showing the previous report.");
        text(&failed, "Present 60");
        std::fs::copy(out.join("probe.json"), &input).unwrap();
        press(width, &mut frame, &mut app, "Read Report", None);
        let (restored, _) = frame(&mut app, vec![], None);
        text(&restored, "Present 1");
        press(width, &mut frame, &mut app, "Back to Frames", None);
        assert_eq!(app.stats.snapshot().unwrap().0, id);
        assert_eq!(app.state.world().world_data(), before);
    }
}

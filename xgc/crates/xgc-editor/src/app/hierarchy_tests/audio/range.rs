//! 按刻度点击和双向拖动，波形上的选段只能影响独立试听。
use super::super::{
    gpu::{frames_at, pointer, press},
    EditorApp,
};
use super::{click, egui, fs, source, text, visible_text, workspace, EditorState, ID, NEW, OLD};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn seconds(out: &egui::FullOutput, label: &str) -> f32 {
    out.shapes
        .iter()
        .find_map(|item| {
            if let egui::Shape::Text(t) = &item.shape {
                if item
                    .clip_rect
                    .contains(t.pos + t.galley.rect.center().to_vec2())
                {
                    return t
                        .galley
                        .text()
                        .strip_prefix(label)?
                        .strip_suffix(" s")?
                        .parse()
                        .ok();
                }
            }
            None
        })
        .unwrap_or_else(|| panic!("缺少时间读数 {label}"))
}

fn quarter(out: &egui::FullOutput, tick: &str) -> egui::Pos2 {
    text(out, tick) - egui::vec2(0., 32.)
}

fn select_half(ui: &mut super::HierarchyUi<'_>) {
    let view = ui.frame(vec![]);
    let a = quarter(&view, "0.250 s");
    let b = quarter(&view, "0.750 s");
    ui.frame(vec![egui::Event::PointerMoved(b), pointer(b, true)]);
    ui.frame(vec![egui::Event::PointerMoved(a)]);
    ui.frame(vec![pointer(a, false), egui::Event::PointerMoved(b)]);
    let out = ui.frame(vec![]);
    assert!((seconds(&out, "Range ") - 0.5).abs() < 0.004);
    assert!((seconds(&out, "Cursor ") - 0.25).abs() < 0.004);
}

#[test]
fn audio_range_changes_only_preview_and_resets_by_candidate() {
    let (tmp, mut ui) = workspace(NEW);
    let before = ui.app.state.world().world_data();
    let file = tmp.0.join(NEW);
    let original = fs::read(&file).unwrap();
    click(&mut ui, "Click.wav");
    text(&ui.frame(vec![]), "Full clip");
    select_half(&mut ui);
    click(&mut ui, "Full clip");
    let out = ui.frame(vec![]);
    text(&out, "Range 1.000 s");
    text(&out, "Cursor 0.000 s");
    let half = quarter(&out, "0.500 s");
    ui.frame(vec![egui::Event::PointerMoved(half)]);
    ui.click(half);
    assert!((seconds(&ui.frame(vec![]), "Cursor ") - 0.5).abs() < 0.004);
    click(&mut ui, OLD);
    text(&ui.frame(vec![]), "Range 1.000 s");
    click(&mut ui, NEW);
    select_half(&mut ui);
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Range 1.000 s");
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(file).unwrap(), original);
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读 XGame"]
fn audio_range_drag_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(ID));
        let before = source(&state).clone();
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "audio.source".into();
        let mut frame = frames_at(w, h, Instant::now);
        let path = |tag: &str| out.join(format!("range-{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Beep.wav", None);
        let view = frame(&mut app, vec![], Some(&path("full"))).0;
        let a = quarter(&view, "0.250 s");
        let b = quarter(&view, "0.750 s");
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(a), pointer(a, true)],
            None,
        );
        frame(&mut app, vec![egui::Event::PointerMoved(b)], None);
        frame(
            &mut app,
            vec![pointer(b, false), egui::Event::PointerMoved(a)],
            None,
        );
        for (tag, next) in [
            ("selected", "Dock Right"),
            ("side", "Maximize"),
            ("max", "Full clip"),
        ] {
            frame(&mut app, vec![], None);
            let screen = frame(&mut app, vec![], Some(&path(tag))).0;
            text(&screen, "Play Original");
            text(&screen, "Preview settings");
            assert!((seconds(&screen, "Range ") - 0.5).abs() < 0.004);
            assert!((seconds(&screen, "Cursor ") - 0.25).abs() < 0.004);
            press(w, &mut frame, &mut app, next, None);
        }
        text(&frame(&mut app, vec![], None).0, "Range 1.000 s");
        press(w, &mut frame, &mut app, "Cancel", None);
        assert_eq!(source(&app.state), &before);
        assert!(!app.state.can_undo() && !app.state.is_dirty() && !app.state.is_playing());
    }
}

#[test]
#[ignore = "需要默认输出设备，只对临时工程的低电平脉冲试听中间的半秒静音"]
fn audio_range_device_consumes_half_second_and_stops_on_hide() {
    let (_tmp, mut ui) = workspace(NEW);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Click.wav");
    select_half(&mut ui);
    click(&mut ui, "Play Original");
    let start = Instant::now();
    let mut inside = false;
    loop {
        let out = ui.frame(vec![]);
        let cursor = seconds(&out, "Cursor ");
        assert!((0.247..=0.753).contains(&cursor));
        inside |= (0.31..0.69).contains(&cursor);
        if visible_text(&out, "Stop Preview").is_none() {
            assert!((cursor - 0.75).abs() < 0.004);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(inside && start.elapsed() >= Duration::from_millis(250));
    click(&mut ui, "Preview settings");
    std::thread::sleep(Duration::from_millis(720));
    let out = ui.frame(vec![]);
    text(&out, "Stop Preview");
    assert!((0.247..=0.753).contains(&seconds(&out, "Cursor ")));
    click(&mut ui, "Hide");
    click(&mut ui, "Window");
    click(&mut ui, "Resource Picker");
    let out = ui.frame(vec![]);
    text(&out, "Play Original");
    assert!(visible_text(&out, "Stop Preview").is_none());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn audio_range_long_clip_numeric_endpoints_never_trim_the_saved_clip() {
    let (tmp, mut ui) = workspace(OLD);
    let original = source(&ui.app.state).clone();
    let file = tmp.0.join(NEW);
    xgc_sim::write_wav_mono(&file, 8000, &vec![0.; 800000]).unwrap();
    let bytes = fs::read(&file).unwrap();
    click(&mut ui, "Beep.wav");
    click(&mut ui, NEW);
    let view = ui.frame(vec![]);
    text(&view, "Range 100.000 s");
    text(&view, "50.000 s");
    let reset = text(&view, "Full clip");
    for (old, value) in [("0.000 s", "25.125"), ("100.000 s", "75.250")] {
        // 刻度也有相同秒数。只点击和复位按钮在同一行的数字，不能从换行标签的原点推算。
        let at = ui
            .frame(vec![])
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::Shape::Text(t) if t.galley.text() == old => {
                    let center = t.pos + t.galley.rect.center().to_vec2();
                    ((center.y - reset.y).abs() < 7. && item.clip_rect.contains(center))
                        .then_some(center)
                }
                _ => None,
            })
            .unwrap();
        ui.frame(vec![egui::Event::PointerMoved(at)]);
        ui.click(at);
        let edit = ui.frame(vec![egui::Event::Text(value.into())]);
        text(&edit, value);
        assert!((text(&edit, "Full clip").x - reset.x).abs() < 1.);
        ui.frame(vec![super::super::key(egui::Key::Enter)]);
        let mut release = super::super::key(egui::Key::Enter);
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        ui.frame(vec![release]);
    }
    let view = ui.frame(vec![]);
    text(&view, "Cursor 25.125 s");
    text(&view, "Range 50.125 s");
    click(&mut ui, "Apply Audio");
    assert_eq!(
        source(&ui.app.state),
        &xgc_world::AudioSource {
            clip: NEW.into(),
            ..original.clone()
        }
    );
    click(&mut ui, "Save");
    assert_eq!(
        source(&EditorState::open(&tmp.0).unwrap()),
        source(&ui.app.state)
    );
    assert_eq!(fs::read(&file).unwrap(), bytes);
    click(&mut ui, "Click.wav");
    text(&ui.frame(vec![]), "Range 100.000 s");
    click(&mut ui, "Cancel");
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state), &original);
}

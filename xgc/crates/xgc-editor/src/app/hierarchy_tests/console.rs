//! 真正的 Lua 故障、修复和滚动列表，确保过滤、定位和复制都指向原始事件。
use super::{egui, play_diagnostics::editor, text, unsaved::click, visible_text, HierarchyUi};
use std::{fs, time::Instant};

fn failed(n: usize) -> (crate::scratch::Scratch, HierarchyUi<'static>) {
    let (tmp, mut ui) = editor("function update(ctx)\n error('test failure')\nend");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    for _ in 0..n {
        assert!(ui.app.state.step().is_err());
    }
    click(&mut ui, "Play Log");
    (tmp, ui)
}

#[test]
fn console_counts_records_before_folding_and_scopes_filters() {
    let (tmp, mut ui) = failed(3);
    fs::write(tmp.0.join("Scripts/计数.lua"), "function update(ctx) end").unwrap();
    let now = Instant::now();
    ui.app.state.play.as_mut().unwrap().next_script_scan = Some(now);
    ui.app.poll_play_scripts(&ui.ctx, now);
    let out = ui.frame(vec![]);
    text(&out, "×3");
    text(&out, "Errors (3)");
    text(&out, "Info (1)");
    click(&mut ui, "Info (1)");
    let out = ui.frame(vec![]);
    text(&out, "Reloaded");
    assert!(visible_text(&out, "Runtime error").is_none());
    click(&mut ui, "All sources");
    click(&mut ui, "Assets");
    text(&ui.frame(vec![]), "No matching events");
    click(&mut ui, "Assets");
    click(&mut ui, "Scripts");
    click(&mut ui, "Errors (3)");
    let out = ui.frame(vec![]);
    text(&out, "Runtime error");
    assert!(visible_text(&out, "Reloaded").is_none());
    click(&mut ui, "Search logs");
    ui.frame(vec![egui::Event::Text("not-found".into())]);
    let out = ui.frame(vec![]);
    text(&out, "Errors (0)");
    text(&out, "Info (0)");
}

#[test]
fn console_details_copy_full_record_and_return_to_filter() {
    let (_tmp, mut ui) = failed(1);
    click(&mut ui, "Search logs");
    ui.frame(vec![egui::Event::Text("test failure".into())]);
    let out = click(&mut ui, "Runtime error");
    assert!(out.platform_output.copied_text.is_empty());
    let out = ui.frame(vec![]);
    text(&out, "Event details");
    let clipboard = click(&mut ui, "Copy Record").platform_output.copied_text;
    for value in [
        "test failure",
        "Step 1",
        "Scripts/计数.lua",
        "Line 2",
        "paths[0]",
        "Recorded line",
        "stack traceback",
    ] {
        assert!(clipboard.contains(value), "{value} 不在 {clipboard}");
    }
    click(&mut ui, "Back to Log");
    text(&ui.frame(vec![]), "test failure");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn console_double_click_returns_to_scrolled_match() {
    let (_tmp, mut ui) = failed(20);
    click(&mut ui, "Collapse");
    click(&mut ui, "Search logs");
    ui.frame(vec![egui::Event::Text("test failure".into())]);
    let top = text(&ui.frame(vec![]), "showcase.json   Step 20   #1");
    ui.frame(vec![egui::Event::PointerMoved(top)]);
    ui.frame(vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0., -320.),
        modifiers: egui::Modifiers::NONE,
    }]);
    for _ in 0..48 {
        ui.frame(vec![]);
    }
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "showcase.json   Step 20   #1").is_none());
    let (label, pos) = (1..20)
        .find_map(|step| {
            let label = format!("showcase.json   Step {step}   #1");
            let pos = visible_text(&out, &label)?;
            ((top.y..top.y + 88.).contains(&pos.y)).then_some((label, pos))
        })
        .unwrap();
    let path = text(&out, "Scripts/计数.lua   Line 2");
    let point = egui::pos2(path.x, pos.y);
    for _ in 0..2 {
        ui.button(point, true);
        ui.button(point, false);
    }
    text(&ui.frame(vec![]), " error('test failure')");
    click(&mut ui, "Close Source");
    let back = ui.frame(vec![]);
    text(&back, "test failure");
    assert!((text(&back, &label).y - pos.y).abs() < 2.);
}

#[test]
fn console_narrow_log_returns_from_details_and_double_click_finds_the_entity() {
    let (_tmp, mut ui) = failed(1);
    super::projects::panels::arrange(&mut ui, "Play Log", "Right");
    ui.app.state.select(None);
    click(&mut ui, "Errors (1)");
    click(&mut ui, "Runtime error");
    let detail = ui.frame(vec![]);
    text(&detail, "Event details");
    assert!(visible_text(&detail, "Search logs").is_none());
    click(&mut ui, "Back to Log");
    let out = ui.frame(vec![]);
    text(&out, "Errors (1)");
    let point = text(&out, "showcase.json   Step 1   #1");
    for _ in 0..2 {
        ui.button(point, true);
        ui.button(point, false);
    }
    assert_eq!(ui.app.state.selected(), Some(super::EntityId::from_raw(1)));
    assert!(ui.app.state.is_paused());
}

#[test]
fn console_quick_clicks_on_different_targets_do_not_jump() {
    let (_tmp, mut ui) = failed(2);
    ui.app.state.select(None);
    click(&mut ui, "Collapse");
    for _ in 0..48 {
        ui.frame(vec![]);
    }
    let out = ui.frame(vec![]);
    let first = text(&out, "showcase.json   Step 2   #1");
    let second = text(&out, "showcase.json   Step 1   #1");
    for point in [first, second] {
        ui.button(point, true);
        ui.button(point, false);
    }
    assert!(
        ui.app.state.selected().is_none(),
        "两条不同记录被当成同一次双击"
    );
    ui.button(second, true);
    ui.button(second, false);
    assert_eq!(ui.app.state.selected(), Some(super::EntityId::from_raw(1)));
}

#[test]
#[ignore = "需要 GPU 和 XGC_PLAY_OUTPUT"]
fn console_at_three_widths() {
    use super::gpu::{frames_at, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_PLAY_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let (tmp, mut ui) = failed(3);
        fs::write(tmp.0.join("Scripts/计数.lua"), "function update(ctx) end").unwrap();
        let now = Instant::now();
        let app = &mut ui.app;
        app.state.play.as_mut().unwrap().next_script_scan = Some(now);
        app.poll_play_scripts(&ui.ctx, now);
        let mut frame = frames_at(width, height, || now);
        for _ in 0..3 {
            frame(app, vec![], None);
        }
        let (view, _) = frame(app, vec![], Some(&shot("both")));
        text(&view, "Info (1)");
        text(&view, "Errors (3)");
        text(&view, "×3");
        press(width, &mut frame, app, "Errors (3)", None);
        press(
            width,
            &mut frame,
            app,
            "Runtime error",
            Some(&shot("filtered")),
        );
        frame(app, vec![], None);
        let (detail, _) = frame(app, vec![], Some(&shot("record")));
        text(&detail, "Copy Record");
        press(width, &mut frame, app, "Back to Log", None);
        let (back, _) = frame(app, vec![], Some(&shot("returned")));
        text(&back, "Runtime error");
        assert!(visible_text(&back, "Reloaded").is_none());
        assert!(app.state.is_paused());
    }
}

//! 展开只读脚本，在长行尾搜索、定位、重新编译，再返回同一个选择槽。
use super::super::{
    gpu::{frames_at, press},
    EditorApp,
};
use super::{
    click, egui, fs, mounts, script_project, text, visible_text, workspace, EditorState, ID, START,
};
use std::{path::PathBuf, time::Instant};

fn contains(output: &egui::FullOutput, part: &str) -> bool {
    output.shapes.iter().any(|item| match &item.shape {
        egui::Shape::Text(t) if t.galley.text().contains(part) => {
            let bounds = t.galley.rect.translate(t.pos.to_vec2());
            item.clip_rect.expand(1.).contains_rect(bounds)
        }
        _ => false,
    })
}

#[test]
fn script_reader_long_line_and_recheck_stay_read_only() {
    let tmp = script_project(&[START]);
    let source = format!(
        "error('do not run')\r\n{}-- {}SAPPHIRE\r\n-- between\r\n-- sapphire tail",
        "-- line\r\n".repeat(1100),
        "相机・Fox 탑 ".repeat(75)
    );
    let file = tmp.0.join(START);
    fs::write(&file, &source).unwrap();
    let mut ui = workspace(&tmp);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "start.lua");
    text(&ui.frame(vec![]), "Syntax OK   Not executed");
    click(&mut ui, "Expand source");
    let out = ui.frame(vec![]);
    text(&out, "Read only");
    text(&out, START);
    assert_eq!(
        click(&mut ui, "Copy source").platform_output.copied_text,
        source
    );
    assert!(
        visible_text(&out, "Apply Script").is_none()
            && visible_text(&out, "Remove Script").is_none()
    );
    click(&mut ui, "Find in source");
    ui.frame(vec![egui::Event::Text("sapphire".into())]);
    for _ in 0..3 {
        ui.frame(vec![]);
    }
    let out = ui.frame(vec![]);
    text(&out, "1 / 2");
    text(&out, "Line 1102");
    assert!(contains(&out, "SAPPHIRE"), "长行尾应在可见范围");
    click(&mut ui, "Next");
    let out = ui.frame(vec![]);
    text(&out, "2 / 2");
    text(&out, "Line 1104");
    text(&out, "-- sapphire tail");
    click(&mut ui, "Previous");
    text(&ui.frame(vec![]), "Line 1102");
    click(&mut ui, "Next");
    click(&mut ui, "Next");
    text(&ui.frame(vec![]), "Line 1102");
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    fs::write(&file, format!("{}local =", "-- comment\r\n".repeat(240))).unwrap();
    click(&mut ui, "Refresh");
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    let out = ui.frame(vec![]);
    text(&out, "Syntax error at line 241");
    text(&out, "local =");
    click(&mut ui, "Back to preview");
    click(&mut ui, "Apply Script");
    assert!(ui.app.windows.picker.is_some());
    fs::write(&file, &source).unwrap();
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Syntax OK   Not executed");
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读 XGame"]
fn script_reader_camera_follow_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        let id = super::EntityId::from_raw(35);
        state.select(Some(id));
        let before = mounts(&state, id).to_vec();
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "script.lua".into();
        let mut frame = frames_at(w, h, Instant::now);
        let path = |tag: &str| out.join(format!("source-{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "CameraFollow.lua", None);
        let preview = frame(&mut app, vec![], Some(&path("preview"))).0;
        text(&preview, "Syntax OK   Not executed");
        assert!(contains(&preview, "#35 Main Camera"));
        press(w, &mut frame, &mut app, "Expand source", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Find in source",
            Some(&path("reader")),
        );
        frame(
            &mut app,
            vec![egui::Event::Text("TARGET_NAME".into())],
            None,
        );
        for _ in 0..3 {
            frame(&mut app, vec![], None);
        }
        let view = frame(&mut app, vec![], Some(&path("find"))).0;
        text(&view, "Line 15");
        text(&view, "local TARGET_NAME = \"Fox\"");
        press(w, &mut frame, &mut app, "Next", None);
        press(w, &mut frame, &mut app, "Dock Right", None);
        let view = frame(&mut app, vec![], Some(&path("side"))).0;
        text(&view, "Line 20");
        text(&view, "    local target = entity_id(ctx, TARGET_NAME)");
        press(w, &mut frame, &mut app, "Maximize", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Back to preview",
            Some(&path("max")),
        );
        press(w, &mut frame, &mut app, "Cancel", None);
        assert_eq!(mounts(&app.state, id), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo() && !app.state.is_playing());
    }
}
#[test]
fn script_reader_disk_change_blocks_replacement_until_explicit_refresh() {
    let tmp = script_project(&[super::SPIN, START, super::END]);
    let mut ui = workspace(&tmp);
    let before = mounts(&ui.app.state, ID).to_vec();
    click(&mut ui, "start.lua");
    click(&mut ui, "Search Script paths");
    ui.frame(vec![egui::Event::Text("Jumper".into())]);
    click(&mut ui, "Scripts/Jumper.lua");
    click(&mut ui, "Expand source");
    click(&mut ui, "Find in source");
    ui.frame(vec![egui::Event::Text("missing-string".into())]);
    text(&ui.frame(vec![]), "No matches");
    let file = tmp.0.join("Scripts/Jumper.lua");
    fs::write(&file, "error('not during preview')").unwrap();
    click(&mut ui, "Back to preview");
    let out = ui.frame(vec![]);
    text(&out, "#16 Spinner    script.lua.paths[1]");
    assert!(visible_text(&out, "Scripts/bad.lua").is_none());
    click(&mut ui, "Apply Script");
    assert!(ui.app.windows.picker.is_some());
    assert_eq!(mounts(&ui.app.state, ID), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    click(&mut ui, "Refresh");
    click(&mut ui, "Expand source");
    text(&ui.frame(vec![]), "error('not during preview')");
    click(&mut ui, "Back to preview");
    click(&mut ui, "Apply Script");
    assert_eq!(
        mounts(&ui.app.state, ID),
        [super::SPIN, super::JUMP, super::END]
    );
    ui.app.state.undo().unwrap();
    assert_eq!(mounts(&ui.app.state, ID), before);
}

#[test]
fn script_reader_keyboard_cycles_matching_lines_with_focus() {
    let tmp = script_project(&[START]);
    fs::write(tmp.0.join(START), "-- π\n-- π\n-- π").unwrap();
    let mut ui = workspace(&tmp);
    click(&mut ui, "start.lua");
    click(&mut ui, "Expand source");
    click(&mut ui, "Find in source");
    ui.frame(vec![egui::Event::Text("Π".into())]);
    text(&ui.frame(vec![]), "Line 1");
    for (shift, line) in [(false, 2), (true, 1), (true, 3), (false, 1)] {
        let modifiers = egui::Modifiers {
            shift,
            ..Default::default()
        };
        for pressed in [true, false] {
            ui.input(egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            });
        }
        text(&ui.frame(vec![]), &format!("Line {line}"));
    }
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

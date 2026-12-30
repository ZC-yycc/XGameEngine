//! 点击真实窗口查看构建结果。默认测试只使用临时工程。
use super::{click, text, visible_text, EditorState, HierarchyUi};
use crate::app::{
    hierarchy_tests::gpu::{frames_at, press},
    EditorApp,
};
use std::{path::PathBuf, time::Instant};

#[test]
fn asset_import_window_can_be_closed_and_found_without_writing() {
    let temp = super::static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&temp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Window");
    click(&mut ui, "Asset Import");
    text(&ui.frame(vec![]), "No models or materials found.");
    click(&mut ui, "Dock Right");
    click(&mut ui, "Maximize");
    click(&mut ui, "Restore");
    click(&mut ui, "Close");
    click(&mut ui, "Window");
    click(&mut ui, "Asset Import");
    text(&ui.frame(vec![]), "No models or materials found.");
    assert_eq!(before, ui.app.state.world().world_data());
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读 XGame"]
fn asset_import_three_sizes() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let mut frame = frames_at(width, height, Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        app.content_open = Some(false);
        for label in ["Window", "Asset Import", "Resources/Fox.gltf", "Import All"] {
            press(width, &mut frame, &mut app, label, None);
        }
        for (label, tag) in [
            ("Built 7", "all"),
            ("Reused 7", "reuse"),
            ("Built 1", "changed"),
        ] {
            if tag == "reuse" {
                press(width, &mut frame, &mut app, "Import All", None);
            } else if tag == "changed" {
                press(width, &mut frame, &mut app, "Include animations", None);
                press(width, &mut frame, &mut app, "Import Selected", None);
            }
            let start = Instant::now();
            loop {
                let (screen, _) = frame(&mut app, vec![], None);
                if visible_text(&screen, label).is_some() {
                    break;
                }
                assert!(start.elapsed().as_secs() < 15, "未显示 {label}");
            }
            let (screen, _) = frame(&mut app, vec![], Some(&shot(tag)));
            let first = text(&screen, "Resources/Box.glb");
            let fox = text(&screen, "Resources/Fox.gltf");
            let last = text(&screen, "Resources/Materials/Wood.mat");
            assert!(
                fox.y > first.y + 18. && last.y > fox.y + 100.,
                "资源列表挤到同一行 {first:?} {fox:?} {last:?}"
            );
            text(
                &screen,
                if tag == "changed" {
                    "Clips 0"
                } else {
                    "Clips 3"
                },
            );
        }
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("narrow")));
        text(&screen, "Clips 0");
        press(width, &mut frame, &mut app, "Clear Cache", None);
        text(&frame(&mut app, vec![], None).0, "Not imported");
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.is_dirty());
    }
}
#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT，只改临时工程"]
fn asset_import_error_and_retry_at_three_widths() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources");
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let temp = super::static_project();
        let res = temp.0.join("Resources");
        std::fs::create_dir(&res).unwrap();
        for file in ["Fox.bin", "Texture.png", "Fox.gltf"] {
            std::fs::copy(sample.join(file), res.join(file)).unwrap();
        }
        let mut app = EditorApp::new(EditorState::open(&temp.0).unwrap(), Default::default());
        app.content_open = Some(false);
        let mut frame = frames_at(width, height, Instant::now);
        for label in ["Window", "Asset Import"] {
            press(width, &mut frame, &mut app, label, None);
        }
        for (goal, tag) in [
            ("Built 1", "first"),
            ("Failed 1", "failed"),
            ("Reused 1", "recovered"),
        ] {
            if tag == "failed" {
                std::fs::remove_file(res.join("Fox.bin")).unwrap();
            }
            if tag == "recovered" {
                std::fs::copy(sample.join("Fox.bin"), res.join("Fox.bin")).unwrap();
            }
            press(width, &mut frame, &mut app, "Import Selected", None);
            let start = Instant::now();
            loop {
                let (screen, _) = frame(&mut app, vec![], None);
                if visible_text(&screen, goal).is_some() {
                    break;
                }
                assert!(start.elapsed().as_secs() < 15, "未显示 {goal}");
            }
            let (screen, _) = frame(
                &mut app,
                vec![],
                Some(&out.join(format!("{tag}-{width}.png"))),
            );
            text(&screen, "Clips 3");
            assert_eq!(
                visible_text(&screen, "Last good preview").is_some(),
                tag == "failed"
            );
            if tag == "failed" {
                text(&screen, "Missing or inaccessible file   Resources/Fox.bin");
            }
        }
        assert!(!app.state.is_dirty());
    }
}

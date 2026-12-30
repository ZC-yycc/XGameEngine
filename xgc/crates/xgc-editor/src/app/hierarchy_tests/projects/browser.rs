//! 三档真实内容浏览，保留场景、选择及文件。
use super::{egui, text, EditorState};
use crate::app::{
    hierarchy_tests::gpu::{frames_at, press},
    EditorApp,
};
use std::path::PathBuf;

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读 XGame"]
fn asset_browser_project_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        frame(&mut app, vec![], None);
        if !app.content_open.unwrap_or(height >= 800) {
            press(width, &mut frame, &mut app, "Content Browser", None);
        }
        for _ in 0..15 {
            frame(&mut app, vec![], None);
        }
        press(width, &mut frame, &mut app, "List", Some(&shot("cards")));
        press(
            width,
            &mut frame,
            &mut app,
            "Search assets",
            Some(&shot("list")),
        );
        frame(
            &mut app,
            vec![egui::Event::Text("spinner.lua".into())],
            None,
        );
        press(width, &mut frame, &mut app, "Grid", Some(&shot("paths")));
        press(
            width,
            &mut frame,
            &mut app,
            "Components",
            Some(&shot("same")),
        );
        assert_eq!(
            app.selected_asset.as_deref(),
            Some("Scripts/Components/Spinner.lua")
        );
        let (screen, _) = frame(&mut app, vec![], None);
        let second = screen
            .shapes
            .iter()
            .rev()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Scripts" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap();
        frame(&mut app, vec![egui::Event::PointerMoved(second)], None);
        for down in [true, false] {
            frame(
                &mut app,
                vec![super::super::gpu::pointer(second, down)],
                None,
            );
        }
        assert_eq!(app.selected_asset.as_deref(), Some("Scripts/Spinner.lua"));
        press(width, &mut frame, &mut app, "Reset", None);
        press(width, &mut frame, &mut app, "Folders", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], None);
        let pos = text(&screen, "Search assets");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        let mut key = super::super::key(egui::Key::Space);
        if let egui::Event::Key { modifiers, .. } = &mut key {
            *modifiers = egui::Modifiers::SHIFT;
        }
        frame(&mut app, vec![key], None);
        frame(&mut app, vec![], None);
        press(
            width,
            &mut frame,
            &mut app,
            "Resources",
            Some(&shot("tree")),
        );
        press(width, &mut frame, &mut app, "Pin", None);
        for _ in 0..12 {
            frame(&mut app, vec![], None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Back",
            Some(&shot("resources")),
        );
        press(width, &mut frame, &mut app, "Forward", None);
        press(width, &mut frame, &mut app, "Unpin", None);
        press(width, &mut frame, &mut app, "Restore", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("bottom")));
        let label = text(&screen, "Box.glb");
        assert!(
            label.y < height as f32 - 63.,
            "目录打开时缩略图高度不足 {label:?}"
        );
        assert!(
            label.y + 24. < height as f32 - 29.,
            "文件名和辅助行应完整显示 {label:?}"
        );
        press(width, &mut frame, &mut app, "Window", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], None);
        let p = super::panels::panel_button(&screen, "Content Browser", "Right");
        frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
        for down in [true, false] {
            frame(&mut app, vec![super::super::gpu::pointer(p, down)], None);
        }
        press(width, &mut frame, &mut app, "Search assets", None);
        frame(&mut app, vec![egui::Event::Text(".mat".into())], None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("side")));
        for name in [
            "Folders",
            "List",
            "Reset",
            "Refresh",
            "Audio",
            "5 / 19",
            "Concrete.mat",
        ] {
            let shape = screen
                .shapes
                .iter()
                .find(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==name))
                .unwrap_or_else(|| panic!("缺少 {name}"));
            assert!(
                shape
                    .clip_rect
                    .expand(1.)
                    .contains_rect(shape.shape.visual_bounding_rect()),
                "{name} 超出右栏"
            );
        }
        assert!(
            before == app.state.world().world_data()
                && !app.state.is_dirty()
                && !app.state.can_undo()
        );
    }
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读 XGame"]
fn links_fox_external_files_and_scene_users_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let before = app.state.world().world_data();
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        app.content_open = Some(true);
        press(width, &mut frame, &mut app, "Search assets", None);
        frame(&mut app, vec![egui::Event::Text("fox.gl".into())], None);
        let view = frame(&mut app, vec![], None).0;
        let pos = text(&view, "Fox.gltf");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: Default::default(),
                }],
                None,
            );
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Dependencies",
            Some(&shot("context")),
        );
        let (screen, _) = frame(&mut app, vec![], Some(&shot("fox")));
        text(&screen, "Uses 2");
        text(&screen, "Resources/Texture.png");
        press(width, &mut frame, &mut app, "Resources/Fox.bin", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("buffer")));
        text(&screen, "Resources/Fox.gltf");
        press(width, &mut frame, &mut app, "Back", None);
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("narrow")));
        text(&screen, "Resources/Fox.bin");
        press(width, &mut frame, &mut app, "References", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("owners")));
        text(&screen, "Fox.gltf");
        assert_eq!(app.asset_query, "fox.gl");
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty());
    }
}

#[test]
#[ignore = "需要 GPU、已准备的 XGame 与 XGC_WINDOWS_OUTPUT。在工程副本增加 2100 项"]
fn asset_browser_large_index_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let scratch = super::Scratch::new();
    let copy = scratch.0.join("Level");
    EditorState::load(&root, false)
        .unwrap()
        .save_project_as(&copy)
        .unwrap();
    let folder = copy.join("Resources/Library");
    std::fs::create_dir_all(&folder).unwrap();
    for i in 0..2100 {
        std::fs::write(folder.join(format!("sample-{i:04}.txt")), b"sample").unwrap();
    }
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&copy, false).unwrap(), Default::default());
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        let before = app.state.world().world_data();
        app.content_open = Some(true);
        for label in ["List", "Search assets"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(
            &mut app,
            vec![egui::Event::Text("concrete.mat".into())],
            None,
        );
        press(width, &mut frame, &mut app, "Concrete.mat", None);
        let path = "Resources/Materials/Concrete.mat";
        assert!(
            app.assets
                .as_ref()
                .unwrap()
                .iter()
                .position(|a| a.path == path)
                .unwrap()
                > 2000
        );
        assert_eq!(app.visible_asset(), Some(path));
        press(
            width,
            &mut frame,
            &mut app,
            "Reset",
            Some(&shot("filtered")),
        );
        let (view, _) = frame(&mut app, vec![], Some(&shot("revealed")));
        text(&view, "Concrete.mat");
        press(width, &mut frame, &mut app, "Grid", None);
        for _ in 0..9 {
            frame(&mut app, vec![], None);
        }
        let (view, _) = frame(&mut app, vec![], Some(&shot("tiles")));
        text(&view, "Concrete.mat");
        press(width, &mut frame, &mut app, "Materials", None);
        let (view, _) = frame(&mut app, vec![], Some(&shot("reference")));
        text(&view, "Concrete.mat");
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

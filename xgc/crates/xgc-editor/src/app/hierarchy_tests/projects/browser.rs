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

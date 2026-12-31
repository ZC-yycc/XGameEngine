//! 通过实际菜单切换辅助线。跨停靠区域、关闭和重新打开都不能改写工程。
use super::{click, egui, static_project, text, visible_text, EditorState, HierarchyUi};
use crate::app::{
    hierarchy_tests::{
        game::pixels,
        gpu::{frames_at, pointer, press},
    },
    EditorApp, EntityId,
};
use std::path::PathBuf;

#[test]
fn gizmos_window_lists_real_types_and_preserves_selection_through_docking() {
    let project = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    for label in [
        "#13",
        "Window",
        "Gizmos",
        "Handles",
        "Selection Outline",
        "Dock Right",
    ] {
        click(&mut ui, label);
    }
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    text(&screen, "Dock Bottom");
    assert!(!ui.app.gizmos.handles);
    assert!(ui.app.prompt.is_none());
    click(&mut ui, "Search components");
    super::enter(&mut ui, "core.name");
    let screen = ui.frame(vec![]);
    text(&screen, "core.name");
    text(&screen, "No drawing");
    assert!(visible_text(&screen, "Guide").is_none());
    click(&mut ui, "Clear");
    click(&mut ui, "Search components");
    super::enter(&mut ui, "physics.body");
    let screen = ui.frame(vec![]);
    text(&screen, "physics.body");
    text(&screen, "Guide");
    click(&mut ui, "Guide");
    click(&mut ui, "Maximize");
    ui.frame(vec![]);
    click(&mut ui, "Restore");
    ui.frame(vec![]);
    click(&mut ui, "Close");
    assert!(visible_text(&ui.frame(vec![]), "Handles").is_none());
    for label in ["Window", "Gizmos"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "physics.body");
    assert!(!ui.app.gizmos.handles);
    click(&mut ui, "Reset Gizmos");
    assert!(ui.app.gizmos.handles);
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(13)));
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

fn segments(out: &egui::FullOutput, width: f32) -> usize {
    out.shapes
        .iter()
        .filter(|s| matches!(&s.shape,egui::Shape::LineSegment{stroke,..} if stroke.width==width))
        .count()
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn gizmos_scene_only_overlays_and_selection_mesh_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let selected = EntityId::from_raw(16);
        app.state.select(Some(selected));
        for label in ["Window", "Game", "Window", "Gizmos"] {
            let snap = (label == "Gizmos").then(|| shot("gizmo-menu"));
            press(width, &mut frame, &mut app, label, snap.as_deref());
        }
        let (plain, _) = frame(&mut app, vec![], Some(&shot("gizmo-panel")));
        let baseline = pixels(&app);
        for label in [
            "Handles",
            "Scene Icons",
            "Selection Outline",
            "Selection Wire",
        ] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (outlined, _) = frame(&mut app, vec![], Some(&shot("gizmo-lines")));
        assert!(segments(&outlined, 1.75) > segments(&plain, 1.75));
        assert!(segments(&outlined, 1.) > segments(&plain, 1.));
        assert!(pixels(&app) == baseline);
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (side, _) = frame(&mut app, vec![], Some(&shot("gizmo-side")));
        text(&side, "Scene Lights");
        text(&side, "Dock Bottom");
        press(width, &mut frame, &mut app, "Guide", None);
        let (lights, _) = frame(&mut app, vec![], Some(&shot("gizmo-lights")));
        assert!(segments(&lights, 1.1) > segments(&side, 1.1));
        assert!(pixels(&app) == baseline);
        press(width, &mut frame, &mut app, "Search components", None);
        let (types, _) = frame(
            &mut app,
            vec![egui::Event::Text("render.mesh".into())],
            None,
        );
        text(&types, "render.mesh");
        press(
            width,
            &mut frame,
            &mut app,
            "Icon",
            Some(&shot("gizmo-mesh")),
        );
        press(width, &mut frame, &mut app, "Close", None);
        frame(&mut app, vec![], None);
        let (retained, rect) = frame(&mut app, vec![], Some(&shot("gizmo-kept")));
        assert!(segments(&retained, 1.75) > 0);
        let id = EntityId::from_raw(25);
        let point = app.state.entity_position(id).unwrap();
        let view = app.orbit.view(app.viewport.as_ref().unwrap().size);
        let pos = rect.min
            + egui::Vec2::from(
                crate::gizmo::project(view.0, point, [rect.width(), rect.height()]).unwrap(),
            );
        let lock = egui::pos2(rect.min.x - 29., text(&retained, "#25").y);
        // 图标位于三角形拾取层上方。锁定后点击仍然由图标消耗，不能穿透到地面。
        for (at, locked) in [(lock, true), (pos, true), (lock, false), (pos, false)] {
            frame(&mut app, vec![egui::Event::PointerMoved(at)], None);
            for down in [true, false] {
                frame(&mut app, vec![pointer(at, down)], None);
            }
            frame(&mut app, vec![], None);
            assert_eq!(app.tree.flags.pickable(id), !locked);
            if at != pos || locked {
                assert_eq!(app.state.selected(), Some(selected));
            }
        }
        assert_eq!(app.state.selected(), Some(id));
        let (fox, _) = frame(&mut app, vec![], Some(&shot("gizmo-fox")));
        assert!(segments(&fox, 1.75) > 10);
        assert!(pixels(&app) == baseline);
        println!(
            "{width} outline {} wire {} Fox {} Game 0",
            segments(&outlined, 1.75),
            segments(&outlined, 1.),
            segments(&fox, 1.75)
        );
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

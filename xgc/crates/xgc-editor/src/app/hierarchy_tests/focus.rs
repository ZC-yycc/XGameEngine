//! 用实际工作区和 GPU 验证三种聚焦入口，截图和命令行使用同一输出路径。
use super::{egui, key, text, EditorApp, EditorState, EntityId};
use crate::gizmo::project;
use std::path::PathBuf;

pub(super) fn tap(key_code: egui::Key) -> Vec<egui::Event> {
    let mut release = key(key_code);
    if let egui::Event::Key { pressed, .. } = &mut release {
        *pressed = false;
    }
    vec![key(key_code), release]
}

fn double_click(pos: egui::Pos2) -> impl Iterator<Item = Vec<egui::Event>> {
    // 先移到目标再按下，避免同帧跨面板的位移被滚动区当成拖拽。
    std::iter::once(vec![egui::Event::PointerMoved(pos)]).chain([true, false, true, false].map(
        |pressed| {
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]
        },
    ))
}

#[test]
#[ignore = "只读打开 XGC_FOCUS_PROJECT 指定的 XGame 项目，需要 wgpu，串行执行"]
fn focus_shortcut_and_double_clicks_match_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_FOCUS_PROJECT").unwrap());
    let out = std::env::temp_dir().join("xgc-focus");
    for width in [1280, 1440, 1920] {
        let state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = super::gpu::frames(width);
        frame(&mut app, vec![], None);
        for (raw, name, point) in [
            (25, "Fox", [0., 0.53, 1.8]),
            (22, "Pillar", [-9., 0.5, 0.]),
            (24, "Top", [-9., 2.9, 0.]),
        ] {
            let id = EntityId::from_raw(raw);
            app.state.select(Some(id));
            frame(&mut app, tap(egui::Key::Home), None);
            let size = app.viewport.as_ref().unwrap().size;
            let home = app.orbit.view(size);
            let path = out.join(format!("focus-{width}-{raw}.png"));
            let (output, rect) = frame(&mut app, tap(egui::Key::F), Some(&path));
            let focused = app.orbit.view(size);
            assert_ne!(home, focused);
            // 近看小模型时，手柄的箭头也要在视口内，保留拖拽入口。
            let pivot = rect.min
                + egui::Vec2::from(
                    project(
                        focused.0,
                        app.state.entity_position(id).unwrap(),
                        [rect.width(), rect.height()],
                    )
                    .unwrap(),
                );
            let mut handles = 0;
            for shape in &output.shapes {
                if let egui::Shape::LineSegment { points, stroke } = &shape.shape {
                    if points[0].distance(pivot) < 1. && stroke.width == 2.5 {
                        assert!(
                            rect.shrink(6.).contains(points[1]),
                            "{width} {name} 手柄越界 {points:?}"
                        );
                        handles += 1;
                    }
                }
            }
            assert_eq!(handles, 3);
            let ids = app.tree.branch(&app.state, id);
            let bounds = app
                .viewport
                .as_mut()
                .unwrap()
                .renderer
                .selection_bounds(app.state.world(), &ids)
                .unwrap()
                .unwrap();
            for corner in bounds.corners() {
                let p = project(focused.0, corner, [1., 1.]).unwrap();
                assert!(
                    p.iter().all(|v| (0.02..0.98).contains(v)),
                    "{width} {name} 角点越界 {p:?}"
                );
            }
            app.state.select(None);
            let (output, _) = frame(&mut app, tap(egui::Key::Home), None);
            assert_eq!(app.orbit.view(size), home);
            let row = text(&output, &format!("#{raw}"));
            for input in double_click(row) {
                frame(&mut app, input, None);
            }
            assert_eq!(app.state.selected(), Some(id), "{width} {name} 层级选择");
            assert_eq!(app.orbit.view(size), focused, "{width} {name} 层级双击");
            app.state.select(None);
            let (_, rect) = frame(&mut app, tap(egui::Key::Home), None);
            assert_eq!(app.orbit.view(size), home);
            let pos = rect.min
                + egui::Vec2::from(project(home.0, point, [rect.width(), rect.height()]).unwrap());
            for input in double_click(pos) {
                frame(&mut app, input, None);
            }
            assert_eq!(app.state.selected(), Some(id), "{width} {name} 拾取");
            assert_eq!(app.orbit.view(size), focused, "{width} {name} 视口双击");
            assert_eq!(app.state.world().world_data(), before);
            assert!(!app.state.is_dirty() && !app.state.can_undo() && !app.state.can_redo());
        }
    }
}

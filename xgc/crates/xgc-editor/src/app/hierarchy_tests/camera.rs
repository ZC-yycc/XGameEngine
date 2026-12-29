//! 相机属性和游戏机位的区别必须在多台相机、切换选择与未启用时都看得见。
use super::{egui, name, text, visible_text, EditorState, EntityId, HierarchyUi, World};
use xgc_world::{Camera, GlobalTransform, Transform};

#[test]
fn selected_camera_exposes_framing_without_moving_the_editor_or_game() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let camera = ui.app.state.world().active_camera().unwrap().0;
    ui.app.state.select(Some(camera));
    ui.app.field_query = "render.camera".into();
    let world = ui.app.state.world().world_data();
    let home = ui.app.orbit.view([800, 450]);
    let screen = ui.frame(vec![]);
    let preview = text(&screen, "Camera Preview");
    text(&screen, "Game camera");
    text(&screen, "Vertical FOV (°)");
    ui.click(preview);
    ui.click(preview);
    assert_eq!(ui.app.orbit.view([800, 450]), home);
    ui.click(text(&screen, "Show Frustum"));
    assert_ne!(ui.app.orbit.view([800, 450]), home);
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

fn cameras() -> (HierarchyUi<'static>, EntityId, EntityId) {
    let mut world = World::new();
    for (label, active) in [("主镜头", true), ("备用镜头", true), ("停用镜头", false)] {
        world.spawn((
            name(label),
            Camera {
                active,
                ..Camera::default()
            },
            Transform::default(),
            GlobalTransform::default(),
        ));
    }
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.field_query = "render.camera".into();
    let ids = ui.app.state.entities();
    (ui, ids[1].id, ids[2].id)
}

#[test]
fn camera_inspector_identifies_the_effective_game_camera() {
    let (mut ui, second, disabled) = cameras();
    let primary = ui.app.state.world().active_camera().unwrap().0;
    ui.app.state.select(Some(second));
    text(&ui.frame(vec![]), &format!("Game uses #{primary}"));
    ui.app.state.select(Some(disabled));
    let screen = ui.frame(vec![]);
    text(&screen, "Inactive");
    text(&screen, "Camera Preview");
    assert_eq!(ui.app.state.world().active_camera().unwrap().0, primary);
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn invalid_camera_never_claims_to_show_another_view() {
    for (pose, message) in [
        (false, "Missing world transform"),
        (true, "Far plane must be beyond the near plane"),
    ] {
        let mut world = World::new();
        let bad = Camera {
            far: 0.01,
            ..Camera::default()
        };
        let key = if pose {
            world.spawn((bad, GlobalTransform::default()))
        } else {
            world.spawn((bad,))
        };
        let id = world.entity(key).unwrap();
        let mut ui = HierarchyUi::new(world, 1280);
        ui.app.state.select(Some(id));
        let screen = ui.frame(vec![]);
        text(&screen, message);
        assert!(visible_text(&screen, "Camera Preview").is_none());
        assert!(!ui.app.state.is_dirty());
    }
}

fn tap(
    frame: &mut impl FnMut(
        &mut super::EditorApp<'_>,
        Vec<egui::Event>,
        Option<&std::path::Path>,
    ) -> (egui::FullOutput, egui::Rect),
    app: &mut super::EditorApp<'_>,
    pos: egui::Pos2,
) {
    frame(app, vec![egui::Event::PointerMoved(pos)], None);
    for pressed in [true, false] {
        frame(app, vec![super::gpu::pointer(pos, pressed)], None);
    }
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT，仅在内存中查看相机"]
fn camera_framing_at_three_widths() {
    use super::{
        gpu::{frames, press},
        EditorApp,
    };
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_CAMERA_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let mut state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        let cam = state.world().active_camera().unwrap().0;
        state.select(Some(cam));
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames(width);
        let shot = |step: &str| out.join(format!("{step}-{width}.png"));
        frame(&mut app, vec![], None);
        let (view, area) = frame(&mut app, vec![], Some(&shot("camera")));
        text(&view, "Game 16:9");
        text(&view, "CameraFollow.lua");
        app.field_query = "camera".into();
        let (filtered, _) = frame(&mut app, vec![], Some(&shot("filter")));
        text(&filtered, "Camera Preview");
        text(&filtered, "CameraFollow.lua");
        assert!(visible_text(&filtered, "core.name").is_none());
        app.field_query.clear();
        frame(&mut app, vec![], None);
        let panel = app.camera_preview.bounds(area).unwrap();
        assert!(area.contains_rect(panel));
        let size = app.viewport.as_ref().unwrap().size;
        let home = app.orbit.view(size);
        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(panel.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., 120.),
                    modifiers: Default::default(),
                },
            ],
            None,
        );
        assert_eq!(home, app.orbit.view(size));
        // 预览标题没有普通视口的手势，右拖它不应转动观察机位。
        let start = panel.left_top() + egui::vec2(2., 2.);
        let end = start + egui::vec2(36., 2.);
        let right = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![egui::Event::PointerMoved(start)],
            vec![right(start, true)],
            vec![egui::Event::PointerMoved(end)],
            vec![right(end, false)],
        ] {
            frame(&mut app, events, None);
        }
        assert_eq!(home, app.orbit.view(size), "预览标题右拖穿透");

        press(width, &mut frame, &mut app, "Show Frustum", None);
        let (view, canvas) = frame(&mut app, vec![], Some(&shot("frustum")));
        assert_eq!(canvas, area);
        assert_ne!(home, app.orbit.view(size));
        let count = view
            .shapes
            .iter()
            .filter(
                |s| matches!(&s.shape,egui::Shape::LineSegment{stroke,..} if stroke.width==1.25),
            )
            .count();
        assert!(count >= 6, "{width} 视锥边过少 {count}");
        tap(&mut frame, &mut app, text(&view, "Game 16:9"));
        let (menu, _) = frame(&mut app, vec![], Some(&shot("aspects")));
        tap(&mut frame, &mut app, text(&menu, "9:16"));
        let (portrait, canvas) = frame(&mut app, vec![], Some(&shot("portrait")));
        assert_eq!(canvas, area);
        text(&portrait, "9:16");
        assert_eq!(app.state.selected(), Some(cam));
        let panel = app.camera_preview.bounds(area).unwrap();
        tap(
            &mut frame,
            &mut app,
            panel.right_top() + egui::vec2(-48., 16.),
        );
        press(width, &mut frame, &mut app, "#16", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("pin")));
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(16)));
        text(&screen, "9:16");
        tap(&mut frame, &mut app, panel.center());
        assert_eq!(app.state.selected(), Some(cam));
        tap(
            &mut frame,
            &mut app,
            panel.right_top() + egui::vec2(-18., 16.),
        );
        frame(&mut app, vec![], None);
        assert!(app.camera_preview.bounds(area).is_none());
        assert_eq!(app.state.selected(), Some(cam));
        press(width, &mut frame, &mut app, "Camera Preview", None);
        frame(&mut app, vec![], None);
        assert!(app.camera_preview.bounds(area).is_some());
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}

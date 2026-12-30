//! 在 Ridge 实测设备画幅、像素检视和 HUD 安全区。
use super::{
    egui,
    game::pixels,
    gpu::{frames_at, press},
    text,
    unsaved::click,
    EditorApp, EditorState, HierarchyUi, World,
};
use std::{path::PathBuf, time::Instant};

#[test]
fn game_display_controls_offer_fixed_pixels_and_safe_area() {
    let mut ui = HierarchyUi::new(World::new(), 1440);
    for label in ["Window", "Game", "Fit"] {
        click(&mut ui, label);
    }
    let out = ui.frame(vec![]);
    text(&out, "1:1");
    text(&out, "2:1");
    click(&mut ui, "1:1");
    let out = ui.frame(vec![]);
    text(&out, "Safe Area");
    text(&out, "Gizmos");
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 同级的 Dawnline 和 XGC_WINDOWS_OUTPUT"]
fn game_display_ridge_checks_texture_and_guides_at_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let project = root.parent().unwrap().join("Dawnline");
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(
            EditorState::load(&project, false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], Some(&shot("fit")));
        let original = pixels(&app);
        press(width, &mut frame, &mut app, "Fit", None);
        press(width, &mut frame, &mut app, "1:1", Some(&shot("scale")));
        frame(&mut app, vec![], Some(&shot("actual")));
        let r = app.game.image.unwrap();
        assert_eq!(r.size(), egui::vec2(1280., 720.));
        assert!(pixels(&app) == original, "改变了游戏纹理");
        for label in ["1:1", "Fit", "Safe Area"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (safe, _) = frame(&mut app, vec![], Some(&shot("safe")));
        text(&safe, "5% margin");
        text(&safe, "1152 × 648");
        text(&safe, "6 outside");
        assert!(pixels(&app) == original, "改变了游戏纹理");
        press(width, &mut frame, &mut app, "1280 × 720", None);
        press(
            width,
            &mut frame,
            &mut app,
            "720 × 1560",
            Some(&shot("devices")),
        );
        frame(&mut app, vec![], Some(&shot("portrait")));
        assert_eq!(app.game.size, [720, 1560]);
        let view = app.game.picture.as_ref().unwrap();
        assert_eq!([view.texture.width(), view.texture.height()], app.game.size);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
#[ignore = "需要 GPU，逐个验证放大后的输入映射、平移和边界裁剪"]
fn game_display_zoom_handles_clipped_controls_without_leaking_to_scene() {
    use super::gpu::pointer;
    use std::{cell::Cell, time::Duration};
    use xgc_world::UiInteraction;
    let mut world = World::new();
    let actor = world.spawn(super::game::button([0.4, 0.5]));
    let id = world.entity(actor).unwrap();
    let mut app = EditorApp::new(EditorState::new(world), Default::default());
    let clock = Cell::new(Instant::now());
    let mut frame = frames_at(1280, 720, || clock.get());
    for label in ["Window", "Game", "Fit", "2:1", "Safe Area", "Play"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let full = app.game.image.unwrap();
    let clip = app.game.visible_image().unwrap();
    assert_eq!(full.size(), egui::vec2(2560., 1440.));
    assert!(full.contains_rect(clip));
    assert!(clip.top() > 370. && clip.width() < 700.);
    let hidden = clip.left_top() - egui::vec2(0., 70.);
    assert!(full.contains(hidden));
    frame(&mut app, vec![egui::Event::PointerMoved(hidden)], None);
    assert!(app.game.focused);
    assert_eq!(app.play_input.take_ui_input().position, None);
    let start = clip.center();
    let delta = egui::vec2(150., -38.);
    let middle = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: Default::default(),
    };
    frame(&mut app, vec![egui::Event::PointerMoved(start)], None);
    frame(&mut app, vec![middle(start, true)], None);
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(start + delta)],
        None,
    );
    frame(&mut app, vec![middle(start + delta, false)], None);
    assert!(!app.game.focused);
    let moved = app.game.image.unwrap();
    assert_eq!(moved, full.translate(delta));
    let pos = moved.min + moved.size() * egui::vec2(0.4, 0.5);
    assert!(clip.contains(pos));
    frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
    clock.set(clock.get() + Duration::from_millis(17));
    frame(
        &mut app,
        vec![pointer(pos, true), pointer(pos, false)],
        None,
    );
    let w = app.state.world();
    assert!(app.game.focused && w.get::<UiInteraction>(w.key(id).unwrap()).unwrap().clicked);
    assert_eq!(app.state.play_log.step, 1);
    press(1280, &mut frame, &mut app, "Stop", None);
    for label in ["2:1", "Fit", "Gizmos"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let (out, _) = frame(&mut app, vec![], None);
    text(&out, "Scene Icons");
    assert!(app.game.image.is_some());
    assert_eq!(app.state.play_log.step, 1);
}

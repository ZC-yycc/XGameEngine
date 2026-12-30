//! 控件字号使用实际字形排版，1:1 只影响视口取景。工程、历史、玩家设置都不应受到影响。
use super::super::{
    gpu::{frames_at, press},
    EditorApp, EditorState, EntityId,
};
use super::{click, pixels, sample, text, verify_render, visible_text};
use xgc_host::Language;
use xgc_world::UiElement;

#[test]
fn hud_scale_changes_overflow_without_mutating_authored_size_or_zoom() {
    let (mut ui, id) = sample("Wrapped heading", 176.);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "HUD Canvas");
    assert!(visible_text(&ui.frame(vec![]), "Overflow").is_none());
    click(&mut ui, "Text 100%");
    click(&mut ui, "200%");
    text(&ui.frame(vec![]), "Overflow");
    click(&mut ui, "1:1");
    text(&ui.frame(vec![]), "Overflow");
    click(&mut ui, "1280 × 720");
    click(&mut ui, "720 × 1280");
    text(&ui.frame(vec![]), "Text 200%");
    click(&mut ui, "Text 200%");
    click(&mut ui, "100%");
    assert!(visible_text(&ui.frame(vec![]), "Overflow").is_none());
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_HUD_OUTPUT"]
fn hud_scale_compares_player_glyphs_at_three_widths() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = std::path::PathBuf::from(std::env::var_os("XGC_HUD_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(EntityId::from_raw(27)));
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let shot = |name: &str| dir.join(format!("{name}-{w}.png"));
        press(w, &mut frame, &mut app, "HUD Canvas", None);
        frame(&mut app, vec![], None);
        let normal = verify_render(
            &app,
            Language::English,
            EditorState::load(&root, false).unwrap().world(),
        );
        press(w, &mut frame, &mut app, "Text 100%", Some(&shot("normal")));
        press(w, &mut frame, &mut app, "150%", Some(&shot("choices")));
        frame(&mut app, vec![], Some(&shot("large")));
        // 对照端独立加载完整场景，只改内存中的字号。
        let mut reference = EditorState::load(&root, false).unwrap();
        assert_eq!(reference.world().world_data(), before);
        let expected = reference.world_mut().unwrap();
        expected.for_each_mut::<UiElement>(|_, e| e.text_size *= 1.5);
        assert!(pixels(&app) != normal);
        for lang in Language::ALL {
            press(w, &mut frame, &mut app, lang.code(), None);
            frame(&mut app, vec![], None);
            verify_render(&app, lang, expected);
        }
        press(w, &mut frame, &mut app, "en", None);
        press(w, &mut frame, &mut app, "Test Input", None);
        frame(&mut app, vec![], Some(&shot("probe")));
        verify_render(&app, Language::English, expected);
        press(w, &mut frame, &mut app, "Edit Layout", None);
        press(w, &mut frame, &mut app, "1280 × 720", None);
        press(w, &mut frame, &mut app, "720 × 1280", None);
        press(w, &mut frame, &mut app, "en", None);
        frame(&mut app, vec![], Some(&shot("narrow")));
        verify_render(&app, Language::English, expected);
        press(w, &mut frame, &mut app, "Text 150%", None);
        press(w, &mut frame, &mut app, "100%", None);
        frame(&mut app, vec![], Some(&shot("restored")));
        verify_render(&app, Language::English, app.state.world());
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo() && !app.state.is_playing());
    }
}

#[test]
fn hud_scale_input_snapshot_keeps_scene_lighting() {
    let (mut ui, _) = sample("Launch", 180.);
    let mut environment = ui.app.state.world().environment().clone();
    environment.lights.clear();
    ui.app
        .state
        .world_mut()
        .unwrap()
        .set_environment(environment.clone());
    click(&mut ui, "Test Input");
    let canvas = ui.app.hud.as_ref().unwrap();
    assert_eq!(canvas.world(&ui.app.state).environment(), &environment);
}

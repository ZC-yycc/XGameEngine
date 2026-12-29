//! 交互检查必须使用窗口按键和宿主命中，不能触发游戏脚本或改动工程。
use super::{egui, key, text, unsaved::click, visible_text, EntityId, HierarchyUi, World};
use egui::Key;
use xgc_world::{UiElement, UiInteraction, UiLayout};

fn button(x: f32) -> UiElement {
    UiElement {
        kind: "button".into(),
        offset_min: [x, 50.],
        offset_max: [x + 100., 90.],
        ..Default::default()
    }
}

#[test]
fn button_inspection_reports_missing_component_and_repairs_it_in_one_step() {
    let mut w = World::new();
    let k = w.spawn((button(100.), UiLayout::default()));
    let id = w.entity(k).unwrap();
    let mut ui = HierarchyUi::new(w, 1280);
    ui.app.state.select(Some(id));
    let original = ui.app.state.world().world_data();
    click(&mut ui, "Test Input");
    let screen = ui.frame(vec![]);
    text(&screen, "Missing interaction");
    text(&screen, "Add Interaction");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Add Interaction");
    let screen = ui.frame(vec![]);
    text(&screen, "Tab order  1 / 1");
    text(&screen, "Add Script Component");
    text(&screen, "Interactable");
    assert!(ui.app.state.undo().unwrap());
    text(&ui.frame(vec![]), "Missing interaction");
    assert_eq!(ui.app.state.world().world_data(), original);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn disabled_button_is_excluded_and_script_entry_is_explicit() {
    let mut w = World::new();
    let k = w.spawn((
        UiElement {
            interactable: false,
            ..button(100.)
        },
        UiLayout::default(),
        UiInteraction::default(),
    ));
    let id = w.entity(k).unwrap();
    let mut ui = HierarchyUi::new(w, 1280);
    ui.app.state.select(Some(id));
    let original = ui.app.state.world().world_data();
    click(&mut ui, "Test Input");
    let screen = ui.frame(vec![]);
    text(&screen, "Interaction disabled");
    assert!(visible_text(&screen, "Tab order  1 / 1").is_none());
    click(&mut ui, "Add Script Component");
    assert!(ui
        .app
        .state
        .world()
        .has::<xgc_world::Script>(ui.app.state.world().key(id).unwrap()));
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), original);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn unicode_object_name_can_be_created_found_and_reopened() {
    use xgc_world::Name;
    let name = "桥 일본어 Русский 日本語";
    let mut ui = HierarchyUi::new(World::new(), 1280);
    click(&mut ui, "New");
    click(&mut ui, "New Empty Object");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text(name.into())]);
    ui.frame(vec![key(Key::Enter)]);
    let id = ui.app.state.selected().unwrap();
    let temp = crate::scratch::Scratch::new();
    let file = temp.0.join("场景 テスト.json");
    ui.app.state.save_as(&file).unwrap();
    let mut ui = HierarchyUi::with_state(super::EditorState::open(&file).unwrap(), 1280);
    let world = ui.app.state.world();
    assert_eq!(
        world.get::<Name>(world.key(id).unwrap()).unwrap().value,
        name
    );
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Text("русский".into())]);
    ui.frame(vec![key(Key::Enter)]);
    assert_eq!(ui.app.state.selected(), Some(id));
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT、XGC_HUD_OUTPUT。只操作预览快照"]
fn hud_button_and_english_preferences_at_three_widths() {
    use super::{
        gpu::{frames, pointer, press},
        EditorApp, EditorState,
    };
    use std::path::PathBuf;
    use xgc_host::window::fit_viewport;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_HUD_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let mut frame = frames(width);
        let mut state = EditorState::load(&root, false).unwrap();
        let id = EntityId::from_raw(31);
        let before = state.world().world_data();
        state.select(Some(id));
        let mut app = EditorApp::new(state, Default::default());
        let shot = |stage: &str| out.join(format!("{stage}-{width}.png"));
        press(
            width,
            &mut frame,
            &mut app,
            "Preferences",
            Some(&shot("button")),
        );
        press(
            width,
            &mut frame,
            &mut app,
            "English",
            Some(&shot("preferences")),
        );
        let (options, _) = frame(&mut app, vec![], Some(&shot("languages")));
        let n = options
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="English"))
            .count();
        assert_eq!(n, 2, "语言下拉框应只包含 English");
        for name in [
            "简体中文",
            "繁體中文",
            "日本語",
            "한국어",
            "Русский",
            "Japanese",
            "Russian",
            "Korean",
        ] {
            assert!(visible_text(&options, name).is_none());
        }
        let choice = options
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "English" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        frame(&mut app, vec![egui::Event::PointerMoved(choice)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(choice, down)], None);
        }
        assert!(app.prompt.is_none());
        press(width, &mut frame, &mut app, "Close", None);
        assert!(app.prompt.is_none());
        press(width, &mut frame, &mut app, "Test Input", None);
        frame(&mut app, vec![], None);
        let (screen, area) = frame(&mut app, vec![], Some(&shot("test-input")));
        for label in [
            "Hit area  160 × 44 px",
            "Tab order  1 / 1",
            "HudDemo.lua",
            "Edit Layout",
        ] {
            text(&screen, label);
        }
        let image = fit_viewport(area, [1280, 720]).unwrap();
        let at = |x, y| image.min + egui::vec2(x, y) * image.width() / 1280.;
        let inside = at(120., 158.);
        let outside = at(210., 158.);
        for (end, result) in [(outside, "Click cancelled"), (inside, "Clicked #31")] {
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(inside), pointer(inside, true)],
                None,
            );
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(end), pointer(end, false)],
                None,
            );
            text(&frame(&mut app, vec![], None).0, result);
        }
        for (k, expected) in [
            (Key::Tab, "Focused #31"),
            (Key::Enter, "Key activated #31"),
            (Key::Space, "Key activated #31"),
        ] {
            frame(&mut app, vec![key(k)], None);
            let (screen, next) = frame(&mut app, vec![], Some(&shot(&format!("test-{k:?}"))));
            assert_eq!(next, area);
            text(&screen, expected);
            let w = app.hud.as_ref().unwrap().world(&app.state);
            assert!(w.get::<UiInteraction>(w.key(id).unwrap()).unwrap().focused);
        }
        press(width, &mut frame, &mut app, "HudDemo.lua", None);
        text(
            &frame(&mut app, vec![], Some(&shot("binding"))).0,
            "Select Script",
        );
        frame(&mut app, vec![key(Key::Escape)], None);
        assert!(app.windows.picker.is_none());
        assert!(app.hud.as_ref().unwrap().testing());
        press(width, &mut frame, &mut app, "Edit Layout", None);
        let (screen, _) = frame(&mut app, vec![], None);
        text(&screen, "Game text  en");
        text(&screen, "Click me");
        press(width, &mut frame, &mut app, "Back to Scene", None);
        assert!(app.hud.is_none());
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo() && !app.state.is_playing());
    }
}

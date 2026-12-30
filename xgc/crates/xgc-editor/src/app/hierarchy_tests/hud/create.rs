//! 从空场景的真实菜单走到保存重开，检查层级、布局、交互与失败原子性。
use super::super::{
    gpu::{frames_at, press},
    EditorApp, EditorState,
};
use super::{click, layout, text, EntityId, HierarchyUi, Parent, UiElement, UiLayout, World};
use crate::app::first_frame_tests::static_project;
use xgc_world::{Name, UiInteraction};

fn empty(path: &std::path::Path) -> EditorState {
    let mut s = EditorState::open(path).unwrap();
    s.open_scene("empty.json").unwrap();
    s
}

fn create(ui: &mut HierarchyUi<'_>, label: &str) -> EntityId {
    click(ui, "New");
    click(ui, label);
    assert!(ui.app.prompt.is_none());
    ui.app.state.selected().unwrap()
}

#[test]
fn hud_create_controls_save_reopen_and_undo_as_one_edit() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(empty(&tmp.0), 1280);
    let panel = create(&mut ui, "UI Panel");
    text(&ui.frame(vec![]), "Back to Scene");
    click(&mut ui, "1280 × 720");
    click(&mut ui, "720 × 1280");
    let label = create(&mut ui, "UI Text");
    let first = create(&mut ui, "UI Button");
    let second = create(&mut ui, "UI Button");
    let image = create(&mut ui, "UI Image");
    text(&ui.frame(vec![]), "720 × 1280");
    let state = &mut ui.app.state;
    assert!(state.undo().unwrap());
    assert!(state.world().key(image).is_none());
    assert!(state.world().key(second).is_some());
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let reopened = empty(&tmp.0);
    let w = reopened.world();
    let [px, py, pw, ph] = layout(w, panel);
    let mut bottom = py;
    for (id, kind) in [
        (label, "text"),
        (first, "button"),
        (second, "button"),
        (image, "image"),
    ] {
        let key = w.key(id).unwrap();
        let e = w.get::<UiElement>(key).unwrap();
        assert_eq!(e.kind, kind);
        assert_eq!(e.interactable, kind == "button");
        assert_eq!(w.has::<UiInteraction>(key), kind == "button");
        assert!(w.has::<UiLayout>(key));
        assert_eq!(w.get::<Parent>(key).unwrap().entity, panel);
        let [x, y, width, height] = layout(w, id);
        assert!(x >= px && y >= bottom && x + width <= px + pw && y + height <= py + ph);
        bottom = y + height;
    }
    let name = |id| &w.get::<Name>(w.key(id).unwrap()).unwrap().value;
    assert_ne!(name(first), name(second));
}

#[test]
fn hud_create_tiny_panel_and_ambiguous_selection_do_not_claim_an_id() {
    let mut w = World::new();
    let panel = w.spawn((
        UiElement {
            offset_max: [10., 8.],
            ..Default::default()
        },
        UiLayout::default(),
    ));
    let other = w.spawn((Name {
        value: "Box".into(),
    },));
    let ids = [w.entity(panel).unwrap(), w.entity(other).unwrap()];
    let mut ui = HierarchyUi::new(w, 1280);
    ui.app.state.select(Some(ids[0]));
    let before = ui.app.state.world().world_data();
    assert_eq!(create(&mut ui, "UI Button"), ids[0]);
    assert!(ui.app.status.as_deref().unwrap().contains("space"));
    ui.app.state.select_many(ids.to_vec());
    click(&mut ui, "New");
    click(&mut ui, "UI Button");
    assert_eq!(ui.app.state.group(), &ids);
    assert!(!ui.app.state.can_undo());
    assert_eq!(before, ui.app.state.world().world_data());
}

#[test]
fn hud_create_stale_manifest_preserves_selection_and_history() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(empty(&tmp.0), 1280);
    let id = create(&mut ui, "UI Panel");
    let path = tmp.0.join("project.xgc");
    let saved = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"invalid").unwrap();
    let before = ui.app.state.world().world_data();
    assert_eq!(create(&mut ui, "UI Text"), id);
    assert_eq!(std::fs::read(&path).unwrap(), b"invalid");
    assert_eq!(ui.app.state.world().world_data(), before);
    std::fs::write(&path, saved).unwrap();
    assert_ne!(create(&mut ui, "UI Text"), id);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data().entities, before.entities);
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT"]
fn hud_create_at_three_widths() {
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = static_project();
        let mut app = EditorApp::new(empty(&tmp.0), Default::default());
        app.content_open = Some(false);
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        let mut buttons = Vec::new();
        for item in ["UI Panel", "UI Text", "UI Button", "UI Button"] {
            press(w, &mut frame, &mut app, "New", None);
            press(
                w,
                &mut frame,
                &mut app,
                item,
                (item == "UI Text").then_some(shot("menu").as_path()),
            );
            if item == "UI Button" {
                buttons.push(app.state.selected().unwrap());
            }
        }
        let original = app.state.world().world_data();
        frame(&mut app, vec![], None);
        press(w, &mut frame, &mut app, "Test Input", Some(&shot("canvas")));
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("test")));
        text(&screen, "Tab order  2 / 2");
        use super::super::{egui::Key, key};
        // 每次按键都要松开，否则 egui 会把第二次 Tab 标成自动重复。
        let tap = |k| {
            let mut release = key(k);
            if let super::egui::Event::Key { pressed, .. } = &mut release {
                *pressed = false;
            }
            vec![key(k), release]
        };
        for (i, id) in buttons.into_iter().enumerate() {
            frame(&mut app, tap(Key::Tab), None);
            text(&frame(&mut app, vec![], None).0, &format!("Focused #{id}"));
            frame(&mut app, tap(Key::Enter), None);
            let (screen, _) = frame(&mut app, vec![], Some(&shot(&format!("focused-{i}"))));
            text(&screen, &format!("Key activated #{id}"));
            assert_eq!(app.state.selected(), Some(id));
        }
        assert_eq!(app.state.world().world_data(), original);
        assert!(!app.state.is_playing());
    }
}

#[test]
fn hud_create_rejects_a_prefab_member_even_through_a_panel() {
    let mut w = World::new();
    let k = w.spawn((xgc_world::PrefabInstance {
        source: "example.prefab".into(),
        source_id: 7,
        root: false,
    },));
    let member = w.entity(k).unwrap();
    let child = w.spawn((
        Parent { entity: member },
        UiElement {
            offset_max: [320., 300.],
            ..Default::default()
        },
        UiLayout::default(),
    ));
    let id = w.entity(child).unwrap();
    let mut ui = HierarchyUi::new(w, 1280);
    ui.app.state.select(Some(id));
    assert_eq!(create(&mut ui, "UI Button"), id);
    assert!(ui.app.status.as_deref().unwrap().contains("prefab"));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn hud_create_root_from_context_menu_keeps_the_inspector_pin() {
    use super::super::{egui, instances::secondary};
    let mut w = World::new();
    let k = w.spawn((Name {
        value: "Box".into(),
    },));
    let id = w.entity(k).unwrap();
    let mut ui = HierarchyUi::new(w, 1280);
    ui.app.state.select(Some(id));
    ui.app.state.toggle_inspector_pin();
    let pos = egui::pos2(116., 336.);
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        ui.frame(vec![secondary(pos, pressed)]);
    }
    click(&mut ui, "UI Button");
    let new = ui.app.state.selected().unwrap();
    assert_ne!(id, new);
    let w = ui.app.state.world();
    let key = w.key(new).unwrap();
    assert!(w.has::<UiInteraction>(key) && !w.has::<Parent>(key));
    assert_eq!(ui.app.state.inspector_pin(), Some(id));
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
}

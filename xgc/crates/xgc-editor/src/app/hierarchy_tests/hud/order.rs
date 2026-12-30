//! 用层级树创建按钮并通过 Test Input 排序，保存后让模拟器读回确认。
use super::super::{
    egui,
    gpu::{frames_at, press},
    key, EditorApp, EditorState,
};
use super::{click, text, EntityId, HierarchyUi, World};
use crate::app::first_frame_tests::static_project;
use xgc_sim::{System, UiFocusSystem, UiLayoutSystem};
use xgc_world::{UiElement, UiInteraction, UiLayout};

fn empty(path: &std::path::Path) -> EditorState {
    let mut state = EditorState::open(path).unwrap();
    state.open_scene("empty.json").unwrap();
    state
}

fn list(world: &World) -> Vec<EntityId> {
    xgc_sim::ui_focus_order(world)
        .into_iter()
        .map(|t| t.id)
        .collect()
}

#[test]
fn hud_order_earlier_later_undo_redo_and_keyboard_after_reopen() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(empty(&tmp.0), 1280);
    let mut ids = vec![];
    for item in ["UI Panel", "UI Button", "UI Button", "UI Button"] {
        click(&mut ui, "New");
        click(&mut ui, item);
        if item == "UI Button" {
            ids.push(ui.app.state.selected().unwrap());
        }
    }
    let [a, b, c] = <[EntityId; 3]>::try_from(ids).unwrap();
    ui.app.state.save().unwrap();
    let clean = ui.app.state.world().world_data();
    click(&mut ui, "Test Input");
    text(&ui.frame(vec![]), "Tab order  3 / 3");
    click(&mut ui, "Later");
    assert_eq!(ui.app.state.world().world_data(), clean);
    click(&mut ui, "Earlier");
    text(&ui.frame(vec![]), "Tab order  2 / 3");
    assert_eq!(list(ui.app.state.world()), [a, c, b]);
    click(&mut ui, "Later");
    assert_eq!(list(ui.app.state.world()), [a, b, c]);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(list(ui.app.state.world()), [a, c, b]);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(list(ui.app.state.world()), [a, b, c]);
    assert!(!ui.app.state.is_dirty());
    assert!(ui.app.state.redo().unwrap());
    ui.app.state.save().unwrap();
    let mut reopened = empty(&tmp.0);
    let w = reopened.world_mut().unwrap();
    UiLayoutSystem {
        viewport: [720., 1280.],
    }
    .run(w, 0.);
    assert_eq!(list(w), [a, c, b]);
    let input = w.spawn((xgc_world::UiInput::default(),));
    for id in [a, c, b, a] {
        w.get_mut::<xgc_world::UiInput>(input).unwrap().nav = "tab";
        UiFocusSystem.run(w, 0.);
        assert!(w.get::<UiInteraction>(w.key(id).unwrap()).unwrap().focused);
    }
}

fn buttons() -> (World, EntityId, EntityId) {
    let mut world = World::new();
    let mut spawn = |y: f32, text: &str| {
        let k = world.spawn((
            xgc_world::Name { value: text.into() },
            UiElement {
                kind: "button".into(),
                text: text.into(),
                background: [0.02, 0.1, 0.31, 1.],
                text_align: "center".into(),
                offset_min: [510., y],
                offset_max: [770., y + 56.],
                ..Default::default()
            },
            UiLayout::default(),
            UiInteraction::default(),
        ));
        world.entity(k).unwrap()
    };
    let first = spawn(362., "Continue");
    let second = spawn(282., "Inventory");
    (world, first, second)
}

#[test]
#[ignore = "需要 GPU、XGC_WINDOWS_OUTPUT"]
fn hud_order_at_three_widths() {
    let dir = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (world, first, second) = buttons();
        let mut state = EditorState::new(world);
        state.select(Some(second));
        let mut app = EditorApp::new(state, Default::default());
        app.content_open = Some(false);
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let shot = |name: &str| dir.join(format!("{name}-{w}.png"));
        press(w, &mut frame, &mut app, "Test Input", None);
        press(w, &mut frame, &mut app, "Earlier", Some(&shot("before")));
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("after")));
        text(&screen, "Tab order  1 / 2");
        assert_eq!(list(app.state.world()), [second, first]);
        press(w, &mut frame, &mut app, "Edit Layout", None);
        press(w, &mut frame, &mut app, "Test Input", None);
        frame(&mut app, vec![], None);
        for (k, id, label) in [
            (egui::Key::Tab, second, "tab"),
            (egui::Key::ArrowDown, first, "down"),
        ] {
            frame(&mut app, vec![key(k)], None);
            let (screen, _) = frame(&mut app, vec![], Some(&shot(label)));
            text(&screen, &format!("Focused #{id}"));
            assert_eq!(app.state.selected(), Some(id));
        }
    }
}

#[test]
fn hud_order_keeps_hidden_and_disabled_indices_and_undo_restores_automatic() {
    let (mut world, a, b) = buttons();
    let inactive = [(true, false), (false, true)].map(|(visible, interactable)| {
        let k = world.spawn((
            UiElement {
                tab_index: 75,
                visible,
                interactable,
                ..Default::default()
            },
            UiLayout::default(),
            UiInteraction::default(),
        ));
        world.entity(k).unwrap()
    });
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(Some(b));
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Test Input");
    click(&mut ui, "Earlier");
    let world = ui.app.state.world();
    let index = |id| {
        world
            .get::<UiElement>(world.key(id).unwrap())
            .unwrap()
            .tab_index
    };
    assert_eq!([index(a), index(b)], [2, 1]);
    assert_eq!(inactive.map(index), [75, 75]);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(before, ui.app.state.world().world_data());
    assert!(!ui.app.state.can_undo());
}

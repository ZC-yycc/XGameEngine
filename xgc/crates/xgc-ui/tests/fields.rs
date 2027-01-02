//! 通过正式的树、按键和指针检查通用控件，避免直接改写实例值。
use xgc_ui::{
    input::{DesktopClipboard, Key, ModifiersState, MouseButton::Left, NamedKey, Stroke},
    layout::Theme,
    NumberBox, WidgetId, WidgetTree,
};

fn arrange(t: &mut WidgetTree) {
    t.layout([420, 360], 1., Theme::default(), &mut |s, _| {
        [s.chars().count() as f64 * 8., 18.]
    })
    .unwrap();
}

fn send(t: &mut WidgetTree, key: Key, text: Option<String>) -> bool {
    t.key(
        Stroke {
            key,
            text,
            modifiers: ModifiersState::empty(),
            pressed: true,
            repeat: false,
        },
        &mut DesktopClipboard::default(),
    )
}
fn key(t: &mut WidgetTree, k: NamedKey) {
    assert!(send(t, Key::Named(k), None));
}
fn type_text(t: &mut WidgetTree, s: &str) {
    assert!(send(t, Key::Character(s.into()), Some(s.into())));
}
fn click(t: &mut WidgetTree, id: WidgetId) {
    arrange(t);
    let rect = t.geometry(id).unwrap().visible;
    let p = std::array::from_fn(|i| ((rect.min[i] + rect.max[i]) / 2) as f32);
    assert_eq!(t.hit_test(p.map(|x| x as u32)).unwrap().widget, id);
    assert!(t.press(Left, p));
    assert!(t.release(Left, p, 1., None));
    assert!(t.finish_input_batch(None));
}

#[test]
fn number_click_edit_submit_and_escape_use_the_registered_value() {
    let mut t = WidgetTree::new();
    let id = t.mount(t.root(), NumberBox::default()).unwrap();
    click(&mut t, id);
    assert_eq!(t.draft().map(|d| d.text()), Some("0"));
    type_text(&mut t, "42.25");
    key(&mut t, NamedKey::Enter);
    assert_eq!(t.get::<NumberBox>(id).unwrap().value, 42.25);
    click(&mut t, id);
    type_text(&mut t, "10");
    key(&mut t, NamedKey::Escape);
    assert_eq!(t.get::<NumberBox>(id).unwrap().value, 42.25);
}

#[test]
fn number_uses_tab_and_steps_without_crossing_limits() {
    let mut t = WidgetTree::new();
    let id = t
        .mount(
            t.root(),
            NumberBox {
                step: 0.25,
                max: 0.5,
                ..Default::default()
            },
        )
        .unwrap();
    arrange(&mut t);
    key(&mut t, NamedKey::Tab);
    assert_eq!(t.focused(), Some(id));
    for _ in 0..3 {
        key(&mut t, NamedKey::ArrowUp);
    }
    assert_eq!(t.get::<NumberBox>(id).unwrap().value, 0.5);
    key(&mut t, NamedKey::ArrowDown);
    assert_eq!(t.get::<NumberBox>(id).unwrap().value, 0.25);
}

use std::{cell::RefCell, rc::Rc};
use xgc_ui::{
    input::{Action, Ime, Reply},
    layout::Part,
    Choice, TextBox, Toggle, TreeRow,
};

#[test]
fn invalid_draft_stays_for_correction_before_tab_moves() {
    let mut t = WidgetTree::new();
    let id = t.mount(t.root(), NumberBox::default()).unwrap();
    let other = t.mount(t.root(), TextBox::new("Name", "Pillar")).unwrap();
    click(&mut t, id);
    for bad in ["101", "NaN", "3e400", "xyz"] {
        type_text(&mut t, bad);
        key(&mut t, NamedKey::Tab);
        assert_eq!(t.focused(), Some(id));
        assert_eq!(t.get::<NumberBox>(id).unwrap().value, 0.);
        assert!(t.draft().unwrap().error().unwrap().contains("100"));
        assert_eq!(t.draft().unwrap().selection(), 0..bad.len());
    }
    type_text(&mut t, "50");
    assert!(t.draft().unwrap().error().is_none());
    key(&mut t, NamedKey::Tab);
    assert_eq!(t.focused(), Some(other));
    assert_eq!(t.get::<NumberBox>(id).unwrap().value, 50.);
    type_text(&mut t, "柱");
    t.ime(Ime::Enabled);
    t.ime(Ime::Preedit("zi".into(), None));
    key(&mut t, NamedKey::Enter);
    assert_eq!(t.get::<TextBox>(other).unwrap().value, "Pillar");
    t.ime(Ime::Commit("子".into()));
    key(&mut t, NamedKey::Enter);
    assert_eq!(t.get::<TextBox>(other).unwrap().value, "柱子");
}

#[test]
fn toggle_respects_disabled_and_handled_and_group_arrows() {
    let mut t = WidgetTree::new();
    let id = t.mount(t.root(), Toggle::new("Meshes", false)).unwrap();
    let disabled = t
        .mount(
            t.root(),
            Toggle {
                enabled: false,
                ..Toggle::new("Locked", false)
            },
        )
        .unwrap();
    let group = t
        .mount(t.root(), TreeRow::group("Transform", true))
        .unwrap();
    arrange(&mut t);
    let bounds = *t.geometry(id).unwrap();
    click(&mut t, id);
    assert!(t.get::<Toggle>(id).unwrap().checked);
    assert_eq!(t.geometry(id), Some(&bounds));
    arrange(&mut t);
    assert!(t.focus(Some(disabled)).is_err());
    let p = t.geometry(disabled).unwrap().visible.min;
    assert_ne!(t.hit_test(p).unwrap().widget, disabled);
    t.on_input(id, |m| {
        if matches!(m.action, Action::Activate { .. }) {
            Reply::Handled
        } else {
            Reply::Pass
        }
    })
    .unwrap();
    key(&mut t, NamedKey::Space);
    assert!(t.get::<Toggle>(id).unwrap().checked);
    key(&mut t, NamedKey::Tab);
    assert_eq!(t.focused(), Some(group));
    key(&mut t, NamedKey::ArrowLeft);
    assert!(!t.get::<TreeRow>(group).unwrap().expanded);
    key(&mut t, NamedKey::ArrowRight);
    assert!(t.get::<TreeRow>(group).unwrap().expanded);
}

#[test]
fn dropdown_has_one_selection_and_a_clipped_scroll_window() {
    let mut t = WidgetTree::new();
    let id = t
        .mount(
            t.root(),
            Choice::new("Layer", (0..40).map(|n| n.to_string()).collect()),
        )
        .unwrap();
    click(&mut t, id);
    key(&mut t, NamedKey::End);
    let menu = t.menu_layout().unwrap();
    assert!(menu.first > 0 && menu.row(39).unwrap().max[1] <= 360);
    assert!(t.wheel([12., 80.], [0., 12.]));
    key(&mut t, NamedKey::Enter);
    assert_eq!(t.get::<Choice>(id).unwrap().index, 38);
    assert_eq!(t.popup(), None);
    assert_eq!(t.focused(), Some(id));
    key(&mut t, NamedKey::Space);
    key(&mut t, NamedKey::Home);
    key(&mut t, NamedKey::Escape);
    assert_eq!(t.get::<Choice>(id).unwrap().index, 38);
}

#[test]
fn menu_emits_once_and_never_relabels_its_button() {
    let mut t = WidgetTree::new();
    let id = t
        .mount(
            t.root(),
            Choice::menu("View", vec!["Expand all".into(), "Collapse all".into()]),
        )
        .unwrap();
    let results = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&results);
    t.on_input(id, move |m| {
        if let Action::Choose(i) = m.action {
            log.borrow_mut().push(*i);
        }
        Reply::Pass
    })
    .unwrap();
    click(&mut t, id);
    let p = t.menu_layout().unwrap().row(1).unwrap().min;
    assert_eq!(t.hit_test(p).unwrap().part, Part::MenuItem(1));
    let p = p.map(|x| x as f32);
    t.press(Left, p);
    t.release(Left, p, 1., None);
    t.finish_input_batch(None);
    assert_eq!(t.popup(), None);
    assert_eq!(t.get::<Choice>(id).unwrap().caption(), "View");
    click(&mut t, id);
    assert!(t.press(Left, [10., 340.]));
    assert_eq!(t.popup(), None);
    assert_eq!(*results.borrow(), vec![1]);
}

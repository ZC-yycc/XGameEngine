//! 拖动后保留同一正文。树内原有的控件即使槽号相同也不能串用。
use std::{cell::Cell, rc::Rc};
use xgc_ui::{
    input::{Action, DesktopClipboard, Key, ModifiersState as Mods, Phase, Reply, Stroke},
    layout::Theme,
    Button, Container, TextBox, WidgetTree,
};

fn arrange(t: &mut WidgetTree, scale: f64) {
    t.layout([700, 600], scale, Theme::default(), &mut |s, h| {
        [s.len() as f64 * h * 0.5, h]
    })
    .unwrap();
}
#[test]
fn transfer_remeasures_moves_input_and_owns_updates_even_after_slot_reuse() {
    let mut a = WidgetTree::new();
    let mut b = WidgetTree::new();
    let source = a.root();
    let target = b.root();
    let body = a.mount(source, Container::default()).unwrap();
    let field = a.mount(body, TextBox::new("Filter", "")).unwrap();
    let local = b
        .mount(target, TextBox::new("Other", "Destination"))
        .unwrap();
    arrange(&mut a, 1.);
    arrange(&mut b, 1.5);
    let normal = a.geometry(field).unwrap().visible.size();
    a.begin_edit(field, "Do not lose this draft".into())
        .unwrap();
    a.select_text(1, 5).unwrap();
    a.transfer_to(body, &mut b, target).unwrap();
    assert!(a.get::<TextBox>(field).is_none() && a.draft().is_none());
    assert!(a
        .take_updates()
        .iter()
        .all(|u| u.widget != field && u.widget != body));
    assert_eq!(b.focused(), Some(field));
    assert_eq!(b.draft().unwrap().selection(), 1..5);
    assert_eq!(b.get::<TextBox>(local).unwrap().value, "Destination");
    arrange(&mut b, 1.5);
    assert!(b.geometry(field).unwrap().visible.size()[1] > normal[1]);
    assert!(b.take_updates().iter().any(|u| u.widget == field));
    let other = a.mount(source, TextBox::new("Outside", "Keep")).unwrap();
    let replacement = a.mount(source, TextBox::new("Fresh", "New")).unwrap();
    for _ in 0..20 {
        b.transfer_to(body, &mut a, source).unwrap();
        arrange(&mut a, 1.);
        assert_eq!(a.geometry(field).unwrap().visible.size(), normal);
        assert_eq!(a.get::<TextBox>(replacement).unwrap().value, "New");
        assert_eq!(a.draft().unwrap().text(), "Do not lose this draft");
        a.transfer_to(body, &mut b, target).unwrap();
    }
    b.destroy(body).unwrap();
    assert!(b.get::<TextBox>(field).is_none());
    assert!(b
        .take_updates()
        .iter()
        .all(|u| u.widget != field && u.widget != body));
    assert_eq!(a.get::<TextBox>(other).unwrap().value, "Keep");
    assert_eq!(b.get::<TextBox>(local).unwrap().value, "Destination");
}

#[test]
fn a_shortcut_conflict_rejects_the_entire_move_then_a_retry_routes_once() {
    let mut a = WidgetTree::new();
    let mut b = WidgetTree::new();
    let source = a.root();
    let target = b.root();
    let body = a.mount(source, Container::default()).unwrap();
    let action = a.mount(body, Button::new("Apply")).unwrap();
    let other = b.mount(target, Button::new("Another")).unwrap();
    let count = Rc::new(Cell::new(0));
    let applied = count.clone();
    a.on_input(action, move |e| {
        if e.phase == Phase::Target && matches!(e.action, Action::Activate { .. }) {
            applied.set(applied.get() + 1);
            return Reply::Handled;
        }
        Reply::Pass
    })
    .unwrap();
    let key = Key::Character("p".into());
    for (t, id) in [(&mut a, action), (&mut b, other)] {
        t.shortcut(id, key.clone(), Mods::CONTROL).unwrap();
        arrange(t, 1.);
    }
    let send = |t: &mut WidgetTree| {
        t.key(
            Stroke {
                key: key.clone(),
                modifiers: Mods::CONTROL,
                pressed: true,
                repeat: false,
                text: None,
            },
            &mut DesktopClipboard::default(),
        )
    };
    assert!(a.check_shortcuts(body, &b).is_err());
    assert!(a.transfer_to(body, &mut b, target).is_err());
    assert!(send(&mut a));
    assert_eq!(count.get(), 1);
    b.destroy(other).unwrap();
    a.check_shortcuts(body, &b).unwrap();
    a.transfer_to(body, &mut b, target).unwrap();
    arrange(&mut a, 1.);
    arrange(&mut b, 1.);
    assert!(!send(&mut a));
    assert!(send(&mut b));
    assert_eq!(count.get(), 2);
}

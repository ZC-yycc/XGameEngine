//! 通过公开输入路径复验捕获、组合输入和命令归属。测试不读取桌面剪贴板。
use std::{cell::RefCell, rc::Rc};
use xgc_ui::{
    input::*,
    layout::{Part, Pixels, Theme},
    Button, Container, WidgetId, WidgetTree,
};
use ModifiersState as Mods;
use MouseButton::{Left, Right};
#[path = "input/pointer.rs"]
mod pointer;
use NamedKey::{Enter, Escape, Tab};

#[derive(Default)]
struct Clip(String, bool);
impl Clipboard for Clip {
    fn read(&mut self) -> Result<String, String> {
        if self.1 {
            Err("Clipboard busy.".into())
        } else {
            Ok(self.0.clone())
        }
    }
    fn write(&mut self, text: &str) -> Result<(), String> {
        if self.1 {
            return Err("Clipboard busy.".into());
        }
        self.0 = text.into();
        Ok(())
    }
}

fn layout(t: &mut WidgetTree) {
    t.layout([500, 420], 1., Theme::default(), &mut |s, _| {
        [s.len() as f64 * 8., 18.]
    })
    .unwrap();
}
fn binding(role: Role) -> Binding {
    Binding {
        role,
        name: "File name".to_owned(),
        ..Default::default()
    }
}
fn row(t: &mut WidgetTree, parent: WidgetId, label: &str) -> WidgetId {
    t.mount(parent, Button::new(label)).unwrap()
}
fn stroke(key: Key, modifiers: Mods) -> Stroke {
    Stroke {
        text: None,
        key,
        modifiers,
        pressed: true,
        repeat: false,
    }
}
fn named(k: NamedKey) -> Stroke {
    stroke(Key::Named(k), Mods::empty())
}
fn ctrl(k: &str) -> Stroke {
    stroke(
        Key::Character(k.into()),
        if cfg!(target_os = "macos") {
            Mods::SUPER
        } else {
            Mods::CONTROL
        },
    )
}
fn text(value: &str) -> Stroke {
    Stroke {
        text: Some(value.into()),
        ..stroke(Key::Character(value.into()), Mods::empty())
    }
}

type Trace = Rc<RefCell<Vec<(WidgetId, Phase, Action)>>>;
fn watch(t: &mut WidgetTree, id: WidgetId, log: &Trace) {
    let events = log.clone();
    t.on_input(id, move |e| {
        events
            .borrow_mut()
            .push((e.current, e.phase, e.action.clone()));
        if matches!(e.action, Action::Drop { .. }) && e.phase == Phase::Target {
            Reply::Handled
        } else {
            Reply::Pass
        }
    })
    .unwrap();
}
fn trace(t: &mut WidgetTree, id: WidgetId) -> Trace {
    let log = Trace::default();
    watch(t, id, &log);
    log
}
fn events(log: &Trace) -> Vec<Action> {
    log.borrow()
        .iter()
        .filter(|(_, phase, _)| *phase == Phase::Target)
        .map(|(_, _, a)| a.clone())
        .collect()
}
fn form() -> (WidgetTree, WidgetId, WidgetId, Trace) {
    let mut t = WidgetTree::new();
    let root = t.root();
    let open = row(&mut t, root, "Rename");
    let field = row(&mut t, root, "");
    t.bind(field, binding(Role::Text)).unwrap();
    let log = trace(&mut t, open);
    watch(&mut t, field, &log);
    layout(&mut t);
    (t, open, field, log)
}

#[test]
fn ordered_route_and_handled_child_do_not_activate_the_parent() {
    let mut t = WidgetTree::new();
    let root = t.root();
    let panel = t.mount(root, Container::default()).unwrap();
    let child = row(&mut t, panel, "Copy");
    let log = trace(&mut t, root);
    watch(&mut t, panel, &log);
    watch(&mut t, child, &log);
    layout(&mut t);
    assert_eq!(t.accessible_name(child), Some("Copy"));
    assert!(t.press(Left, [3., 4.]));
    assert_eq!(t.captured().unwrap().widget, child);
    assert_eq!(t.captured().unwrap().part, Part::Body);
    t.pointer_moved([600., 4.]);
    assert!(t.release(Left, [600., 4.], 0., None));
    t.finish_input_batch(None);
    let order: Vec<_> = log
        .borrow()
        .iter()
        .filter(|(_, _, a)| matches!(a, Action::Down { .. }))
        .map(|&(w, p, _)| (w, p))
        .collect();
    use Phase::*;
    assert_eq!(
        order,
        [
            (root, Capture),
            (panel, Capture),
            (child, Target),
            (panel, Bubble),
            (root, Bubble)
        ]
    );
    assert!(!events(&log)
        .iter()
        .any(|a| matches!(a, Action::Activate { .. })));
    assert!(events(&log).contains(&Action::Move([600., 4.])));
    t.on_input(child, |e| {
        if matches!(e.action, Action::Activate { .. }) {
            Reply::Handled
        } else {
            Reply::Pass
        }
    })
    .unwrap();
    let point = [11., 10.];
    t.press(Left, point);
    t.release(Left, point, 1., None);
    t.finish_input_batch(None);
    let activations: Vec<_> = log
        .borrow()
        .iter()
        .filter(|(_, _, a)| matches!(a, Action::Activate { .. }))
        .map(|&(w, p, _)| (w, p))
        .collect();
    assert_eq!(
        activations,
        [(root, Capture), (panel, Capture), (child, Target)]
    );
}

#[test]
fn keyboard_only_edit_submit_cancel_return_and_skip_disabled() {
    let (mut t, open, field, log) = form();
    let mut clip = Clip::default();
    let root = t.root();
    let blocked = row(&mut t, root, "Delete");
    t.invoke(blocked, "set_enabled", &[xgc_reflect::Value::Bool(false)])
        .unwrap();
    layout(&mut t);
    assert_eq!(t.accessible_name(field), Some("File name"));
    assert!(t.key(named(Tab), &mut clip));
    assert_eq!(t.focused(), Some(open));
    t.key(named(Enter), &mut clip);
    assert!(events(&log).contains(&Action::Activate { double: false }));
    t.begin_edit(field, "Old".to_owned()).unwrap();
    t.key(text("Cafe\u{301}"), &mut clip);
    t.key(named(Enter), &mut clip);
    assert_eq!(t.focused(), Some(open));
    assert!(t.draft().is_none());
    t.key(
        Stroke {
            repeat: true,
            ..named(Enter)
        },
        &mut clip,
    );
    assert_eq!(
        events(&log)
            .iter()
            .filter(|a| matches!(a, Action::Activate { .. }))
            .count(),
        1
    );
    t.begin_edit(field, "Cafe\u{301}".to_owned()).unwrap();
    t.key(text("Lost"), &mut clip);
    t.key(named(Escape), &mut clip);
    assert!(t.draft().is_none());
    assert_eq!(t.focused(), Some(open));
    assert_eq!(
        events(&log)
            .into_iter()
            .filter(|a| matches!(a, Action::Submit(_) | Action::Cancel))
            .collect::<Vec<_>>(),
        [Action::Submit("Cafe\u{301}".to_owned()), Action::Cancel]
    );
    t.key(stroke(Key::Named(Tab), Mods::SHIFT), &mut clip);
    assert_eq!(t.focused(), Some(field));
    t.key(named(Tab), &mut clip);
    assert_eq!(t.focused(), Some(open));
}

#[test]
fn preedit_suppresses_keys_and_empty_preedit_does_not_submit() {
    let (mut t, open, field, log) = form();
    let mut clip = Clip::default();
    let save = ctrl("s");
    t.shortcut(open, save.key.clone(), save.modifiers).unwrap();
    assert!(t.shortcut(open, save.key.clone(), save.modifiers).is_err());
    t.focus(Some(open)).unwrap();
    t.begin_edit(field, "Old".into()).unwrap();
    t.set_ime_area(Pixels {
        min: [8, 20],
        max: [9, 36],
    });
    assert_eq!(t.ime_area().unwrap().min, [8, 20]);
    for ev in [Ime::Enabled, Ime::Preedit("拼".into(), Some((1, 1)))] {
        assert!(t.ime(ev));
    }
    assert_eq!(t.draft().unwrap().preedit(), Some(("拼", None)));
    for k in [
        save.clone(),
        named(Enter),
        named(Tab),
        named(Escape),
        text("x"),
    ] {
        assert!(t.key(k, &mut clip));
    }
    t.ime(Ime::Preedit(String::new(), None));
    t.key(named(Enter), &mut clip);
    assert_eq!(t.draft().unwrap().text(), "Old");
    t.ime(Ime::Commit("拼音".into()));
    t.ime(Ime::Disabled);
    assert_eq!(t.draft().unwrap().text(), "拼音");
    assert!(t.key(save.clone(), &mut clip));
    assert!(t.key(named(Enter), &mut clip));
    assert_eq!(t.focused(), Some(open));
    assert!(!t.ime(Ime::Commit("late".into())));
    assert_eq!(
        events(&log)
            .iter()
            .filter(|a| matches!(a, Action::Submit(_)))
            .count(),
        1
    );
    assert!(events(&log).contains(&Action::Submit("拼音".into())));
    assert!(!events(&log)
        .iter()
        .any(|a| matches!(a, Action::Activate { .. })));
    t.key(save.clone(), &mut clip);
    t.key(
        Stroke {
            repeat: true,
            ..save
        },
        &mut clip,
    );
    assert_eq!(
        events(&log)
            .iter()
            .filter(|a| matches!(a, Action::Activate { .. }))
            .count(),
        1
    );
}

#[test]
fn clipboard_success_and_failure_keep_selection_on_grapheme_boundaries() {
    let (mut t, _, field, log) = form();
    let mut clip = Clip::default();
    let source = "e\u{301}中";
    t.begin_edit(field, source.into()).unwrap();
    assert!(t.select_text(1, 2).is_err());
    t.key(named(NamedKey::Home), &mut clip);
    assert_eq!(t.draft().unwrap().selection(), 0..0);
    t.key(named(NamedKey::ArrowRight), &mut clip);
    assert_eq!(t.draft().unwrap().selection(), 3..3);
    t.key(named(NamedKey::ArrowLeft), &mut clip);
    assert_eq!(t.draft().unwrap().selection(), 0..0);
    t.key(ctrl("a"), &mut clip);
    t.key(ctrl("c"), &mut clip);
    assert_eq!(clip.0, source);
    t.key(named(NamedKey::Home), &mut clip);
    t.key(
        stroke(Key::Named(NamedKey::ArrowRight), Mods::SHIFT),
        &mut clip,
    );
    assert_eq!(t.draft().unwrap().selection(), 0..3);
    clip.1 = true;
    for key in [ctrl("x"), ctrl("v")] {
        t.key(key, &mut clip);
        assert_eq!(t.draft().unwrap().text(), source);
        assert_eq!(t.draft().unwrap().selection(), 0..3);
    }
    clip.1 = false;
    clip.0 = "A\nB".into();
    t.key(ctrl("v"), &mut clip);
    assert_eq!(t.draft().unwrap().text(), source);
    assert_eq!(
        events(&log)
            .iter()
            .filter(|a| matches!(a, Action::ClipboardError(_)))
            .count(),
        3
    );
    t.key(ctrl("x"), &mut clip);
    assert_eq!(clip.0, "e\u{301}");
    assert_eq!(t.draft().unwrap().text(), "中");
    t.key(ctrl("v"), &mut clip);
    assert_eq!(t.draft().unwrap().text(), source);
    t.key(named(NamedKey::Backspace), &mut clip);
    assert_eq!(t.draft().unwrap().text(), "中");
    t.key(named(NamedKey::Delete), &mut clip);
    assert!(t.draft().unwrap().text().is_empty());
}

#[test]
fn disabled_destroyed_and_recycled_widgets_cannot_inherit_capture_commands_or_drafts() {
    let (mut t, open, field, log) = form();
    let mut clip = Clip::default();
    let key = ctrl("s");
    t.shortcut(open, key.key.clone(), key.modifiers).unwrap();
    t.press(Left, [10., 8.]);
    t.invoke(open, "set_enabled", &[xgc_reflect::Value::Bool(false)])
        .unwrap();
    assert_eq!(t.captured(), None);
    assert_eq!(t.focused(), None);
    t.destroy(open).unwrap();
    let root = t.root();
    let replacement = row(&mut t, root, "Replace");
    watch(&mut t, replacement, &log);
    layout(&mut t);
    t.finish_input_batch(None);
    assert!(!t.key(key, &mut clip));
    t.begin_edit(field, "Change".into()).unwrap();
    t.ime(Ime::Enabled);
    t.ime(Ime::Preedit("中".into(), None));
    t.destroy(field).unwrap();
    let new = row(&mut t, root, "");
    assert_ne!(new, field);
    t.bind(new, binding(Role::Text)).unwrap();
    layout(&mut t);
    assert!(t.focused().is_none() && t.draft().is_none());
    t.begin_edit(new, "Keep".into()).unwrap();
    t.ime(Ime::Commit("late".into()));
    assert_eq!(t.draft().unwrap().text(), "Keep");
    t.press(Left, [7., 5.]);
    t.destroy(replacement).unwrap();
    assert!(t.captured().is_none());
    t.release(Left, [7., 5.], 1., None);
    assert!(!events(&log)
        .iter()
        .any(|a| matches!(a, Action::Activate { .. } | Action::Submit(_))));
}

//! 用公共入口检查树与场景共享的编辑流程。
use xgc_editor::{properties::inspector::Inspector, EditorState};
use xgc_reflect::Component;
use xgc_ui::{
    input::{DesktopClipboard, Key, NamedKey, Stroke},
    layout::{Flow, LayoutSpec, Theme},
    Button, Container, TextBox, WidgetId, WidgetTree,
};
use xgc_world::Name;

fn arrange(t: &mut WidgetTree) {
    t.layout([980, 760], 1., Theme::default(), &mut |s, p| {
        [s.len() as f64 * p * 0.55, 18.]
    })
    .unwrap();
}
fn setup() -> (WidgetTree, WidgetId, WidgetId) {
    let mut t = WidgetTree::new();
    let root = t.root();
    t.set_layout(
        root,
        LayoutSpec {
            flow: Flow::Row,
            ..Default::default()
        },
    )
    .unwrap();
    let canvas = t.mount(root, Container::default()).unwrap();
    let button = t.mount(canvas, Button::new("Open")).unwrap();
    let panel = t.mount(root, Container::default()).unwrap();
    arrange(&mut t);
    (t, button, panel)
}

fn send(t: &mut WidgetTree, key: Key, text: Option<String>) {
    assert!(t.key(
        Stroke {
            key,
            text,
            pressed: true,
            repeat: false,
            modifiers: Default::default()
        },
        &mut DesktopClipboard::default()
    ));
}
fn enter(t: &mut WidgetTree, id: WidgetId, s: &str, finish: NamedKey) {
    arrange(t);
    t.focus(Some(id)).unwrap();
    send(t, Key::Named(NamedKey::Enter), None);
    send(t, Key::Character(s.into()), Some(s.into()));
    send(t, Key::Named(finish), None);
}

#[test]
fn picked_button_has_read_only_bounds_and_cancel_does_not_change_the_label() {
    let (mut t, button, panel) = setup();
    let point = t.geometry(button).unwrap().visible.min;
    let mut ui = Inspector::pick(&mut t, panel, point).unwrap();
    assert_eq!(ui.name(), "button");
    assert_eq!(ui.ancestors().len(), 2);
    assert!(ui.editor("layout.width", 0).is_none());
    let field = ui.editor("button.label", 0).unwrap();
    assert!(t.get::<TextBox>(field).is_some());
    enter(&mut t, field, "Close", NamedKey::Escape);
    assert!(!ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Button>(button).unwrap().label, "Open");
    enter(&mut t, field, "Close", NamedKey::Enter);
    assert!(ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Button>(button).unwrap().label, "Close");
}

#[test]
fn same_string_editor_updates_a_component_through_history() {
    let (mut t, _, panel) = setup();
    let mut state = EditorState::demo();
    let camera = state
        .entities()
        .into_iter()
        .find(|r| r.name == "camera")
        .unwrap()
        .id;
    state.select(Some(camera));
    let before = state.world().world_data();
    let mut ui = Inspector::component(&mut t, panel, &state, Name::ID.0).unwrap();
    let field = ui.editor("value", 0).unwrap();
    assert!(t.get::<TextBox>(field).is_some());
    enter(&mut t, field, "镜头", NamedKey::Enter);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    assert_eq!(
        state
            .world()
            .get::<Name>(state.world().key(camera).unwrap())
            .unwrap()
            .value,
        "镜头"
    );
    assert!(state.undo().unwrap());
    assert_eq!(before, state.world().world_data());
}

use std::{collections::BTreeMap, sync::OnceLock};
use xgc_reflect::{reflect_methods, ReflectValue};
use xgc_ui::{Choice, Control, ControlType, NumberBox, Toggle};
use xgc_world::{Animator, GlobalTransform, MeshRenderer, Transform};

#[derive(Default, ReflectValue)]
struct Style {
    #[field(group="Fill",range=(0.,1.),step=0.05)]
    opacity: f32,
}
#[derive(Default, ReflectValue)]
struct Card {
    styles: Vec<Style>,
    labels: BTreeMap<String, String>,
    serial: i64,
    #[field(read_only)]
    locked: Style,
}
#[reflect_methods]
impl Card {
    #[xgc_function(editor)]
    fn apply(&mut self, style: Style) {
        self.styles[0] = style;
    }
    #[xgc_function(script)]
    fn hide(&mut self) {
        self.styles[0].opacity = 0.;
    }
}
impl Control for Card {
    fn control_type() -> &'static ControlType<Self> {
        static TYPE: OnceLock<ControlType<Card>> = OnceLock::new();
        TYPE.get_or_init(|| ControlType::register("card", Self::reflected_methods()).unwrap())
    }
}
fn press(t: &mut WidgetTree, id: WidgetId, k: NamedKey) {
    arrange(t);
    t.focus(Some(id)).unwrap();
    send(t, Key::Named(k), None);
}

#[test]
fn nested_paths_use_the_declared_group_bounds_and_exact_integers() {
    let (mut t, _, panel) = setup();
    let key = "a.]\"\\字";
    let id = t
        .mount(
            t.root(),
            Card {
                styles: vec![Style { opacity: 0.6 }],
                labels: BTreeMap::from([(key.into(), "Hello".into())]),
                serial: 9_007_199_254_740_992,
                ..Default::default()
            },
        )
        .unwrap();
    let mut ui = Inspector::control(&mut t, panel, id).unwrap();
    assert!(ui.editor("card.locked.opacity", 0).is_none());
    assert!(ui.command("hide").is_none());
    assert!(ui.argument("hide", "style.opacity", 0).is_none());
    let opacity = ui.editor("card.styles[0].opacity", 0).unwrap();
    let field = t.get::<NumberBox>(opacity).unwrap();
    assert_eq!((field.min, field.max, field.step), (0., 1., 0.05));
    let mut stack = vec![ui.root()];
    let mut groups = Vec::new();
    while let Some(id) = stack.pop() {
        if let Some(row) = t.get::<xgc_ui::TreeRow>(id) {
            groups.push(row.label.clone())
        }
        stack.extend(t.children(id).unwrap());
    }
    assert!(groups.iter().any(|name| name == "Fill"));
    press(&mut t, opacity, NamedKey::ArrowUp);
    assert!(ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Card>(id).unwrap().styles[0].opacity, 0.65);
    let serial = ui.editor("card.serial", 0).unwrap();
    press(&mut t, serial, NamedKey::ArrowUp);
    ui.sync(&mut t, None).unwrap();
    assert_eq!(t.get::<Card>(id).unwrap().serial, 9_007_199_254_740_993);
    let field = ui
        .editor(
            &format!("card.labels{}", xgc_reflect::FieldPath::key_segment(key)),
            0,
        )
        .unwrap();
    enter(&mut t, field, "新标题", NamedKey::Enter);
    ui.sync(&mut t, None).unwrap();
    assert_eq!(t.get::<Card>(id).unwrap().labels[key], "新标题");
    let param = ui.argument("apply", "style.opacity", 0).unwrap();
    enter(&mut t, param, "0.8", NamedKey::Enter);
    assert!(!ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Card>(id).unwrap().styles[0].opacity, 0.65);
    press(&mut t, ui.command("apply").unwrap(), NamedKey::Enter);
    assert!(ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Card>(id).unwrap().styles[0].opacity, 0.8);
}

#[test]
fn same_slot_reuse_and_changed_values_reject_pending_writes() {
    for replace in [false, true] {
        let (mut t, button, panel) = setup();
        let mut inspector = Inspector::control(&mut t, panel, button).unwrap();
        enter(
            &mut t,
            inspector.editor("button.label", 0).unwrap(),
            "Stale",
            NamedKey::Enter,
        );
        let current = if replace {
            let parent = t.parent(button).unwrap().unwrap();
            t.destroy(button).unwrap();
            t.mount(parent, Button::new("Current")).unwrap()
        } else {
            t.write(
                button,
                &xgc_reflect::FieldPath::parse("button.label").unwrap(),
                xgc_reflect::Value::String("Current".into()),
            )
            .unwrap();
            button
        };
        assert!(inspector.sync(&mut t, None).is_err());
        assert_eq!(t.get::<Button>(current).unwrap().label, "Current");
    }
}

#[test]
fn switch_methods_and_arguments_are_distinct_from_target_changes() {
    let (mut t, button, panel) = setup();
    let mut ui = Inspector::control(&mut t, panel, button).unwrap();
    let enabled = ui.editor("button.enabled", 0).unwrap();
    assert!(t.get::<Toggle>(enabled).unwrap().checked);
    press(&mut t, enabled, NamedKey::Space);
    assert!(ui.sync(&mut t, None).unwrap());
    assert!(!t.get::<Button>(button).unwrap().enabled);
    let arg = ui.argument("set_enabled", "enabled", 0).unwrap();
    press(&mut t, arg, NamedKey::Space);
    assert!(!ui.sync(&mut t, None).unwrap());
    assert!(!t.get::<Button>(button).unwrap().enabled);
    press(&mut t, ui.command("set_enabled").unwrap(), NamedKey::Enter);
    assert!(ui.sync(&mut t, None).unwrap());
    assert!(t.get::<Button>(button).unwrap().enabled);
}

#[test]
fn event_path_uses_one_transaction_and_rejects_an_old_context() {
    let (mut t, _, panel) = setup();
    let (mut state, id) = super::seeded_animator();
    let before = state.world().world_data();
    let mut ui = Inspector::component(&mut t, panel, &state, Animator::ID.0).unwrap();
    let field = ui.editor("events[0].time", 0).unwrap();
    enter(&mut t, field, "0.8", NamedKey::Enter);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    assert_eq!(super::events(&state, id)[0].time, 0.8);
    enter(&mut t, field, "0.9", NamedKey::Enter);
    state.undo().unwrap();
    assert!(ui.sync(&mut t, Some(&mut state)).is_err());
    assert_eq!(before, state.world().world_data());
    assert!(state.can_redo());
}

#[test]
fn vector_method_and_derived_properties_follow_scene_access() {
    let (mut t, _, panel) = setup();
    let mut state = EditorState::demo();
    let camera = state
        .entities()
        .into_iter()
        .find(|r| r.name == "camera")
        .unwrap()
        .id;
    state.select(Some(camera));
    let read = Inspector::component(&mut t, panel, &state, GlobalTransform::ID.0).unwrap();
    assert!(read.editor("position", 0).is_none());
    read.remove(&mut t).unwrap();
    let before = state.world().world_data();
    let mut ui = Inspector::component(&mut t, panel, &state, Transform::ID.0).unwrap();
    let x = ui.argument("translate", "delta", 0).unwrap();
    enter(&mut t, x, "2.5", NamedKey::Enter);
    assert!(!ui.sync(&mut t, Some(&mut state)).unwrap());
    assert_eq!(before, state.world().world_data());
    press(&mut t, ui.command("translate").unwrap(), NamedKey::Enter);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    let key = state.world().key(camera).unwrap();
    assert_eq!(
        state.world().get::<Transform>(key).unwrap().position,
        [2.5, 0., 5.]
    );
    assert_eq!(
        state.world().get::<GlobalTransform>(key).unwrap().position,
        [2.5, 0., 5.]
    );
    assert!(state.undo().unwrap());
    assert_eq!(before, state.world().world_data());
}

#[test]
fn model_editor_exposes_only_typed_choices_and_preserves_undo() {
    let (mut t, _, panel) = setup();
    let mut state = EditorState::demo();
    let mesh = state
        .entities()
        .into_iter()
        .find(|r| r.name != "camera")
        .unwrap()
        .id;
    state.select(Some(mesh));
    let before = state.world().world_data();
    let mut ui = Inspector::component(&mut t, panel, &state, MeshRenderer::ID.0).unwrap();
    let field = ui.editor("model", 0).unwrap();
    let options = &t.get::<Choice>(field).unwrap().items;
    assert!(options.len() > 1 && options.iter().all(|s| s.starts_with("builtin://")));
    let next = options[1].clone();
    press(&mut t, field, NamedKey::Enter);
    send(&mut t, Key::Named(NamedKey::ArrowDown), None);
    send(&mut t, Key::Named(NamedKey::Enter), None);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    let key = state.world().key(mesh).unwrap();
    assert_eq!(state.world().get::<MeshRenderer>(key).unwrap().model, next);
    assert!(state.undo().unwrap());
    assert_eq!(before, state.world().world_data());
}

#[test]
fn multiline_author_text_can_be_inspected_cancelled_and_changed_losslessly() {
    let (mut t, button, panel) = setup();
    let initial = "甲\n乙\t\\";
    t.write(
        button,
        &xgc_reflect::FieldPath::parse("button.label").unwrap(),
        xgc_reflect::Value::String(initial.into()),
    )
    .unwrap();
    let mut ui = Inspector::control(&mut t, panel, button).unwrap();
    let field = ui.editor("button.label", 0).unwrap();
    assert_eq!(t.get::<TextBox>(field).unwrap().value, r#""甲\n乙\t\\""#);
    enter(&mut t, field, "Cancelled", NamedKey::Escape);
    assert!(!ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Button>(button).unwrap().label, initial);
    enter(&mut t, field, r#""丙\n丁""#, NamedKey::Enter);
    assert!(ui.sync(&mut t, None).unwrap());
    assert_eq!(t.get::<Button>(button).unwrap().label, "丙\n丁");
}

#[test]
fn inspector_travels_with_its_control_and_keeps_editing_the_same_instance() {
    let mut t = WidgetTree::new();
    let top = t.root();
    let body = t.mount(top, Container::default()).unwrap();
    let button = t.mount(body, Button::new("Open")).unwrap();
    let host = t.mount(body, Container::default()).unwrap();
    let mut ui = Inspector::control(&mut t, host, button).unwrap();
    let field = ui.editor("button.label", 0).unwrap();
    arrange(&mut t);
    let mut to = WidgetTree::new();
    let destination = to.root();
    t.transfer_to(body, &mut to, destination).unwrap();
    arrange(&mut to);
    ui.sync(&mut to, None).unwrap();
    assert_eq!(ui.ancestors(), &[destination, body]);
    enter(&mut to, field, "Close", NamedKey::Enter);
    assert!(ui.sync(&mut to, None).unwrap());
    assert_eq!(to.get::<Button>(button).unwrap().label, "Close");
    assert!(t.get::<Button>(button).is_none());
}

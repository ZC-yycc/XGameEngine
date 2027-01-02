//! 通过正式的注册表、控件输入与撤销检查新类型和项目资源。
use super::*;
use crate::fixtures::{
    containers::{fixture, Containers, ESCAPED_KEY},
    resources::{material_project, BLUE, GROUND},
};
use xgc_reflect::Component;
use xgc_ui::{
    input::{DesktopClipboard, Key, NamedKey, Stroke},
    layout::Theme,
    Choice, NumberBox,
};
use xgc_world::Material;

fn setup(state: &EditorState, component: u32) -> (Tree, Inspector) {
    let mut t = Tree::new();
    let root = t.root();
    let ui = Inspector::component(&mut t, root, state, component).unwrap();
    (t, ui)
}
fn key(t: &mut Tree, k: NamedKey) {
    assert!(t.key(
        Stroke {
            key: Key::Named(k),
            text: None,
            modifiers: Default::default(),
            pressed: true,
            repeat: false
        },
        &mut DesktopClipboard::default()
    ));
}
fn focus(t: &mut Tree, id: Id) {
    t.layout([480, 860], 1., Theme::default(), &mut |s, _| {
        [s.len() as f64 * 8., 18.]
    })
    .unwrap();
    t.focus(Some(id)).unwrap();
}
fn choose(t: &mut Tree, id: Id, index: usize) {
    focus(t, id);
    key(t, NamedKey::Enter);
    key(t, NamedKey::Home);
    for _ in 0..index {
        key(t, NamedKey::ArrowDown)
    }
    key(t, NamedKey::Enter);
}

#[test]
fn play_transform_updates_the_same_read_only_label_after_a_step() {
    use xgc_ui::Label;
    use xgc_world::{Transform, Velocity, World};

    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Velocity {
            linear: [60., 0., 0.],
        },
    ));
    let id = world.entity(key).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(id));
    state.play(Default::default()).unwrap();
    state.pause();
    let (mut t, mut ui) = setup(&state, Transform::ID.0);
    assert!(ui.editor("position", 0).is_none());
    let position = *ui
        .form
        .looks
        .keys()
        .find(|&&key| {
            t.get::<Label>(key)
                .is_some_and(|l| l.text == "Position (m)    [0, 0, 0]")
        })
        .unwrap();
    state.step().unwrap().unwrap();
    assert_eq!(state.entity_position(id).unwrap()[0], 1.);
    ui.refresh_play_transform(&mut t, &state).unwrap();
    assert_eq!(
        t.get::<Label>(position).unwrap().text,
        "Position (m)    [1, 0, 0]"
    );
    assert!(ui.editor("position", 0).is_none());
    state.stop();
    assert_eq!(state.entity_position(id).unwrap()[0], 0.);
    assert!(ui.refresh_play_transform(&mut t, &state).is_err());
}

#[test]
fn registered_component_gets_map_and_enum_editors_without_a_panel_branch() {
    let (mut state, id) = fixture();
    let before = state.world().world_data();
    let (mut t, mut ui) = setup(&state, Containers::ID.0);
    let path = format!("entries{}.weight", FieldPath::key_segment(ESCAPED_KEY));
    let weight = ui.editor(&path, 0).unwrap();
    assert_eq!(t.get::<NumberBox>(weight).unwrap().value, 4.55);
    focus(&mut t, weight);
    key(&mut t, NamedKey::ArrowUp);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    assert_eq!(
        state.world().get_field(id, Containers::ID, &path),
        Some(Value::F64(4.56))
    );
    assert!(ui.editor("mode.Tuned.threshold", 0).is_none());
    choose(&mut t, ui.editor("mode", 0).unwrap(), 1);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    let threshold = ui.editor("mode.Tuned.threshold", 0).unwrap();
    assert_eq!(t.get::<NumberBox>(threshold).unwrap().value, 0.75);
    assert!(state.undo().unwrap());
    assert!(state.undo().unwrap());
    assert_eq!(before, state.world().world_data());
}

#[test]
fn resource_slot_checks_kind_and_identity_at_submission() {
    for swap in [false, true] {
        let tmp = material_project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        state.select(Some(GROUND));
        let before = state.world().world_data();
        let (mut t, mut ui) = setup(&state, Material::ID.0);
        let asset = ui.editor("asset", 0).unwrap();
        let items = &t.get::<Choice>(asset).unwrap().items;
        assert!(!items.iter().any(|s| s.ends_with(".lua")));
        let index = items
            .iter()
            .position(|p| p.ends_with("BlueGloss.mat"))
            .unwrap();
        assert_ne!(index, 0);
        choose(&mut t, asset, index);
        if swap {
            std::fs::copy(
                tmp.0.join("Resources/Concrete.mat.meta"),
                tmp.0.join("Resources/BlueGloss.mat.meta"),
            )
            .unwrap();
            assert!(ui.sync(&mut t, Some(&mut state)).is_err());
        } else {
            assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
            assert_eq!(
                state.world().get_field(GROUND, Material::ID, "asset"),
                Some(Value::String(BLUE.into()))
            );
            assert!(state.undo().unwrap());
        }
        assert_eq!(before, state.world().world_data());
    }
}

#[cfg(windows)]
#[test]
fn external_metadata_selects_speed_step_and_does_not_grant_method_access() {
    use crate::{
        fixtures::{
            plugins::{plugin_sources, write_project, SPINNER},
            project::INSTANCE_ID,
        },
        scratch::Scratch,
    };
    let tmp = Scratch::new();
    write_project(&tmp.0);
    let files = plugin_sources(&tmp.0);
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(INSTANCE_ID));
    let before = state.world().world_data();
    let (mut t, mut ui) = setup(&state, SPINNER.0);
    let speed = ui.editor("speed", 0).unwrap();
    let n = t.get::<NumberBox>(speed).unwrap();
    assert_eq!((n.min, n.max, n.step, n.value), (-720., 720., 5., 75.));
    assert!(ui.command("rotation_step").is_none());
    focus(&mut t, speed);
    key(&mut t, NamedKey::ArrowDown);
    assert!(ui.sync(&mut t, Some(&mut state)).unwrap());
    assert_eq!(
        state.world().get_field(INSTANCE_ID, SPINNER, "speed"),
        Some(Value::F64(70.))
    );
    assert!(state.undo().unwrap());
    assert_eq!(before, state.world().world_data());
    assert_eq!(files, plugin_sources(&tmp.0));
}

#[test]
fn escape_clears_rejected_number_feedback_without_writing() {
    let tmp = material_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(GROUND));
    let before = state.world().world_data();
    let (mut t, mut ui) = setup(&state, Material::ID.0);
    focus(&mut t, ui.editor("roughness", 0).unwrap());
    key(&mut t, NamedKey::Enter);
    assert!(t.key(
        Stroke {
            key: Key::Character("8".into()),
            text: Some("8".into()),
            modifiers: Default::default(),
            pressed: true,
            repeat: false
        },
        &mut DesktopClipboard::default()
    ));
    key(&mut t, NamedKey::Enter);
    assert!(!ui.sync(&mut t, Some(&mut state)).unwrap());
    let label = ui.form.status;
    assert!(!t.get::<xgc_ui::Label>(label).unwrap().text.is_empty());
    key(&mut t, NamedKey::Escape);
    assert!(!ui.sync(&mut t, Some(&mut state)).unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(t.get::<xgc_ui::Label>(label).unwrap().text.is_empty());
}

//! 预制体资源使用各自的来源原文，选择器换资源和按来源还原不可互相替代。
use super::super::apply::pillar;
use super::{click, egui, id, text, visible_text, EditorState, HierarchyUi};
use crate::resource_ops::Binding;
use std::{fs, path::Path};
use xgc_world::{Component, MeshRenderer, Value};

const FILE: &str = "Prefabs/Pillar.prefab.json";
const CUBE: &str = "builtin://cube";
const BALL: &str = "builtin://sphere";

fn models(root: &Path, first: &str, second: &str) {
    let file = root.join(FILE);
    let mut world = xgc_store::load_prefab(&file).unwrap().into_flat().unwrap();
    for (row, reference) in world.entities[1..].iter_mut().zip([first, second]) {
        let model = row
            .components
            .iter_mut()
            .find(|c| c.component == MeshRenderer::ID)
            .unwrap();
        let (_, value) = model
            .fields
            .iter_mut()
            .find(|(name, _)| name == "model")
            .unwrap();
        *value = Value::String(reference.into());
    }
    xgc_store::save_prefab(&file, &xgc_store::PrefabDefinition::Flat { world }).unwrap();
}

fn select(ui: &mut HierarchyUi<'_>, query: &str, label: &str) {
    ui.app.state.select_many(vec![id(23), id(24)]);
    click(ui, "Search common properties");
    ui.frame(vec![egui::Event::Text(query.into())]);
    click(ui, label);
    click(ui, "Compare Prefabs");
}

#[test]
fn prefab_slot_models_follow_each_source_and_survive_save_undo_redo() {
    let (tmp, mut ui) = pillar();
    models(&tmp.0, CUBE, BALL);
    let bytes = fs::read(tmp.0.join(FILE)).unwrap();
    let before = ui.app.state.world().world_data();
    select(&mut ui, "render.mesh", "Model");
    text(&ui.frame(vec![]), "2 of 2 differ");
    click(&mut ui, "Back");
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Compare Prefabs");
    click(&mut ui, "Revert Field");
    let check = |state: &EditorState| {
        for (n, path) in [(23, CUBE), (24, BALL)] {
            assert_eq!(Binding::Model.current(state, id(n)), Some(path));
        }
    };
    check(&ui.app.state);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    check(&EditorState::open(&tmp.0).unwrap());
    assert_eq!(fs::read(tmp.0.join(FILE)).unwrap(), bytes);
}

#[test]
fn prefab_slot_unknown_model_never_partially_restores() {
    let (tmp, mut ui) = pillar();
    models(&tmp.0, CUBE, "builtin://does-not-exist");
    let before = ui.app.state.world().world_data();
    select(&mut ui, "render.mesh", "Model");
    let view = ui.frame(vec![]);
    text(&view, "Refresh Sources");
    assert!(visible_text(&view, "Revert Field").is_none());
    assert!(!ui.app.state.can_undo());
    models(&tmp.0, CUBE, BALL);
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    assert_eq!(Binding::Model.current(&ui.app.state, id(24)), Some(BALL));
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn prefab_slot_single_invalid_model_is_not_an_escape_hatch() {
    let (tmp, mut ui) = pillar();
    models(&tmp.0, "builtin://does-not-exist", BALL);
    let before = ui.app.state.world().world_data();
    assert!(ui
        .app
        .state
        .revert_prefab_field(id(23), MeshRenderer::ID.0, "model")
        .is_err());
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
}

pub(super) fn components<T: Component>(root: &Path, rows: [T; 2]) {
    let file = root.join(FILE);
    let mut world = xgc_store::load_prefab(&file).unwrap().into_flat().unwrap();
    for (row, c) in world.entities[1..].iter_mut().zip(rows) {
        row.components.retain(|v| v.component != T::ID);
        row.components
            .push(xgc_world::ComponentData::from_component(&c));
    }
    xgc_store::save_prefab(&file, &xgc_store::PrefabDefinition::Flat { world }).unwrap();
}

pub(super) fn fixture<T: Component>(
    local: [T; 2],
    source: [T; 2],
) -> (crate::scratch::Scratch, HierarchyUi<'static>) {
    let (tmp, mut ui) = pillar();
    components(&tmp.0, local);
    ui.app.state.revert_selected_prefab().unwrap();
    ui.app.state.save().unwrap();
    components(&tmp.0, source);
    let state = EditorState::open(&tmp.0).unwrap();
    (tmp, HierarchyUi::with_state(state, 1280))
}

#[test]
fn prefab_slot_clip_restores_duration_and_neutral_pose_without_copying_playback() {
    use xgc_world::Animator;
    let local = Animator {
        time: 0.3,
        duration: 0.5,
        base_position: [1.; 3],
        base_scale: [2.; 3],
        ..Default::default()
    };
    let clip = Animator {
        transform_clip: "Lift.anim.ron".into(),
        ..Default::default()
    };
    let (tmp, mut ui) = fixture([local.clone(), local], [clip.clone(), clip]);
    fs::write(tmp.0.join("Lift.anim.ron"),r#"(name:"Lift",duration:1.0,translation:[(time:0.0,value:(0.0,0.0,0.0)),(time:1.0,value:(0.0,4.0,0.0))])"#).unwrap();
    let before = ui.app.state.world().world_data();
    select(&mut ui, "transform_clip", "Clip");
    click(&mut ui, "Revert Field");
    let world = ui.app.state.world();
    for n in [23, 24] {
        let a = world.get::<Animator>(world.key(id(n)).unwrap()).unwrap();
        assert_eq!(a.transform_clip, "Lift.anim.ron");
        assert_eq!(
            (a.time, a.duration, a.base_position, a.base_scale),
            (0., 1., [0.; 3], [1.; 3])
        );
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn prefab_slot_script_one_mount_preserves_neighbors_repeats_and_checks_order() {
    use xgc_world::Script;
    let list = |names: &[&str]| Script {
        paths: names.iter().map(|n| format!("{n}.lua")).collect(),
    };
    let (tmp, mut ui) = fixture(
        [list(&["a", "a", "c"]), list(&["b", "c"])],
        [list(&["b", "d"]), list(&["a", "d", "b"])],
    );
    for name in ["a", "b", "c", "d"] {
        fs::write(tmp.0.join(format!("{name}.lua")), "return {}").unwrap();
    }
    let before = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![id(23), id(24)]);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("paths".into())]);
    click(&mut ui, "Scripts");
    click(&mut ui, "Compare Script 2");
    text(&ui.frame(vec![]), "2 of 2 differ");
    components(&tmp.0, [list(&["a", "d"]), list(&["a", "d", "b"])]);
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    fs::write(tmp.0.join("d.lua"), "local =").unwrap();
    click(&mut ui, "Refresh Sources");
    assert!(visible_text(&ui.frame(vec![]), "Revert Field").is_none());
    fs::write(tmp.0.join("d.lua"), "return {}").unwrap();
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    let world = ui.app.state.world();
    let mounts = |n| {
        &world
            .get::<Script>(world.key(id(n)).unwrap())
            .unwrap()
            .paths
    };
    assert_eq!(*mounts(23), ["a.lua", "d.lua", "c.lua"]);
    assert_eq!(*mounts(24), ["b.lua", "d.lua"]);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

pub(super) fn copy_sample(root: &Path, path: &str) {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    for ext in ["", ".meta"] {
        let file = format!("{path}{ext}");
        let dest = root.join(&file);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(sample.join(file), dest).unwrap();
    }
}

#[test]
fn prefab_slot_material_same_guid_changed_content_and_duplicate_guid_block_the_group() {
    use xgc_world::Material;
    const BLUE: &str = "guid://17e23593a51c476c2f1047b0ca0c4389";
    const MAT: &str = "Resources/Materials/BlueGloss.mat";
    let old = Material {
        base_color: [0.25; 4],
        metallic_override: true,
        ..Default::default()
    };
    let blue = Material {
        asset: BLUE.into(),
        ..Default::default()
    };
    let (tmp, mut ui) = fixture([old.clone(), old.clone()], [blue.clone(), blue]);
    copy_sample(&tmp.0, MAT);
    let file = tmp.0.join(MAT);
    let meta = file.with_extension("mat.meta");
    let before = ui.app.state.world().world_data();
    select(&mut ui, "asset", "Material");
    text(&ui.frame(vec![]), "2 of 2 differ");
    fs::write(&file, "(metallic: 0.9,roughness: 0.75)").unwrap();
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    click(&mut ui, "Refresh Sources");
    let duplicate = tmp.0.join("BlueGloss.mat");
    fs::copy(&file, &duplicate).unwrap();
    fs::copy(&meta, duplicate.with_extension("mat.meta")).unwrap();
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    fs::remove_file(duplicate.with_extension("mat.meta")).unwrap();
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    let world = ui.app.state.world();
    let expected = Material {
        asset: BLUE.into(),
        ..old
    };
    for n in [23, 24] {
        assert_eq!(
            world.get::<Material>(world.key(id(n)).unwrap()),
            Some(&expected)
        );
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn prefab_slot_audio_clears_and_restores_independently_after_repair() {
    use xgc_world::AudioSource;
    const BEEP: &str = "guid://9b1f53440712e1c691708b1f952e9208";
    const WAV: &str = "Resources/Audio/Beep.wav";
    let sound = AudioSource {
        clip: BEEP.into(),
        ..Default::default()
    };
    let (tmp, mut ui) = fixture(
        [sound.clone(), AudioSource::default()],
        [AudioSource::default(), sound],
    );
    copy_sample(&tmp.0, WAV);
    let before = ui.app.state.world().world_data();
    select(&mut ui, "clip", "Audio clip");
    text(&ui.frame(vec![]), "2 of 2 differ");
    fs::write(tmp.0.join(WAV), b"not audio").unwrap();
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    copy_sample(&tmp.0, WAV);
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    assert_eq!(Binding::Audio.current(&ui.app.state, id(23)), Some(""));
    assert_eq!(Binding::Audio.current(&ui.app.state, id(24)), Some(BEEP));
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
#[ignore = "实际 GPU 与只读 XGame，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn prefab_slot_source_model_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| out.join(format!("slot-{tag}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let original = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        app.content_open = Some(false);
        let ids = [id(22), id(23), id(24)];
        app.state
            .bind_resources(Binding::Model, &ids, Some((BALL, BALL, None)))
            .unwrap();
        app.state.select_many(ids.to_vec());
        let before = app.state.world().world_data();
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(&mut app, vec![egui::Event::Text("model".into())], None);
        press(w, &mut frame, &mut app, "Model", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Compare Prefabs",
            Some(&shot("actions")),
        );
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("review"))).0;
        text(&screen, "3 of 3 differ");
        assert!(text(&screen, "Revert Field").y < h as f32 - 28.);
        press(w, &mut frame, &mut app, "Revert Field", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("restored")));
        assert_eq!(app.state.group(), ids);
        for entity in ids {
            assert_eq!(
                Binding::Model.current(&app.state, entity),
                Some("guid://43b41a2008432f77ca7fbca93854f890")
            );
        }
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == before);
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == original && !app.state.is_dirty());
    }
}

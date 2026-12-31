//! 用临时工程直接驱动资源选择、刷新、绑定与历史，测试不创建窗口或运行脚本。
use super::{
    selection::{FieldTarget, Selection, Target},
    *,
};
use crate::fixtures::{model_project, SPINNER};

fn index(state: &EditorState) -> (Library, Vec<AssetEntry>) {
    let files = state.browser_assets().files;
    let project = state.project.as_ref().unwrap();
    let library = Library::collect(project.root(), &files, &project.manifest().search_paths);
    (library, files)
}

#[test]
fn selection_rejects_reopened_scene_even_after_refresh() {
    let tmp = model_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(SPINNER));
    let (library, files) = index(&state);
    let mut picker = Selection::open(
        &state,
        &library,
        &files,
        Target::Bind(FieldTarget::capture(&state, Binding::Model, SPINNER)),
        Some("Resources/Box.glb".into()),
    );
    assert!(picker.blocked(&state).is_none() && picker.ready());
    state.open_scene("empty.json").unwrap();
    state.open_scene("showcase.json").unwrap();
    state.select(Some(SPINNER));
    picker.refresh(&state, &library, &files);
    let before = state.world().world_data();
    assert!(picker.blocked(&state).is_some());
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(picker.clear(&mut state).is_err());
    assert_eq!(before, state.world().world_data());
    assert!(!state.can_undo() && !state.is_dirty());
}

use super::selection::{Change, ReferenceClick};
use crate::fixtures::resources::{
    audio_project, material_project, script_project, BEEP, BLUE, END, GROUND, JUMP, NEW, OLD, SPIN,
    START,
};
use crate::{authoring::ObjectDraft, scratch::Scratch};

fn open(tmp: &Scratch, id: EntityId) -> EditorState {
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(id));
    state
}

fn select(state: &EditorState, slot: Binding, path: &str) -> (Selection, Library) {
    let (library, files) = index(state);
    let field = FieldTarget::capture(state, slot, state.inspected().unwrap());
    let selection = Selection::open(
        state,
        &library,
        &files,
        Target::Bind(field),
        Some(path.into()),
    );
    (selection, library)
}

fn mounts(state: &EditorState) -> &[String] {
    let world = state.world();
    &world
        .get::<Script>(world.key(SPINNER).unwrap())
        .unwrap()
        .paths
}

#[test]
fn material_search_cancel_pin_and_history_preserve_overrides() {
    let tmp = material_project();
    let mut state = open(&tmp, GROUND);
    let before = state.world().world_data();
    let file = tmp.0.join("Resources/BlueGloss.mat");
    let bytes = fs::read(&file).unwrap();
    let (mut picker, lib) = select(&state, Binding::Material, "Resources/BlueGloss.mat");
    picker.query = "  eGloS  ".into();
    assert_eq!(picker.paths(&lib), ["Resources/BlueGloss.mat"]);
    assert!(picker.ready());
    drop(picker);
    assert_eq!(before, state.world().world_data());
    assert!(!state.is_dirty() && !state.can_undo());
    let (picker, lib) = select(&state, Binding::Material, "Resources/BlueGloss.mat");
    state.select(None);
    assert!(picker.apply(&mut state, &lib).is_err());
    assert!(picker.clear(&mut state).is_err());
    state.select(Some(GROUND));
    state.toggle_inspector_pin();
    state.select(None);
    let mut expected = state.material(GROUND).unwrap().clone();
    expected.asset = BLUE.into();
    assert!(matches!(
        picker.apply(&mut state, &lib),
        Ok(Change::Bound(GROUND, Binding::Material))
    ));
    assert_eq!(*state.material(GROUND).unwrap(), expected);
    assert!(picker.clear(&mut state).is_err());
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(before, state.world().world_data());
    assert!(state.redo().unwrap());
    state.save().unwrap();
    assert_eq!(
        *EditorState::open(&tmp.0).unwrap().material(GROUND).unwrap(),
        expected
    );
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn browser_reindex_cannot_replace_identity_until_explicit_refresh() {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let path = "Resources/Box.glb";
    let (mut picker, _) = select(&state, Binding::Model, path);
    fs::remove_file(tmp.0.join("Resources/Box.glb.meta")).unwrap();
    let (current, files) = index(&state);
    assert_eq!(current.reference(path).unwrap(), path);
    assert!(picker.apply(&mut state, &current).is_err());
    assert!(!state.is_dirty() && !state.can_undo());
    picker.refresh(&state, &current, &files);
    picker.apply(&mut state, &current).unwrap();
    assert_eq!(Binding::Model.current(&state, SPINNER), Some(path));
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn model_creation_uses_the_previewed_identity_and_keeps_the_draft() {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let manifest = tmp.0.join("project.xgc");
    let bytes = fs::read(&manifest).unwrap();
    let (library, files) = index(&state);
    let mut picker = Selection::open(
        &state,
        &library,
        &files,
        Target::Create(ObjectDraft::begin(&state)),
        Some("Resources/Box.glb".into()),
    );
    let (name, hint) = picker.model_input().unwrap();
    assert_eq!(hint, "Box");
    *name = "橋 01".into();
    fs::remove_file(tmp.0.join("Resources/Box.glb.meta")).unwrap();
    let (current, files) = index(&state);
    assert!(picker.apply(&mut state, &current).is_err());
    assert_eq!(fs::read(&manifest).unwrap(), bytes);
    assert!(!state.can_undo());
    picker.refresh(&state, &current, &files);
    let Change::Created(id) = picker.apply(&mut state, &current).unwrap() else {
        panic!()
    };
    let w = state.world();
    assert_eq!(w.get::<Name>(w.key(id).unwrap()).unwrap().value, "橋 01");
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn drag_rejects_wrong_kind_or_invalid_mesh_and_keeps_redo() {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let (lib, _) = index(&state);
    let field = FieldTarget::capture(&state, Binding::Model, SPINNER);
    assert!(field
        .drop_file(&mut state, &lib, "Resources/bad.mat")
        .is_err());
    field
        .drop_file(&mut state, &lib, "Resources/Fox.gltf")
        .unwrap();
    assert_eq!(
        Binding::Model.current(&state, SPINNER),
        lib.reference("Resources/Fox.gltf").ok()
    );
    assert!(state.undo().unwrap() && !state.can_undo());
    let field = FieldTarget::capture(&state, Binding::Model, SPINNER);
    fs::write(tmp.0.join("Resources/Box.glb"), "invalid").unwrap();
    assert!(field
        .drop_file(&mut state, &lib, "Resources/Box.glb")
        .is_err());
    assert!(state.can_redo() && !state.can_undo());
}

#[test]
fn model_rechecks_buffer_texture_and_metadata_on_commit() {
    for filename in ["Fox.bin", "Texture.png", "Fox.gltf.meta"] {
        let tmp = model_project();
        let mut state = open(&tmp, SPINNER);
        let (picker, lib) = select(&state, Binding::Model, "Resources/Fox.gltf");
        assert!(picker.ready());
        let file = tmp.0.join("Resources").join(filename);
        fs::remove_file(&file).unwrap();
        assert!(picker.apply(&mut state, &lib).is_err(), "{filename}");
        assert!(!file.exists() && !state.can_undo() && !state.is_dirty());
    }
}

#[test]
fn material_rechecks_file_and_identity_before_edit() {
    for name in ["BlueGloss.mat", "BlueGloss.mat.meta"] {
        let tmp = material_project();
        let mut state = open(&tmp, GROUND);
        let (picker, lib) = select(&state, Binding::Material, "Resources/BlueGloss.mat");
        assert!(picker.ready());
        let before = state.world().world_data();
        fs::remove_file(tmp.0.join("Resources").join(name)).unwrap();
        assert!(picker.apply(&mut state, &lib).is_err());
        assert_eq!(before, state.world().world_data());
        assert!(!state.can_undo());
    }
}

#[test]
fn script_replace_remove_and_append_only_use_the_reviewed_mount() {
    let tmp = script_project(&[START, SPIN, END]);
    let mut state = open(&tmp, SPINNER);
    let slot = Binding::Script(Some(1));
    let (picker, lib) = select(&state, slot, "Scripts/Jumper.lua");
    picker.apply(&mut state, &lib).unwrap();
    assert_eq!(mounts(&state), [START, JUMP, END]);
    assert!(picker.clear(&mut state).is_err());
    assert!(state.undo().unwrap() && !state.can_undo());
    let (picker, _) = select(&state, slot, "Scripts/Spinner.lua");
    picker.clear(&mut state).unwrap();
    assert_eq!(mounts(&state), [START, END]);
    let (mut add, lib) = select(&state, Binding::Script(None), "Scripts/bad.lua");
    assert!(!add.ready());
    assert!(add.apply(&mut state, &lib).is_err());
    assert!(add.clear(&mut state).is_err());
    add.choose(&state, &lib, START.into());
    assert!(add.ready());
    add.apply(&mut state, &lib).unwrap();
    assert_eq!(mounts(&state), [START, END, START]);
    state.save().unwrap();
    assert_eq!(
        mounts(&EditorState::open(&tmp.0).unwrap()),
        [START, END, START]
    );
}

#[test]
fn script_rejects_changed_source_and_shifted_duplicate_mounts_after_refresh() {
    let tmp = script_project(&[SPIN, SPIN, END]);
    let mut state = open(&tmp, SPINNER);
    let (mut picker, lib) = select(&state, Binding::Script(Some(1)), START);
    let original = picker.report.rows(Some("Scripts/Spinner.lua"))[0].clone();
    fs::write(tmp.0.join(START), "return 1").unwrap();
    assert!(picker.apply(&mut state, &lib).is_err());
    assert!(!state.can_undo());
    let paths = [END, SPIN, SPIN].map(|s| Value::String(s.into()));
    state
        .edit_field(SPINNER, Script::ID.0, "paths", Value::List(paths.into()))
        .unwrap();
    assert!(original.validate(state.world()).is_err());
    let (_, files) = index(&state);
    picker.refresh(&state, &lib, &files);
    assert!(picker.apply(&mut state, &lib).is_err());
    assert!(picker.clear(&mut state).is_err());
    assert_eq!(mounts(&state), [END, SPIN, SPIN]);
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn audio_rebind_leaves_source_parameters_and_indirect_uses_intact() {
    let tmp = audio_project(BEEP);
    let mut state = open(&tmp, SPINNER);
    let source = |state: &EditorState| {
        let w = state.world();
        w.get::<AudioSource>(w.key(SPINNER).unwrap())
            .unwrap()
            .clone()
    };
    let mut expected = source(&state);
    let (mut picker, lib) = select(&state, Binding::Audio, NEW);
    assert_eq!(picker.report.rows(Some(OLD)).len(), 1);
    assert_eq!(picker.report.lua_rows(Some(OLD)), ["Scripts/fx.lua"]);
    picker.apply(&mut state, &lib).unwrap();
    expected.clip = NEW.into();
    assert_eq!(source(&state), expected);
    assert!(picker.stale(&state));
    picker.refresh(&state, &lib, &state.browser_assets().files);
    assert!(picker.report.rows(Some(OLD)).is_empty());
    assert_eq!(picker.report.lua_rows(Some(OLD)), ["Scripts/fx.lua"]);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(BEEP));
}

#[test]
fn audio_noop_keeps_short_path_and_rejects_replaced_samples() {
    let tmp = audio_project("Beep.wav");
    let mut state = open(&tmp, SPINNER);
    let (mut picker, lib) = select(&state, Binding::Audio, OLD);
    picker.apply(&mut state, &lib).unwrap();
    assert!(!state.can_undo());
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some("Beep.wav"));
    picker.choose(&state, &lib, NEW.into());
    xgc_sim::write_wav_mono(&tmp.0.join(NEW), 8000, &[0.; 8000]).unwrap();
    assert!(picker.apply(&mut state, &lib).is_err());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn browse_is_read_only_and_broken_audio_can_be_repaired_and_cleared() {
    let tmp = audio_project("gone.wav");
    let mut state = open(&tmp, SPINNER);
    let (library, files) = index(&state);
    let mut browse = Selection::open(
        &state,
        &library,
        &files,
        Target::References(Binding::Audio),
        Some(OLD.into()),
    );
    assert!(browse.apply(&mut state, &library).is_err());
    assert!(browse.clear(&mut state).is_err());
    browse.find_broken();
    let missing = browse.report.rows(browse.path());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].entity, SPINNER);
    assert!(!state.can_undo());
    let (picker, lib) = select(&state, Binding::Audio, OLD);
    picker.apply(&mut state, &lib).unwrap();
    let field = FieldTarget::capture(&state, Binding::Audio, SPINNER);
    field.clear(&mut state).unwrap();
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(""));
    assert!(state.undo().unwrap());
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(BEEP));
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn a_reference_click_pairs_only_on_the_same_live_field() {
    let tmp = audio_project(BEEP);
    let mut state = open(&tmp, SPINNER);
    let click = ReferenceClick::begin(&state, SPINNER, Binding::Audio, 3.);
    assert!(click.pairs(&state, SPINNER, Binding::Audio, 3.));
    assert!(!click.pairs(&state, SPINNER, Binding::Script(Some(0)), 2.));
    assert!(!click.pairs(&state, SPINNER, Binding::Audio, 3.1));
    state.select(None);
    assert!(!click.current(&state));
    let reopened = open(&tmp, SPINNER);
    assert!(!click.current(&reopened));
    assert!(!click.pairs(&reopened, SPINNER, Binding::Audio, 2.));
}

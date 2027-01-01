//! 用临时工程直接驱动资源选择、刷新、绑定与历史，仅分发顺序用例启动试玩。
mod create;
mod model;
mod mounts;
mod reader;
mod references;

use super::{
    selection::{FieldTarget, Picker, Target},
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
    let target = Target::Bind(FieldTarget::capture(&state, Binding::Model, SPINNER));
    let picker = Picker::open(
        &mut state,
        &library,
        &files,
        target,
        Some("Resources/Box.glb"),
    )
    .unwrap();
    let view = picker.selection(&state).unwrap();
    assert!(view.blocked(&state).is_none() && view.ready());
    state.open_scene("empty.json").unwrap();
    state.open_scene("showcase.json").unwrap();
    state.select(Some(SPINNER));
    assert!(picker.refresh(&mut state, &library, &files).is_err());
    let before = state.world().world_data();
    assert!(picker.selection(&state).is_err());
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
use crate::scratch::Scratch;

fn snapshot(root: &Path) -> BTreeMap<std::path::PathBuf, (std::time::SystemTime, Vec<u8>)> {
    xgc_asset::find_files(root, |_| true)
        .unwrap()
        .into_iter()
        .map(|p| {
            let date = fs::metadata(&p).unwrap().modified().unwrap();
            let bytes = fs::read(&p).unwrap();
            (p, (date, bytes))
        })
        .collect()
}

fn open(tmp: &Scratch, id: EntityId) -> EditorState {
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(id));
    state
}

fn select(state: &mut EditorState, slot: Binding, path: &str) -> (Picker, Library) {
    let (library, files) = index(state);
    let field = FieldTarget::capture(state, slot, state.inspected().unwrap());
    let selection = Picker::open(state, &library, &files, Target::Bind(field), Some(path)).unwrap();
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
    let (picker, lib) = select(&mut state, Binding::Material, "Resources/BlueGloss.mat");
    picker.search(&mut state, "  eGloS  ").unwrap();
    assert_eq!(
        picker.selection(&state).unwrap().paths(&lib),
        ["Resources/BlueGloss.mat"]
    );
    assert!(picker.selection(&state).unwrap().ready());
    picker.cancel(&mut state).unwrap();
    assert_eq!(before, state.world().world_data());
    assert!(!state.is_dirty() && !state.can_undo());
    let (picker, lib) = select(&mut state, Binding::Material, "Resources/BlueGloss.mat");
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
    let (picker, _) = select(&mut state, Binding::Model, path);
    fs::remove_file(tmp.0.join("Resources/Box.glb.meta")).unwrap();
    let (current, files) = index(&state);
    assert_eq!(current.reference(path).unwrap(), path);
    assert!(picker.apply(&mut state, &current).is_err());
    assert!(!state.is_dirty() && !state.can_undo());
    picker.refresh(&mut state, &current, &files).unwrap();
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
    let (library, _) = index(&state);
    let picker = Picker::model(&mut state, &library, Some("Resources/Box.glb")).unwrap();
    assert_eq!(
        picker.selection(&state).unwrap().model_input(),
        Some(("", "Box"))
    );
    picker.edit_name(&mut state, "橋 01").unwrap();
    fs::remove_file(tmp.0.join("Resources/Box.glb.meta")).unwrap();
    let (current, files) = index(&state);
    assert!(picker.apply(&mut state, &current).is_err());
    assert_eq!(fs::read(&manifest).unwrap(), bytes);
    assert!(!state.can_undo());
    picker.refresh(&mut state, &current, &files).unwrap();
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
        let (picker, lib) = select(&mut state, Binding::Model, "Resources/Fox.gltf");
        assert!(picker.selection(&state).unwrap().ready());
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
        let (picker, lib) = select(&mut state, Binding::Material, "Resources/BlueGloss.mat");
        assert!(picker.selection(&state).unwrap().ready());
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
    let (picker, lib) = select(&mut state, slot, "Scripts/Jumper.lua");
    picker.apply(&mut state, &lib).unwrap();
    assert_eq!(mounts(&state), [START, JUMP, END]);
    assert!(picker.clear(&mut state).is_err());
    assert!(state.undo().unwrap() && !state.can_undo());
    let (picker, _) = select(&mut state, slot, "Scripts/Spinner.lua");
    picker.clear(&mut state).unwrap();
    assert_eq!(mounts(&state), [START, END]);
    let (add, lib) = select(&mut state, Binding::Script(None), "Scripts/bad.lua");
    assert!(!add.selection(&state).unwrap().ready());
    assert!(add.apply(&mut state, &lib).is_err());
    assert!(add.clear(&mut state).is_err());
    add.choose(&mut state, &lib, START).unwrap();
    assert!(add.selection(&state).unwrap().ready());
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
    let (picker, lib) = select(&mut state, Binding::Script(Some(1)), START);
    let original = picker
        .selection(&state)
        .unwrap()
        .report()
        .rows(Some("Scripts/Spinner.lua"))[0]
        .clone();
    fs::write(tmp.0.join(START), "return 1").unwrap();
    assert!(picker.apply(&mut state, &lib).is_err());
    assert!(!state.can_undo());
    let paths = [END, SPIN, SPIN].map(|s| Value::String(s.into()));
    state
        .edit_field(SPINNER, Script::ID.0, "paths", Value::List(paths.into()))
        .unwrap();
    assert!(original.validate(state.world()).is_err());
    let (_, files) = index(&state);
    picker.refresh(&mut state, &lib, &files).unwrap();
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
    let (picker, lib) = select(&mut state, Binding::Audio, NEW);
    assert_eq!(
        picker
            .selection(&state)
            .unwrap()
            .report()
            .rows(Some(OLD))
            .len(),
        1
    );
    assert_eq!(
        picker
            .selection(&state)
            .unwrap()
            .report()
            .lua_rows(Some(OLD)),
        ["Scripts/fx.lua"]
    );
    picker.apply(&mut state, &lib).unwrap();
    expected.clip = NEW.into();
    assert_eq!(source(&state), expected);
    assert!(picker.selection(&state).is_err());
    let files = state.browser_assets().files;
    let browse = Picker::open(
        &mut state,
        &lib,
        &files,
        Target::References(Binding::Audio),
        Some(OLD),
    )
    .unwrap();
    let view = browse.selection(&state).unwrap();
    assert!(view.report().rows(Some(OLD)).is_empty());
    assert_eq!(view.report().lua_rows(Some(OLD)), ["Scripts/fx.lua"]);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert!(browse.selection(&state).unwrap().stale(&state));
    browse.refresh(&mut state, &lib, &files).unwrap();
    let view = browse.selection(&state).unwrap();
    assert!(!view.stale(&state));
    assert_eq!(view.report().rows(Some(OLD)).len(), 1);
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(BEEP));
}

#[test]
fn audio_noop_keeps_short_path_and_rejects_replaced_samples() {
    let tmp = audio_project("Beep.wav");
    let mut state = open(&tmp, SPINNER);
    let (picker, lib) = select(&mut state, Binding::Audio, OLD);
    picker.apply(&mut state, &lib).unwrap();
    assert!(!state.can_undo());
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some("Beep.wav"));
    assert!(picker.choose(&mut state, &lib, NEW).is_err());
    let (picker, lib) = select(&mut state, Binding::Audio, NEW);
    xgc_sim::write_wav_mono(&tmp.0.join(NEW), 8000, &[0.; 8000]).unwrap();
    assert!(picker.apply(&mut state, &lib).is_err());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn browse_is_read_only_and_broken_audio_can_be_repaired_and_cleared() {
    let tmp = audio_project("gone.wav");
    let mut state = open(&tmp, SPINNER);
    let (library, files) = index(&state);
    let browse = Picker::open(
        &mut state,
        &library,
        &files,
        Target::References(Binding::Audio),
        Some(OLD),
    )
    .unwrap();
    assert!(browse.apply(&mut state, &library).is_err());
    assert!(browse.clear(&mut state).is_err());
    browse.find_broken(&mut state).unwrap();
    let browse = browse.selection(&state).unwrap();
    let missing = browse.report().rows(browse.path());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].entity, SPINNER);
    assert!(!state.can_undo());
    let (picker, lib) = select(&mut state, Binding::Audio, OLD);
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

#[test]
fn hidden_material_reopens_with_the_filter_and_uses_the_inspected_entity() {
    let tmp = material_project();
    let mut state = open(&tmp, GROUND);
    let original = state.material(GROUND).unwrap().clone();
    let (picker, library) = select(&mut state, Binding::Material, BLUE);
    picker.search(&mut state, "eGLoSs").unwrap();
    drop(picker);
    let other = state.spawn_entity("Other").unwrap();
    let view = state.resource_selection().unwrap();
    assert_eq!(view.path(), Some("Resources/BlueGloss.mat"));
    assert_eq!(view.query(), "eGLoSs");
    assert_eq!(view.paths(&library), ["Resources/BlueGloss.mat"]);
    assert!(view.blocked(&state).is_some());
    let restored = view.picker();
    assert!(restored.apply(&mut state, &library).is_err());
    assert_eq!(state.material(GROUND).unwrap(), &original);
    assert_eq!(state.selected(), Some(other));
    state.select(Some(GROUND));
    restored.apply(&mut state, &library).unwrap();
    assert!(state.resource_selection().is_none());
    assert!(restored.clear(&mut state).is_err());
    let mut expected = original.clone();
    expected.asset = BLUE.into();
    assert_eq!(state.material(GROUND).unwrap(), &expected);
    assert!(state.undo().unwrap());
    assert_eq!(state.material(GROUND).unwrap(), &original);
    assert!(state.undo().unwrap() && !state.can_undo());
}

#[test]
fn a_play_field_cannot_bind_the_matching_edit_world_after_stop() {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let (lib, files) = index(&state);
    state.play(Default::default()).unwrap();
    let field = FieldTarget::capture(&state, Binding::Model, SPINNER);
    state.stop();
    assert!(!field.current(&state), "试玩快照仍能命中编辑对象");
    assert!(field
        .drop_file(&mut state, &lib, "Resources/Fox.gltf")
        .is_err());
    let delayed = Picker::open(
        &mut state,
        &lib,
        &files,
        Target::Bind(field),
        Some("Resources/Fox.gltf"),
    );
    assert!(delayed.is_err());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn an_interrupted_reference_click_cannot_return_after_reselection_or_play() {
    let dir = audio_project(BEEP);
    let mut state = open(&dir, SPINNER);
    let click = ReferenceClick::begin(&state, SPINNER, Binding::Audio, 3.);
    state.select(None);
    state.select(Some(SPINNER));
    assert!(!click.current(&state), "重新选中原对象后旧单击仍有效");
    assert!(!click.pairs(&state, SPINNER, Binding::Audio, 2.));
    let (lib, files) = index(&state);
    assert!(click.open(&mut state, &lib, &files, 4.).is_err());
    let next = ReferenceClick::begin(&state, SPINNER, Binding::Audio, 3.);
    state.play(Default::default()).unwrap();
    state.stop();
    assert!(!next.current(&state));
}

#[test]
fn single_click_after_the_deadline_resolves_audio_without_binding() {
    let tmp = audio_project(BEEP);
    let mut state = open(&tmp, SPINNER);
    let (lib, files) = index(&state);
    let before = state.world().world_data();
    let click = || ReferenceClick::begin(&state, SPINNER, Binding::Audio, 3.);
    let (early, bad, late) = (click(), click(), click());
    assert!(early.pairs(&state, SPINNER, Binding::Audio, 3.));
    assert!(early.open(&mut state, &lib, &files, 3.).is_err());
    assert!(bad.open(&mut state, &lib, &files, f64::NAN).is_err());
    assert!(state.resource_selection().is_none());
    let picker = late.open(&mut state, &lib, &files, 3.01).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.path(), Some(OLD));
    assert_eq!(view.original(), Some(BEEP));
    assert_eq!(view.target().entity(), Some(SPINNER));
    assert!(view.ready());
    picker.cancel(&mut state).unwrap();
    assert!(!state.can_undo() && !state.is_dirty());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn a_late_click_cannot_replace_a_new_resource_picker() {
    let tmp = model_project();
    let mut state = open(&tmp, SPINNER);
    let (lib, files) = index(&state);
    let old = ReferenceClick::begin(&state, SPINNER, Binding::Model, 5.);
    let active = Picker::model(&mut state, &lib, Some("Resources/Box.glb")).unwrap();
    assert!(old.open(&mut state, &lib, &files, 6.).is_err());
    assert_eq!(
        active.selection(&state).unwrap().path(),
        Some("Resources/Box.glb")
    );
    assert!(!state.can_undo());
}

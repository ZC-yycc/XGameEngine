use super::*;
use crate::assets_ops::browser::{Browser, Scroll};

fn row(state: &EditorState, index: usize) -> ScriptMount {
    ScriptMount::capture(state, SPINNER, index).unwrap()
}

#[test]
fn script_mount_dispatch_uses_saved_order_and_removal_has_no_placeholder() {
    let tmp = script_project(&[START, END]);
    for (file, x) in [(START, 10), (END, 20)] {
        fs::write(
            tmp.0.join(file),
            format!("function start(ctx) set_pos(ctx,{x},1,2) end"),
        )
        .unwrap();
    }
    let verify = |state: &mut EditorState, x: f32| {
        let before = state.world().world_data();
        let pressed = row(state, 0);
        let pending = row(state, 1);
        state.play(Default::default()).unwrap();
        assert!(pressed.remove(state).is_err());
        assert!(ScriptMount::capture(state, SPINNER, 0).is_err());
        state.pause();
        state.step().unwrap().unwrap();
        assert_eq!(state.entity_position(SPINNER).unwrap()[0], x);
        state.stop();
        assert!(pending.move_to(state, 0).is_err());
        assert_eq!(state.world().world_data(), before);
        assert!(!state.can_undo() && !state.is_dirty());
    };
    let mut state = open(&tmp, SPINNER);
    verify(&mut state, 20.);
    assert!(row(&state, 0).move_to(&mut state, 1).unwrap());
    assert_eq!(mounts(&state), [END, START]);
    state.save().unwrap();

    let mut state = open(&tmp, SPINNER);
    assert_eq!(mounts(&state), [END, START]);
    verify(&mut state, 10.);
    row(&state, 0).remove(&mut state).unwrap();
    assert_eq!(mounts(&state), [START]);
    assert!(state.undo().unwrap());
    assert_eq!(mounts(&state), [END, START]);
    assert!(!state.is_dirty() && !state.can_undo());
    assert!(state.redo().unwrap());
    row(&state, 0).remove(&mut state).unwrap();
    assert!(mounts(&state).is_empty());
    assert!(ScriptMount::capture(&state, SPINNER, 0).is_err());
}

#[test]
fn script_mount_requires_a_valid_file_instead_of_a_default_list_element() {
    use crate::properties::{containers::Structure, Change, FieldTransaction};
    let tmp = script_project(&[SPIN]);
    let mut state = open(&tmp, SPINNER);
    let mut transaction =
        FieldTransaction::begin(&state, Some(SPINNER), Script::ID.0, "paths".into());
    assert!(transaction
        .commit(&mut state, Change::Structure(Structure::Append))
        .is_err());
    assert_eq!(mounts(&state), [SPIN]);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn script_mount_shift_and_undo_reject_stale_rows_even_with_duplicate_paths() {
    let tmp = script_project(&[SPIN, SPIN, END, START]);
    let mut state = open(&tmp, SPINNER);
    assert!(ScriptMount::capture(&state, SPINNER, usize::MAX).is_err());
    assert!(row(&state, 1).move_to(&mut state, usize::MAX).is_err());
    assert!(row(&state, 2).move_to(&mut state, 2).is_err());
    assert!(!row(&state, 1).move_to(&mut state, 0).unwrap());
    assert!(!state.can_undo() && !state.is_dirty());
    let pressed = row(&state, 1);
    let old = row(&state, 0);
    let (picker, library) = select(&mut state, Binding::Script(Some(1)), END);
    assert!(row(&state, 3).move_to(&mut state, 0).unwrap());
    assert_eq!(mounts(&state), [START, SPIN, SPIN, END]);
    assert!(pressed.remove(&mut state).is_err());
    let (_, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(picker.clear(&mut state).is_err());
    assert!(state.undo().unwrap());
    assert!(old.move_to(&mut state, 3).is_err());
    assert_eq!(mounts(&state), [SPIN, SPIN, END, START]);
    assert!(!state.can_undo() && state.can_redo());
    let pressed = row(&state, 2);
    state.toggle_inspector_pin();
    assert!(pressed.remove(&mut state).is_err());
    state.select(None);
    assert!(row(&state, 0).move_to(&mut state, 3).unwrap());
    assert_eq!(mounts(&state), [SPIN, END, START, SPIN]);
}

const EARLIER: &str = "Library/Beep.wav";

fn double(
    state: &EditorState,
    browser: &mut Browser,
    id: EntityId,
    slot: Binding,
) -> Result<(), String> {
    ReferenceClick::begin(state, id, slot, 1.).locate(state, browser, id, slot, 1.)
}

#[test]
fn inspector_locate_alias_rechecks_search_order_and_missing_files() {
    let tmp = audio_project("Beep.wav");
    let state = open(&tmp, SPINNER);
    let mut browser = Browser::open(&state).unwrap();
    let slot = Binding::Audio;
    let first = ReferenceClick::begin(&state, SPINNER, slot, 1.);
    fs::copy(tmp.0.join(OLD), tmp.0.join(EARLIER)).unwrap();
    first
        .locate(&state, &mut browser, SPINNER, slot, 0.98)
        .unwrap();
    assert_eq!(browser.selected().unwrap().path, EARLIER);
    let hit = browser.hit(0).unwrap();
    let first = ReferenceClick::begin(&state, SPINNER, slot, 2.);
    for path in [OLD, EARLIER] {
        fs::remove_file(tmp.0.join(path)).unwrap();
    }
    let error = first
        .locate(&state, &mut browser, SPINNER, slot, 2.)
        .unwrap_err();
    assert!(error.contains("Beep.wav"), "{error}");
    assert!(browser.selected().is_none() && browser.target(&hit).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn inspector_locate_guid_preserves_pinned_target_folder_filters_selection_and_scroll() {
    let tmp = audio_project(BEEP);
    fs::copy(tmp.0.join(OLD), tmp.0.join(EARLIER)).unwrap();
    let mut state = open(&tmp, SPINNER);
    state.toggle_inspector_pin();
    state.select(None);
    let disk = snapshot(&tmp.0);
    let before = state.world().world_data();
    let mut browser = Browser::open(&state).unwrap();
    assert!(browser.visit("Resources"));
    browser.remember_scroll(101.);
    browser
        .select(&browser.hit(browser.position(NEW).unwrap()).unwrap())
        .unwrap();
    let kinds = BTreeSet::from([AssetKind::Audio]);
    browser.filter("Click", kinds.clone());
    double(&state, &mut browser, SPINNER, Binding::Audio).unwrap();
    assert_eq!(browser.count(), 1);
    assert_eq!(browser.selected().unwrap().path, OLD);
    browser.leave_source();
    assert_eq!(browser.folder(), "Resources");
    assert_eq!(browser.query(), "Click");
    assert_eq!(browser.kinds(), &kinds);
    assert_eq!(browser.selected().unwrap().path, NEW);
    assert_eq!(
        browser.filter("", BTreeSet::new()),
        Some(Scroll::Offset(101.))
    );
    assert_eq!(state.inspector_pin(), Some(SPINNER));
    assert!(state.resource_selection().is_none() && !state.can_undo() && !state.is_dirty());
    assert_eq!(state.world().world_data(), before);
    assert_eq!(snapshot(&tmp.0), disk);
}

#[test]
fn inspector_locate_script_uses_original_slot_and_rejects_late_or_shifted_clicks() {
    let tmp = script_project(&[END, START, SPIN]);
    let mut state = open(&tmp, SPINNER);
    let disk = snapshot(&tmp.0);
    let mut browser = Browser::open(&state).unwrap();
    let slot = Binding::Script(Some(1));
    let first = || ReferenceClick::begin(&state, SPINNER, slot, 1.);
    assert!(first()
        .locate(&state, &mut browser, SPINNER, Binding::Script(Some(0)), 1.)
        .is_err());
    assert!(first()
        .locate(&state, &mut browser, SPINNER, slot, 1.001)
        .is_err());
    assert!(double(&state, &mut browser, SPINNER, Binding::Script(None)).is_err());
    assert!(browser.selected().is_none());
    first()
        .locate(&state, &mut browser, SPINNER, slot, 1.)
        .unwrap();
    assert_eq!(browser.selected().unwrap().path, START);
    browser.leave_source();
    assert!(state.resource_selection().is_none() && !state.can_undo() && !state.is_dirty());
    let pending = first();
    row(&state, 0).move_to(&mut state, 1).unwrap();
    assert!(pending
        .locate(&state, &mut browser, SPINNER, slot, 1.)
        .is_err());
    assert!(browser.selected().is_none());
    assert_eq!(snapshot(&tmp.0), disk);
}

#[test]
fn inspector_locate_rejects_changed_manifest_duplicate_guid_and_another_project() {
    let tmp = audio_project(BEEP);
    let state = open(&tmp, SPINNER);
    let mut browser = Browser::open(&state).unwrap();
    let find = |browser: &mut Browser| double(&state, browser, SPINNER, Binding::Audio);
    let other = audio_project(BEEP);
    assert!(find(&mut Browser::open(&open(&other, SPINNER)).unwrap()).is_err());
    find(&mut browser).unwrap();
    fs::copy(tmp.0.join(OLD), tmp.0.join(EARLIER)).unwrap();
    fs::copy(
        tmp.0.join(format!("{OLD}.meta")),
        tmp.0.join(format!("{EARLIER}.meta")),
    )
    .unwrap();
    assert!(find(&mut browser).is_err());
    assert!(browser.selected().is_none());
    fs::remove_file(tmp.0.join(format!("{EARLIER}.meta"))).unwrap();
    find(&mut browser).unwrap();
    let file = tmp.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&file).unwrap();
    manifest.search_paths.reverse();
    xgc_store::save_project(&file, &manifest).unwrap();
    assert!(find(&mut browser).unwrap_err().contains("Reopen"));
    assert!(browser.selected().is_none());
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 指向准备完毕的原生 XGame"]
fn inspector_locate_xgame_material_model_and_script_restore_filtered_browser() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let disk = snapshot(&root);
    let mut state = EditorState::load(&root, false).unwrap();
    let before = state.world().world_data();
    let mut browser = Browser::open(&state).unwrap();
    browser.filter("does not match", BTreeSet::new());
    for (raw, slot, path) in [
        (12, Binding::Material, "Resources/Materials/Concrete.mat"),
        (25, Binding::Model, "Resources/Fox.gltf"),
        (16, Binding::Script(Some(0)), "Scripts/Spinner.lua"),
    ] {
        let id = EntityId::from_raw(raw);
        state.select(Some(id));
        double(&state, &mut browser, id, slot).unwrap();
        assert_eq!(browser.selected().unwrap().path, path);
        assert_eq!(browser.count(), 1);
        browser.leave_source();
        assert_eq!(browser.query(), "does not match");
        assert_eq!(browser.count(), 0);
        assert!(state.resource_selection().is_none() && !state.can_undo() && !state.is_dirty());
    }
    assert_eq!(state.world().world_data(), before);
    assert_eq!(snapshot(&root), disk);
}

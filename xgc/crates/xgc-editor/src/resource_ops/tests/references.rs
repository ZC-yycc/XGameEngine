use super::super::selection::{Group, Visit};
use super::*;
use crate::scene_ops::draft::{Choice, Destination, Outcome, Review};

const FILE: &str = "Scripts/Spinner.lua";

fn other(tmp: &Scratch, paths: &[&str]) -> EntityId {
    let mut data = xgc_store::load_world(&tmp.0.join("showcase.json")).unwrap();
    let e = &mut data.entities[0];
    e.id = EntityId::from_raw(20);
    let scripts = e
        .components
        .iter_mut()
        .find(|c| c.component == Script::ID)
        .unwrap();
    scripts.fields[0].1 = Value::List(paths.iter().map(|p| Value::String(p.to_string())).collect());
    let id = e.id;
    xgc_store::save_world(&tmp.0.join("empty.json"), &data).unwrap();
    id
}

#[test]
fn reopening_identical_project_cannot_reuse_a_reference() {
    let tmp = script_project(&[SPIN, JUMP, FILE]);
    let first = open(&tmp, SPINNER);
    let (lib, files) = index(&first);
    let report = first.resource_references(Binding::Script(None), &lib, &files);
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.search_objects("hidden");
    assert!(state.locate_resource(&report.rows(Some(FILE))[1]).is_err());
    assert_eq!(state.scene_view().unwrap().object_query(), "hidden");
    assert!(state.selected().is_none());
}

#[test]
fn another_session_cannot_authorize_saving_a_draft() {
    let tmp = script_project(&[SPIN]);
    other(&tmp, &[JUMP, SPIN]);
    let first = open(&tmp, SPINNER);
    let (lib, files) = index(&first);
    let report = first.resource_references(Binding::Script(None), &lib, &files);
    let row = report.rows(Some(FILE))[1].clone();
    let mut state = open(&tmp, SPINNER);
    let original = fs::read(tmp.0.join("showcase.json")).unwrap();
    let (pick, lib) = select(&mut state, Binding::Script(Some(0)), JUMP);
    pick.apply(&mut state, &lib).unwrap();
    let mut review = Review::new(
        Destination::Scene(row.source.clone(), Some(Box::new(row))),
        &mut state,
    );
    assert!(review.decide(&mut state, Choice::Save).is_err());
    assert_eq!(fs::read(tmp.0.join("showcase.json")).unwrap(), original);
    assert_eq!(mounts(&state), &[JUMP]);
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn locating_a_duplicate_retires_the_old_write_target() {
    let tmp = script_project(&[SPIN, JUMP, FILE]);
    let mut state = open(&tmp, SPINNER);
    let (pick, lib) = select(&mut state, Binding::Script(Some(0)), SPIN);
    let row = pick.selection(&state).unwrap().report().rows(Some(FILE))[1].clone();
    assert_eq!(row.slot, Binding::Script(Some(2)));
    state.locate_resource(&row).unwrap();
    assert!(pick.clear(&mut state).is_err());
    assert!(pick.apply(&mut state, &lib).is_err());
    assert_eq!(mounts(&state), &[SPIN, JUMP, FILE]);
    assert!(!state.is_dirty() && !state.can_undo());
}

fn row(state: &EditorState, i: usize) -> Usage {
    state.resource_selection().unwrap().usages()[i].clone()
}

fn confirm(state: &mut EditorState) -> Box<Review> {
    let other = row(state, 0);
    let Visit::Confirm(review) = state.locate_resource(&other).unwrap() else {
        panic!("未保存的草稿必须先确认");
    };
    assert!(state.resource_selection().is_none());
    assert!(state.can_return_to_references());
    review
}

fn draft(tmp: &Scratch) -> (EditorState, Picker) {
    let mut state = open(tmp, SPINNER);
    let (apply, library) = select(&mut state, Binding::Script(Some(0)), JUMP);
    apply.apply(&mut state, &library).unwrap();
    let (pick, _) = select(&mut state, Binding::Script(Some(0)), SPIN);
    (state, pick)
}

#[test]
fn duplicates_return_to_query_and_group_without_writing() {
    let tmp = script_project(&[SPIN, JUMP, FILE]);
    let mut state = open(&tmp, SPINNER);
    let (picker, lib) = select(&mut state, Binding::Script(Some(0)), SPIN);
    picker.search(&mut state, "sPiN").unwrap();
    picker.filter(&mut state, Group::Scenes).unwrap();
    let second = row(&state, 1);
    assert_eq!(second.repeats, 2);
    assert!(matches!(state.locate_resource(&second), Ok(Visit::Located)));
    assert_eq!(
        state.focused_resource(),
        Some((SPINNER, Binding::Script(Some(2))))
    );
    assert_eq!(state.scene_view().unwrap().field_query, "script.lua");
    let back = state.back_to_references().unwrap();
    let view = back.selection(&state).unwrap();
    assert!(matches!(
        view.target(),
        Target::References(Binding::Script(None))
    ));
    assert_eq!(
        (view.query(), view.group(), view.path()),
        ("sPiN", Group::Scenes, Some(FILE))
    );
    assert_eq!(view.paths(&lib), [FILE]);
    assert_eq!(view.usages().len(), 2);
    assert_eq!(row(&state, 0).slot, Binding::Script(Some(0)));
    assert_eq!(row(&state, 1).slot, Binding::Script(Some(2)));
    assert!(back.apply(&mut state, &lib).is_err());
    assert!(back.clear(&mut state).is_err());
    assert!(state.locate_resource(&second).is_err());
    assert_eq!(mounts(&state), &[SPIN, JUMP, FILE]);
    assert!(!state.is_dirty() && !state.can_undo());
    state.select(None);
    state.select(Some(SPINNER));
    assert!(state.focused_resource().is_none());
}

#[test]
fn broken_mount_keeps_its_index_and_cancel_preserves_order() {
    let tmp = script_project(&[SPIN, "gone.lua", SPIN]);
    let mut state = open(&tmp, SPINNER);
    let (picker, _) = select(&mut state, Binding::Script(Some(0)), SPIN);
    picker.find_broken(&mut state).unwrap();
    let missing = row(&state, 0);
    assert_eq!(missing.reference, "gone.lua");
    state.locate_resource(&missing).unwrap();
    assert_eq!(
        state.focused_resource(),
        Some((SPINNER, Binding::Script(Some(1))))
    );
    let back = state.back_to_references().unwrap();
    assert_eq!(back.selection(&state).unwrap().path(), None);
    assert_eq!(row(&state, 0).slot, missing.slot);
    back.cancel(&mut state).unwrap();
    assert_eq!(mounts(&state), &[SPIN, "gone.lua", SPIN]);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn stale_mount_cannot_save_or_discard_and_return_reads_the_new_index() {
    for choice in [Choice::Save, Choice::Discard] {
        let tmp = script_project(&[SPIN]);
        let original = fs::read(tmp.0.join("showcase.json")).unwrap();
        let id = other(&tmp, &[SPIN]);
        let (mut state, pick) = draft(&tmp);
        pick.filter(&mut state, Group::Scenes).unwrap();
        assert_eq!(row(&state, 0).slot, Binding::Script(Some(0)));
        let mut review = confirm(&mut state);
        other(&tmp, &[JUMP, SPIN]);
        assert!(
            matches!(review.decide(&mut state, choice), Err(e) if e.contains("Reference changed"))
        );
        assert_eq!(state.current_scene(), Some("showcase.json"));
        assert_eq!(mounts(&state), &[JUMP]);
        assert!(state.is_dirty() && state.can_undo());
        assert_eq!(fs::read(tmp.0.join("showcase.json")).unwrap(), original);
        assert!(matches!(
            review.decide(&mut state, Choice::Cancel),
            Ok(Outcome::Cancel)
        ));
        let back = state.back_to_references().unwrap();
        assert!(matches!(
            back.selection(&state).unwrap().target(),
            Target::References(_)
        ));
        assert_eq!(row(&state, 0).slot, Binding::Script(Some(1)));
        let mut retry = confirm(&mut state);
        assert!(matches!(
            retry.decide(&mut state, choice),
            Ok(Outcome::Done)
        ));
        assert_eq!(state.current_scene(), Some("empty.json"));
        assert_eq!(
            state.focused_resource(),
            Some((id, Binding::Script(Some(1))))
        );
        assert!(!state.is_dirty() && !state.can_undo());
        assert_eq!(
            fs::read(tmp.0.join("showcase.json")).unwrap() == original,
            choice == Choice::Discard
        );
        let back = state.back_to_references().unwrap();
        assert_eq!(back.selection(&state).unwrap().group(), Group::Scenes);
        assert_eq!(row(&state, 0).entity, id);
    }
}

#[test]
fn long_script_list_distinguishes_prefab_and_scene_and_preserves_cancelled_draft() {
    let tmp = script_project(&[SPIN]);
    let mut paths = vec![END; 24];
    paths.push(FILE);
    let id = other(&tmp, &paths);
    prefab(&tmp);
    let (mut state, picker) = draft(&tmp);
    assert_eq!(picker.selection(&state).unwrap().usages().len(), 2);
    let target = row(&state, 0);
    picker.filter(&mut state, Group::Prefabs).unwrap();
    let stored = row(&state, 0);
    assert!(stored.prefab && stored.slot == Binding::Script(Some(24)));
    for hidden in [target, stored] {
        assert!(state.locate_resource(&hidden).is_err());
    }
    picker.filter(&mut state, Group::Scenes).unwrap();
    let mut review = confirm(&mut state);
    review.decide(&mut state, Choice::Cancel).unwrap();
    assert_eq!(mounts(&state), &[JUMP]);
    assert!(state.can_undo() && state.is_dirty());
    state.back_to_references().unwrap();
    let mut review = confirm(&mut state);
    review.decide(&mut state, Choice::Discard).unwrap();
    assert_eq!(
        state.focused_resource(),
        Some((id, Binding::Script(Some(24))))
    );
}

fn prefab(tmp: &Scratch) {
    let world = xgc_store::load_world(&tmp.0.join("empty.json")).unwrap();
    fs::create_dir_all(tmp.0.join("Prefabs")).unwrap();
    xgc_store::save_prefab(
        &tmp.0.join("Prefabs/test.prefab.json"),
        &xgc_store::PrefabDefinition::Flat { world },
    )
    .unwrap();
}

#[test]
fn draft_material_groups_exclude_the_saved_scene_and_keep_the_draft_on_cancel() {
    let tmp = material_project();
    fs::copy(tmp.0.join("showcase.json"), tmp.0.join("empty.json")).unwrap();
    prefab(&tmp);
    let mut state = open(&tmp, GROUND);
    let (apply, lib) = select(&mut state, Binding::Material, BLUE);
    apply.apply(&mut state, &lib).unwrap();
    let (picker, _) = select(&mut state, Binding::Material, "Resources/Concrete.mat");
    assert_eq!(picker.selection(&state).unwrap().usages().len(), 2);
    assert_eq!(row(&state, 0).source, "empty.json");
    assert!(row(&state, 1).prefab);
    let mut review = confirm(&mut state);
    review.decide(&mut state, Choice::Cancel).unwrap();
    assert_eq!(Binding::Material.current(&state, GROUND), Some(BLUE));
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn pinned_inspector_reports_the_lock_and_keeps_its_filter() {
    let tmp = crate::fixtures::static_project();
    let pin = EntityId::from_raw(13);
    let target = EntityId::from_raw(14);
    let mut state = open(&tmp, pin);
    state.toggle_inspector_pin();
    state.scene_view().unwrap().field_query = "position".into();
    let slot = Binding::Model;
    let path = slot.current(&state, target).unwrap().to_owned();
    let (picker, _) = select(&mut state, slot, &path);
    let row = picker
        .selection(&state)
        .unwrap()
        .usages()
        .iter()
        .find(|row| row.entity == target)
        .unwrap()
        .clone();
    assert!(matches!(state.locate_resource(&row), Ok(Visit::InspectorLocked(id)) if id == pin));
    assert_eq!(state.inspected(), Some(pin));
    assert_eq!(state.selected(), Some(target));
    assert!(state.focused_resource().is_none());
    assert_eq!(state.scene_view().unwrap().field_query, "position");
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn audio_fields_and_mounted_literals_never_mix_with_dynamic_or_commented_paths() {
    let tmp = audio_project(BEEP);
    let script = tmp.0.join("Scripts/fx.lua");
    fs::write(&script, "-- 'Click.wav'\nlocal dir = 'Resources/'\nlocal path = dir .. name .. '.wav'\nplay_sound(ctx, path)\nlocal also = [[Beep.wav]]").unwrap();
    let mut state = open(&tmp, SPINNER);
    let (picker, lib) = select(&mut state, Binding::Audio, OLD);
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.usages().len(), 1);
    assert_eq!(view.literals(), ["Scripts/fx.lua"]);
    assert_eq!(view.group_count(Group::All), 2);
    assert_eq!(view.group_count(Group::Bound), 1);
    assert_eq!(view.group_count(Group::Lua), 1);
    let field = row(&state, 0);
    picker.filter(&mut state, Group::Bound).unwrap();
    assert!(picker.selection(&state).unwrap().literals().is_empty());
    assert_eq!(row(&state, 0).entity, SPINNER);
    picker.filter(&mut state, Group::Lua).unwrap();
    assert!(picker.selection(&state).unwrap().usages().is_empty());
    assert_eq!(
        picker.selection(&state).unwrap().literals(),
        ["Scripts/fx.lua"]
    );
    assert!(state.locate_resource(&field).is_err());
    picker.choose(&mut state, &lib, NEW).unwrap();
    picker.filter(&mut state, Group::All).unwrap();
    let view = picker.selection(&state).unwrap();
    assert!(view.literals().is_empty() && view.usages().is_empty());
    fs::remove_file(script).unwrap();
    let (lib, files) = index(&state);
    picker.refresh(&mut state, &lib, &files).unwrap();
    assert!(picker
        .selection(&state)
        .unwrap()
        .report()
        .errors
        .iter()
        .any(|e| e.contains("Script not indexed") && e.contains("fx.lua")));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn refreshed_rows_and_replaced_assets_cannot_retarget_a_pending_visit() {
    let tmp = script_project(&[SPIN]);
    other(&tmp, &[SPIN]);
    let (mut state, picker) = draft(&tmp);
    let stale = row(&state, 0);
    let (lib, files) = index(&state);
    picker.refresh(&mut state, &lib, &files).unwrap();
    assert!(state.locate_resource(&stale).is_err());
    assert!(picker.selection(&state).is_ok());
    let mut review = confirm(&mut state);
    let meta = tmp.0.join("Scripts/Spinner.lua.meta");
    let saved = fs::read(&meta).unwrap();
    fs::remove_file(&meta).unwrap();
    assert!(review.decide(&mut state, Choice::Discard).is_err());
    assert!(state.back_to_references().is_err());
    fs::write(meta, saved).unwrap();
    state.back_to_references().unwrap();
    assert!(review.decide(&mut state, Choice::Save).is_err());
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(mounts(&state), &[JUMP]);
}

#[test]
fn a_click_cannot_be_redirected_to_an_identical_mount() {
    let tmp = script_project(&[SPIN, JUMP, SPIN]);
    let mut state = open(&tmp, SPINNER);
    let (picker, _) = select(&mut state, Binding::Script(Some(0)), SPIN);
    let mut wrong = row(&state, 0);
    wrong.slot = row(&state, 1).slot;
    assert!(state.locate_resource(&wrong).is_err());
    assert!(picker.selection(&state).is_ok());
    assert!(state.focused_resource().is_none());
    assert!(!state.can_return_to_references());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn unrelated_scene_play_and_new_model_input_expire_the_return_action() {
    let tmp = crate::fixtures::static_project();
    let id = EntityId::from_raw(14);
    let mut state = open(&tmp, id);
    let visit = |state: &mut EditorState| {
        select(state, Binding::Model, "builtin://cube");
        let usage = row(state, 0);
        state.locate_resource(&usage).unwrap();
        assert!(state.can_return_to_references());
    };
    visit(&mut state);
    state.open_scene("empty.json").unwrap();
    assert!(!state.can_return_to_references());
    state.open_scene("showcase.json").unwrap();
    state.select(Some(id));
    visit(&mut state);
    state.play(Default::default()).unwrap();
    assert!(!state.can_return_to_references());
    state.stop();
    assert!(state.focused_resource().is_none());
    visit(&mut state);
    let (library, _) = index(&state);
    let model = Picker::model(&mut state, &library, None).unwrap();
    model.edit_name(&mut state, "Keep").unwrap();
    assert!(state.back_to_references().is_err());
    assert_eq!(
        model.selection(&state).unwrap().model_input().unwrap().0,
        "Keep"
    );
    assert!(!state.is_dirty() && !state.can_undo());
}

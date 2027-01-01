use super::*;
use crate::assets_ops::browser::Browser;
use crate::play_log::{
    filter::{Filter, Source},
    Repair,
};

const BLUE_FILE: &str = "Resources/BlueGloss.mat";

#[test]
fn binding_hidden_picker_cannot_submit_or_discard_a_restored_material() {
    let tmp = material_project();
    let mut state = open(&tmp, GROUND);
    let before = state.world().world_data();
    let (picker, library) = select(&mut state, Binding::Material, BLUE_FILE);
    picker.search(&mut state, "Gloss").unwrap();
    let queued = picker.clone();
    picker.hide(&mut state).unwrap();
    let restored = state.resource_selection().unwrap().picker();
    assert!(
        queued.apply(&mut state, &library).is_err(),
        "Hidden picker applied a material"
    );
    assert!(queued.clear(&mut state).is_err());
    assert!(queued.cancel(&mut state).is_err());
    assert!(queued.search(&mut state, "old").is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && !state.is_dirty());
    let view = restored.selection(&state).unwrap();
    assert_eq!(view.query(), "Gloss");
    assert_eq!(view.path(), Some(BLUE_FILE));
    restored.apply(&mut state, &library).unwrap();
    assert_eq!(state.material(GROUND).unwrap().asset, BLUE);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn binding_audio_rechecks_manifest_after_preview_before_commit() {
    let tmp = audio_project("Beep.wav");
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, Binding::Audio, NEW);
    let before = state.world().world_data();
    let file = tmp.0.join("project.xgc");
    let mut disk = xgc_store::load_project(&file).unwrap();
    disk.search_paths.reverse();
    xgc_store::save_project(&file, &disk).unwrap();
    let changed = snapshot(&tmp.0);
    assert!(
        picker.apply(&mut state, &library).is_err(),
        "Accepted a different search order"
    );
    assert!(picker.clear(&mut state).is_err());
    assert_eq!(picker.selection(&state).unwrap().path(), Some(NEW));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && !state.is_dirty());
    assert_eq!(snapshot(&tmp.0), changed);
}

fn action(state: &EditorState) -> Option<Repair> {
    let query = Filter {
        source: Source::Assets,
        query: "gone.wav".into(),
        errors: Some(true),
    };
    let (rows, count) = query.rows(state, true);
    assert_eq!(count, [0, 1]);
    assert_eq!(rows[0].issue.entity, Some(SPINNER));
    rows[0].repair(state)
}

#[test]
fn binding_play_log_repairs_the_original_missing_clip_only_after_stop() {
    let tmp = audio_project("gone.wav");
    let mut state = open(&tmp, SPINNER);
    let before = state.world().world_data();
    let disk = snapshot(&tmp.0);
    state.play(Default::default()).unwrap();
    state.pause();
    assert!(action(&state).is_none());
    state.stop();
    state.select(None);
    let (picker, library) = action(&state).unwrap().open(&mut state).unwrap();
    let target = (SPINNER, Binding::Audio);
    assert_eq!(state.focused_resource(), Some(target));
    assert_eq!(state.selected(), Some(SPINNER));
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.original(), Some("gone.wav"));
    assert!(view.path().is_none() && !view.ready());
    assert_eq!(view.usages().len(), 1);
    assert_eq!(view.usages()[0].entity, SPINNER);
    picker.choose(&mut state, &library, OLD).unwrap();
    assert!(matches!(
        picker.apply(&mut state, &library),
        Ok(Change::Bound(SPINNER, Binding::Audio))
    ));
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(BEEP));
    assert!(action(&state).is_none());
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.world().world_data(), before);
    assert!(action(&state).is_some());
    assert_eq!(snapshot(&tmp.0), disk);
}

#[test]
fn binding_play_log_refuses_restored_files_stale_rows_and_other_pickers() {
    let tmp = audio_project("gone.wav");
    let mut state = open(&tmp, SPINNER);
    state.play(Default::default()).unwrap();
    state.stop();
    state.select(None);
    let stale = action(&state).unwrap();
    let returned = tmp.0.join("Resources/gone.wav");
    fs::copy(tmp.0.join(OLD), &returned).unwrap();
    assert!(stale.open(&mut state).is_err());
    assert!(state.resource_selection().is_none() && state.selected().is_none());
    fs::remove_file(returned).unwrap();
    let stale = action(&state).unwrap();
    state.select(Some(SPINNER));
    state.select(None);
    assert!(stale.open(&mut state).is_err());
    let stale = action(&state).unwrap();
    let (library, files) = state.resource_index().unwrap();
    let other = Picker::open(
        &mut state,
        &library,
        &files,
        Target::References(Binding::Audio),
        Some(NEW),
    )
    .unwrap();
    assert!(stale.open(&mut state).is_err());
    assert_eq!(other.selection(&state).unwrap().path(), Some(NEW));
    let stale = action(&state).unwrap();
    state.play_log.clear_history(false);
    assert!(stale.open(&mut state).is_err());
    assert!(other.selection(&state).is_ok());
    assert!(state.selected().is_none());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn binding_changed_material_root_blocks_a_drop_and_keeps_the_previous_selection() {
    let tmp = material_project();
    let mut state = open(&tmp, GROUND);
    let browser = Browser::open(&state).unwrap();
    let hit = browser.hit(browser.position(BLUE_FILE).unwrap()).unwrap();
    let field = FieldTarget::capture(&state, Binding::Material, GROUND);
    let (picker, library) = select(&mut state, Binding::Material, BLUE_FILE);
    let before = state.world().world_data();
    let file = tmp.0.join("project.xgc");
    let mut disk = xgc_store::load_project(&file).unwrap();
    disk.content.textures = "Resources/Replaced".into();
    xgc_store::save_project(&file, &disk).unwrap();
    let changed = snapshot(&tmp.0);
    assert!(browser.drop_on(&mut state, &hit, &field).is_err());
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(picker.clear(&mut state).is_err());
    assert!(picker.selection(&state).unwrap().ready());
    assert_eq!(before, state.world().world_data());
    assert_eq!(snapshot(&tmp.0), changed);
    assert!(!state.can_undo() && !state.is_dirty());
}

fn source(state: &EditorState) -> &AudioSource {
    let world = state.world();
    world
        .get::<AudioSource>(world.key(SPINNER).unwrap())
        .unwrap()
}

fn locate_and_return(state: &mut EditorState, picker: &Picker, entity: EntityId) {
    let view = picker.selection(state).unwrap();
    let slot = view.slot();
    let path = view.path().unwrap().to_owned();
    let query = view.query().to_owned();
    let row = view
        .usages()
        .iter()
        .find(|r| r.entity == entity && r.slot == slot && r.source == "scenes/showcase.json")
        .unwrap()
        .clone();
    let before = state.world().world_data();
    assert!(matches!(
        state.locate_resource(&row),
        Ok(selection::Visit::Located)
    ));
    assert_eq!(state.focused_resource(), Some((entity, slot)));
    assert!(picker.selection(state).is_err());
    let returned = state.back_to_references().unwrap();
    let view = returned.selection(state).unwrap();
    assert_eq!(view.query(), query);
    assert_eq!(view.path(), Some(path.as_str()));
    assert!(matches!(view.target(), Target::References(_)));
    assert!(returned.clear(state).is_err());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 指向准备完毕的原生 XGame"]
fn binding_xgame_material_preserves_overrides_and_finds_both_users_after_reopen() {
    const CONCRETE: &str = "Resources/Materials/Concrete.mat";
    const GLOSS: &str = "Resources/Materials/BlueGloss.mat";
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let original_files = snapshot(&root);
    let tmp = Scratch::new();
    let target = tmp.0.join("材质 试作");
    let mut state = EditorState::load(&root, false).unwrap();
    state.save_project_as(&target).unwrap();
    state.select(Some(GROUND));
    let original = state.material(GROUND).unwrap().clone();
    let mut expected = original.clone();
    expected.asset = BLUE.into();
    let disk = snapshot(&target);
    let (picker, library) = select(&mut state, Binding::Material, &original.asset);
    assert_eq!(picker.selection(&state).unwrap().path(), Some(CONCRETE));
    picker.search(&mut state, "Gloss").unwrap();
    picker.choose(&mut state, &library, GLOSS).unwrap();
    assert!(picker.selection(&state).unwrap().ready());
    picker.cancel(&mut state).unwrap();
    assert_eq!(state.material(GROUND), Some(&original));
    assert!(!state.can_undo() && !state.is_dirty());
    let (picker, library) = select(&mut state, Binding::Material, GLOSS);
    picker.hide(&mut state).unwrap();
    let current = state.resource_selection().unwrap().picker();
    state.select(Some(EntityId::from_raw(13)));
    assert!(current.apply(&mut state, &library).is_err());
    assert_eq!(state.material(GROUND), Some(&original));
    state.select(Some(GROUND));
    current.apply(&mut state, &library).unwrap();
    assert_eq!(state.material(GROUND), Some(&expected));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(state.material(GROUND), Some(&original));
    assert!(state.redo().unwrap());
    assert_eq!(state.material(GROUND), Some(&expected));
    assert!(snapshot(&target) == disk);
    state.save().unwrap();
    let mut state = EditorState::open(&target).unwrap();
    assert_eq!(state.material(GROUND), Some(&expected));
    state.select(Some(GROUND));
    let (picker, _) = select(&mut state, Binding::Material, BLUE);
    picker.search(&mut state, "Blue").unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.path(), Some(GLOSS));
    assert!(view.report().errors.is_empty());
    let mut users = view
        .usages()
        .iter()
        .filter(|r| r.source == "scenes/showcase.json")
        .map(|r| (r.entity.raw(), r.name.as_str()))
        .collect::<Vec<_>>();
    users.sort_unstable();
    assert_eq!(users, [(12, "Ground"), (16, "Spinner")]);
    locate_and_return(&mut state, &picker, GROUND);
    assert!(snapshot(&root) == original_files);
    eprintln!("BlueGloss.mat   #12 Ground   #16 Spinner");
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 指向准备完毕的原生 XGame"]
fn binding_xgame_audio_preserves_source_and_separates_lua_after_reopen() {
    const BEEP_FILE: &str = "Resources/Audio/Beep.wav";
    const CLICK: &str = "Resources/Audio/Click.wav";
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let original_files = snapshot(&root);
    let tmp = Scratch::new();
    let target = tmp.0.join("音频 试作");
    let mut state = EditorState::load(&root, false).unwrap();
    state.save_project_as(&target).unwrap();
    state.select(Some(SPINNER));
    let original = source(&state).clone();
    assert_eq!(original.clip, BEEP);
    let mut expected = original.clone();
    expected.clip = CLICK.into();
    for file in [CLICK, "Resources/Audio/Unused.wav"] {
        crate::fixtures::resources::pulse(&target.join(file));
    }
    let disk = snapshot(&target);
    let (picker, library) = select(&mut state, Binding::Audio, BEEP);
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.path(), Some(BEEP_FILE));
    assert_eq!(view.literals(), ["Scripts/Jumper.lua"]);
    picker.choose(&mut state, &library, CLICK).unwrap();
    assert!(picker.selection(&state).unwrap().ready());
    picker.cancel(&mut state).unwrap();
    assert_eq!(source(&state), &original);
    assert!(!state.is_dirty() && !state.can_undo());
    let (picker, library) = select(&mut state, Binding::Audio, CLICK);
    picker.apply(&mut state, &library).unwrap();
    assert_eq!(source(&state), &expected);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(source(&state), &original);
    assert!(state.redo().unwrap());
    assert!(snapshot(&target) == disk);
    state.save().unwrap();
    let mut state = EditorState::open(&target).unwrap();
    assert_eq!(source(&state), &expected);
    let mut browser = Browser::open(&state).unwrap();
    browser.filter("Beep", BTreeSet::from([AssetKind::Audio]));
    let row = browser.hit(browser.position(BEEP_FILE).unwrap()).unwrap();
    browser.select(&row).unwrap();
    let browse = browser.references(&mut state, Binding::Audio).unwrap();
    let view = browse.selection(&state).unwrap();
    assert_eq!(view.path(), Some(BEEP_FILE));
    assert!(view.report().errors.is_empty() && view.report().rows(None).is_empty());
    assert!(view.usages().is_empty());
    assert_eq!(view.literals(), ["Scripts/Jumper.lua"]);
    let (library, _) = state.resource_index().unwrap();
    browse.search(&mut state, "Click").unwrap();
    browse.choose(&mut state, &library, CLICK).unwrap();
    let view = browse.selection(&state).unwrap();
    assert!(view.literals().is_empty());
    assert_eq!(view.usages().len(), 1);
    assert_eq!(view.usages()[0].entity, SPINNER);
    locate_and_return(&mut state, &browse, SPINNER);
    assert_eq!(browser.query(), "Beep");
    assert_eq!(browser.selected().unwrap().path, BEEP_FILE);
    assert!(snapshot(&root) == original_files);
    eprintln!("Click.wav   #16 Spinner   Beep.wav   Scripts/Jumper.lua");
}

#[test]
fn binding_hidden_audio_reference_must_not_close_the_restored_picker() {
    let tmp = audio_project(BEEP);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, Binding::Audio, OLD);
    let queued = picker.selection(&state).unwrap().usages()[0].clone();
    picker.hide(&mut state).unwrap();
    assert!(
        state.locate_resource(&queued).is_err(),
        "Hidden row took over the Inspector"
    );
    let restored = state.resource_selection().unwrap();
    assert_eq!(restored.path(), Some(OLD));
    let current = restored.usages()[0].clone();
    let owner = restored.picker();
    assert!(matches!(
        state.locate_resource(&current),
        Ok(selection::Visit::Located)
    ));
    assert!(owner.apply(&mut state, &library).is_err());
    assert_eq!(state.focused_resource(), Some((SPINNER, Binding::Audio)));
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn binding_play_log_keeps_the_inspector_pin_and_unsubmitted_model_name() {
    let tmp = audio_project("gone.wav");
    let mut state = open(&tmp, SPINNER);
    state.play(Default::default()).unwrap();
    state.stop();
    let other = state.spawn_entity("Other").unwrap();
    state.toggle_inspector_pin();
    let before = state.world().world_data();
    let locked = action(&state).unwrap();
    assert!(locked.open(&mut state).err().unwrap().contains("Unlock"));
    assert_eq!(state.inspector_pin(), Some(other));
    assert!(state.resource_selection().is_none());
    state.toggle_inspector_pin();
    let (library, _) = state.resource_index().unwrap();
    let add = Picker::model(&mut state, &library, None).unwrap();
    add.edit_name(&mut state, "Draft").unwrap();
    assert!(action(&state).unwrap().open(&mut state).is_err());
    assert_eq!(
        add.selection(&state).unwrap().model_input().unwrap().0,
        "Draft"
    );
    assert_eq!(state.selected(), Some(other));
    assert_eq!(state.world().world_data(), before);
}
